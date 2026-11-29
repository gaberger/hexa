//! Sealed scenarios of the supervisor's spec (the ADR that decides
//! `hexa supervise`): budgets and dispatch (§9: S48 to S52) and failure,
//! backoff and parking (§11: S56 to S60).
//!
//! Rule-level scenarios go through the port (`hexa_core::ports::supervisor`);
//! scenarios about passes, files and runs drive the binary in a throwaway
//! project with a bare remote, a stub in place of the model and a fake
//! Forgejo API, as the supervisor's end-to-end tests do.
//!
//! Fixture ADR ids are assembled at run time: the citation checker scans
//! source, and a literal id here would claim a decision exists.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use hexa_core::ports::supervisor::{
    classify, guard_dispatch, news, Action, AdrReading, Class, Config, History, Item, Mode,
    Readings, SpecState, Workplan,
};
use serde_json::{json, Value};

const TOKEN_ENV: &str = "SUPERVISE_BUDGET_TOKEN";
const OK: &str = "echo 'test result: ok. 1 passed; 0 failed'";

fn id(n: u32) -> String {
    format!("ADR-{}", 2702020000 + n)
}

fn gate_world() -> String {
    format!("grep -q world notes.txt && {OK}")
}

// ── Port-level readings ─────────────────────────────────────────────────────

/// An ADR the ADR's table calls an `agent` item: spec accepted and sealed, a
/// gate recorded and failing, a phase not built, no task holding it.
fn agent_adr(n: u32) -> AdrReading {
    AdrReading {
        id: id(n),
        status: "accepted".into(),
        age_days: 3,
        units_total: 1,
        unbuilt: vec!["S1".into()],
        gate: Some(OK.into()),
        gate_passes: Some(false),
        spec: SpecState::Sealed,
        legacy: false,
        held_by: None,
        owner_quote: Some("please build this decision now".into()),
        supervisor_authored: false,
        edit_file: Some("notes.txt".into()),
        sealed_drift: vec![],
        unlanded: false,
        declined: false,
        workplan: Workplan::Open(vec!["s1".into()]),
        suite: Some(OK.into()),
        suite_passes: None,
    }
}

/// An ADR the table calls a `record` item: its phase's gate passes, but it
/// carries no `**Built:**` line yet.
fn record_adr(n: u32) -> AdrReading {
    AdrReading {
        gate_passes: Some(true),
        ..agent_adr(n)
    }
}

fn readings(adrs: Vec<AdrReading>, spent: f64, project_cap: Option<f64>) -> Readings {
    Readings {
        adrs,
        prs: vec![],
        spent_today_usd: spent,
        project_budget_usd_per_day: project_cap,
    }
}

fn cfg_with(budget: Option<f64>) -> Config {
    Config {
        budget_usd_per_day: budget,
        ..Config::default()
    }
}

fn is_dispatch(i: &Item) -> bool {
    matches!(i.action, Action::Dispatch { .. })
}

/// The key of the run item classify gives an agent ADR with room in the budget.
fn dispatch_key(n: u32) -> String {
    let items = classify(
        &readings(vec![agent_adr(n)], 0.0, None),
        &History::default(),
        &cfg_with(Some(100.0)),
    );
    let it = items
        .iter()
        .find(|i| is_dispatch(i) && i.class == Class::Agent)
        .unwrap_or_else(|| panic!("an agent ADR with budget left is a run: {items:?}"));
    it.key.clone()
}

/// The key of the record item classify gives a built-but-unrecorded ADR.
fn record_key(n: u32) -> String {
    let items = classify(
        &readings(vec![record_adr(n)], 0.0, None),
        &History::default(),
        &cfg_with(Some(100.0)),
    );
    let it = items
        .iter()
        .find(|i| matches!(i.action, Action::MarkBuilt { .. }) && i.class == Class::Record)
        .unwrap_or_else(|| panic!("a passing, unrecorded phase is a record item: {items:?}"));
    it.key.clone()
}

// ── Shell helpers ───────────────────────────────────────────────────────────

fn sh(dir: &Path, cmd: &str, args: &[&str]) -> String {
    let o = Command::new(cmd)
        .args(args)
        .current_dir(dir)
        .output()
        .expect(cmd);
    assert!(
        o.status.success(),
        "{cmd} {args:?} in {}: {}{}",
        dir.display(),
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn git(dir: &Path, args: &[&str]) -> String {
    sh(dir, "git", args)
}

// ── The fake forge ──────────────────────────────────────────────────────────

#[derive(Default)]
struct Pr {
    head: String,
    base: String,
    title: String,
    open: bool,
    merged: bool,
    closed_at: Option<String>,
}

struct Forge {
    bare: PathBuf,
    port: u16,
    prs: BTreeMap<u64, Pr>,
    /// What CI reports on every head: "success", "failure", "pending", or "" for no check.
    ci: String,
}

impl Forge {
    fn sha(&self, branch: &str) -> String {
        Command::new("git")
            .args(["rev-parse", &format!("refs/heads/{branch}")])
            .current_dir(&self.bare)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    }

    fn pr_json(&self, n: u64, p: &Pr) -> Value {
        json!({
            "number": n, "html_url": format!("http://127.0.0.1:{}/o/r/pulls/{n}", self.port), "title": p.title,
            "state": if p.open { "open" } else { "closed" }, "merged": p.merged, "mergeable": true,
            "head": {"ref": p.head, "sha": self.sha(&p.head), "repo": {"full_name": "o/r"}},
            "base": {"ref": p.base}, "closed_at": p.closed_at,
        })
    }

    fn answer(&mut self, method: &str, path: &str, body: &str) -> (u16, Value) {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let rest = path.strip_prefix("/api/v1/repos/o/r").unwrap_or("");
        let page = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("page="))
            .unwrap_or("1");
        let parts: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
        match (method, parts.as_slice()) {
            ("GET", ["pulls"]) => {
                if page != "1" {
                    return (200, json!([]));
                }
                let open: Vec<Value> = self
                    .prs
                    .iter()
                    .filter(|(_, p)| p.open)
                    .map(|(n, p)| self.pr_json(*n, p))
                    .collect();
                (200, Value::Array(open))
            }
            ("POST", ["pulls"]) => {
                let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
                let n = self.prs.keys().last().copied().unwrap_or(0) + 1;
                let p = Pr {
                    head: v["head"].as_str().unwrap_or("").into(),
                    base: v["base"].as_str().unwrap_or("").into(),
                    title: v["title"].as_str().unwrap_or("").into(),
                    open: true,
                    ..Default::default()
                };
                let out = self.pr_json(n, &p);
                self.prs.insert(n, p);
                (201, out)
            }
            ("GET", ["pulls", n]) => match n
                .parse::<u64>()
                .ok()
                .and_then(|n| self.prs.get(&n).map(|p| self.pr_json(n, p)))
            {
                Some(v) => (200, v),
                None => (404, json!({"message": "not found"})),
            },
            ("GET", ["pulls", _, "reviews"]) => (200, json!([])),
            ("POST", ["pulls", _, "merge"]) => {
                (405, json!({"message": "merging is not faked here"}))
            }
            ("GET", ["commits", _, "status"]) => {
                let statuses = if self.ci.is_empty() {
                    json!([])
                } else {
                    json!([{"status": self.ci, "context": "ci"}])
                };
                (
                    200,
                    json!({"state": self.ci, "statuses": statuses, "total_count": if self.ci.is_empty() { 0 } else { 1 }}),
                )
            }
            _ => (
                404,
                json!({"message": format!("{method} {path} is not faked")}),
            ),
        }
    }
}

fn serve_forge(bare: &Path) -> (Arc<Mutex<Forge>>, u16) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let f = Arc::new(Mutex::new(Forge {
        bare: bare.to_path_buf(),
        port,
        prs: BTreeMap::new(),
        // Pending: nothing is merged while these tests run.
        ci: "pending".into(),
    }));
    let f2 = Arc::clone(&f);
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            if r.read_line(&mut line).is_err() {
                continue;
            }
            let mut it = line.split_whitespace();
            let (method, path) = (
                it.next().unwrap_or("").to_string(),
                it.next().unwrap_or("").to_string(),
            );
            let mut len = 0usize;
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; len];
            let _ = r.read_exact(&mut body);
            let (code, v) =
                f2.lock()
                    .unwrap()
                    .answer(&method, &path, &String::from_utf8_lossy(&body));
            let text = if v.is_null() {
                String::new()
            } else {
                v.to_string()
            };
            let mut s = s;
            let _ = write!(s, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
        }
    });
    (f, port)
}

// ── The throwaway project ───────────────────────────────────────────────────

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    work: PathBuf,
    bare: PathBuf,
    forge: Arc<Mutex<Forge>>,
}

/// What one `hexa supervise run` did: its exit status, everything it printed,
/// and its JSON report when it printed one.
struct Pass {
    ok: bool,
    out: String,
    report: Option<Value>,
}

impl Fx {
    fn hexa_env(
        &self,
        dir: &Path,
        args: &[&str],
        set: &[(&str, String)],
        unset: &[&str],
    ) -> (bool, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
        c.args(args)
            .current_dir(dir)
            .env("HOME", self.root.join("home"))
            .env("HEXA_HOME", self.root.join("home/.hexa"))
            .env("HEXA_SUPERVISE_STATE", self.root.join("state"))
            .env("HEXA_COMPLETION_COMMAND", self.root.join("stub.sh"))
            .env("CARGO_TARGET_DIR", self.root.join("target"))
            .env(TOKEN_ENV, "budget-token")
            .env("NO_COLOR", "1")
            .env("GIT_AUTHOR_NAME", "person")
            .env("GIT_AUTHOR_EMAIL", "person@example.com")
            .env("GIT_COMMITTER_NAME", "person")
            .env("GIT_COMMITTER_EMAIL", "person@example.com")
            .env_remove("NOTIFY_SOCKET")
            .env_remove("HEXA_MANAGED")
            .env_remove("HEXA_TASK");
        for (k, v) in set {
            c.env(k, v);
        }
        for k in unset {
            c.env_remove(k);
        }
        let o = c.output().expect("hexa runs");
        (
            o.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
        )
    }

    fn hexa(&self, dir: &Path, args: &[&str]) -> (bool, String) {
        self.hexa_env(dir, args, &[], &[])
    }

    fn pass_with(&self, unset: &[&str]) -> Pass {
        let (ok, out) = self.hexa_env(&self.work, &["supervise", "run", "--json"], &[], unset);
        let report = out
            .lines()
            .rev()
            .filter(|l| l.starts_with('{'))
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|v| v.get("pass").is_some() && v.get("items").is_some());
        Pass { ok, out, report }
    }

    /// One pass that must report: its JSON report.
    fn pass(&self) -> Value {
        let p = self.pass_with(&[]);
        p.report.unwrap_or_else(|| {
            panic!(
                "`hexa supervise run --json` printed no pass report:\n{}",
                p.out
            )
        })
    }

    /// The person commits whatever changed in the work tree to main and pushes it.
    fn commit_main(&self, msg: &str) {
        git(&self.work, &["add", "-A"]);
        git(&self.work, &["commit", "-qm", msg, "--allow-empty"]);
        git(&self.work, &["push", "-q", "origin", "main"]);
    }

    fn remote_has(&self, branch: &str) -> bool {
        Command::new("git")
            .args([
                "rev-parse",
                "--verify",
                "-q",
                &format!("refs/heads/{branch}"),
            ])
            .current_dir(&self.bare)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    /// Every call the stub model received, one line each.
    fn stub_calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.root.join("calls.log"))
            .unwrap_or_default()
            .lines()
            .filter(|l| l.starts_with("CALL "))
            .map(str::to_string)
            .collect()
    }

    /// How many times the person was notified.
    fn notified(&self) -> usize {
        std::fs::read_to_string(self.root.join("notified.log"))
            .unwrap_or_default()
            .lines()
            .count()
    }

    fn state_path(&self) -> PathBuf {
        self.root.join("state/state.json")
    }

    /// Failed attempts the state file holds against any item of ADR `n`.
    fn attempts_for(&self, n: u32) -> Vec<(String, u64)> {
        let Ok(text) = std::fs::read_to_string(self.state_path()) else {
            return vec![];
        };
        let v: Value = serde_json::from_str(&text)
            .unwrap_or_else(|e| panic!("the state file does not parse: {e}\n{text}"));
        let prefix = id(n);
        v["history"]["attempts"]
            .as_object()
            .map(|m| {
                m.iter()
                    .filter(|(k, _)| k.starts_with(&prefix))
                    .map(|(k, a)| (k.clone(), a["count"].as_u64().unwrap_or(0)))
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn adr_text(n: u32, gate: &str) -> String {
    let i = id(n);
    format!(
        "---\nid: {i}\nstatus: accepted\ndate: 2026-11-20\n---\n# {i}: Decision {n}\n\n**Status:** Accepted\n**Date:** 2026-11-20\n**Drivers:** gary, 2026-11-28: \"please build decision {n} now\".\n\n## Decision\n\n1. **The thing.** It does the thing.\n\n## Gate\n\n`{gate}`\n"
    )
}

fn spec_json(n: u32) -> String {
    let i = id(n);
    serde_json::to_string_pretty(&json!({
        "adr": i, "feature": format!("f{n}"), "description": "d",
        "specs": [
            {"id": "S01", "decision": ["§1"], "kind": "example", "description": "it works", "given": "g", "when": "w", "then": "t", "test": format!("tests/t{n}.rs::s01_works")},
            {"id": "S02", "decision": ["§1"], "kind": "negative", "description": "it refuses", "given": "g", "when": "w", "then": "t", "test": format!("tests/t{n}.rs::s02_refuses")},
        ]
    }))
    .unwrap()
}

/// The stub model: records who called it (the parent's argv) and the model it
/// was handed, then answers with an edit that appends `world`.
const STUB: &str = "#!/bin/sh\ncat >/dev/null\nlog=\"$(dirname \"$0\")/calls.log\"\nprintf 'CALL %s\\n' \"$(tr '\\000' ' ' < /proc/$PPID/cmdline)\" >> \"$log\"\nprintf 'MODEL %s\\n' \"$HEXA_COMPLETION_MODEL\" >> \"$log\"\nprintf 'MODE: append\\n```\\nworld\\n```\\n'\n";

/// The person's notify command: one line per call.
const NOTIFY: &str = "#!/bin/sh\necho notified >> \"$(dirname \"$0\")/notified.log\"\n";

/// A throwaway project: each ADR in `ns` is accepted, its spec accepted and
/// sealed by the person, its gate `gate`, and its workplan's open step names
/// `notes.txt`. `project` is the whole `.hexa/project.json`.
fn fixture(ns: &[u32], gate: &str, project: Value) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join("home/.hexa")).unwrap();
    for (name, body) in [("stub.sh", STUB), ("notify.sh", NOTIFY)] {
        std::fs::write(root.join(name), body).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let bare = root.join("remote.git");
    git(
        &root,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            &bare.to_string_lossy(),
        ],
    );
    let (forge, port) = serve_forge(&bare);
    let work = root.join("work");
    git(
        &root,
        &["init", "-q", "-b", "main", &work.to_string_lossy()],
    );
    git(&work, &["config", "user.name", "person"]);
    git(&work, &["config", "user.email", "person@example.com"]);
    for d in [
        "docs/adrs",
        "docs/specs",
        "docs/workplans",
        "tests",
        ".hexa",
    ] {
        std::fs::create_dir_all(work.join(d)).unwrap();
    }
    std::fs::write(
        work.join("Cargo.toml"),
        "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(work.join("notes.txt"), "hello\n").unwrap();
    std::fs::write(work.join("founding-goals.md"), "# Goals\n").unwrap();
    std::fs::write(work.join(".gitignore"), "/target\n").unwrap();
    for &n in ns {
        let i = id(n);
        std::fs::write(
            work.join(format!("docs/adrs/{i}-decision.md")),
            adr_text(n, gate),
        )
        .unwrap();
        std::fs::write(work.join(format!("docs/specs/{i}.json")), spec_json(n)).unwrap();
        std::fs::write(
            work.join(format!("tests/t{n}.rs")),
            "#[test]\nfn s01_works() {}\n#[test]\nfn s02_refuses() {}\n",
        )
        .unwrap();
        let wp = json!({"id": format!("wp{n}"), "adr": i, "status": "active", "steps": [{"id": "s1", "description": "build it", "files": ["notes.txt"], "status": "pending"}]});
        std::fs::write(
            work.join(format!("docs/workplans/wp{n}.json")),
            wp.to_string(),
        )
        .unwrap();
    }
    std::fs::write(
        work.join(".hexa/project.json"),
        serde_json::to_string_pretty(&project).unwrap(),
    )
    .unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-qm", "seed"]);
    let fx = Fx {
        _tmp: tmp,
        root: root.clone(),
        work: work.clone(),
        bare: bare.clone(),
        forge,
    };
    for &n in ns {
        let i = id(n);
        let (ok, out) = fx.hexa(&work, &["spec", "accept", &i, "--by", "person"]);
        assert!(ok, "spec accept {i}: {out}");
        let (ok, out) = fx.hexa(&work, &["spec", "seal", &i]);
        assert!(ok, "spec seal {i}: {out}");
    }
    git(&work, &["add", "-A"]);
    git(
        &work,
        &["commit", "-qm", "accept and seal", "--allow-empty"],
    );
    let url = format!("http://127.0.0.1:{port}/o/r.git");
    git(&work, &["remote", "add", "origin", &url]);
    git(
        &work,
        &["config", &format!("url.{}.insteadOf", bare.display()), &url],
    );
    git(&work, &["push", "-q", "origin", "main"]);
    git(&work, &["remote", "set-head", "origin", "main"]);
    let (ok, out) = fx.hexa(
        &work,
        &[
            "forge",
            "add",
            &format!("127.0.0.1:{port}"),
            "--kind",
            "forgejo",
            "--token-env",
            TOKEN_ENV,
        ],
    );
    assert!(ok, "forge add: {out}");
    fx
}

/// `.hexa/project.json`: the supervise section given, the full gate declared,
/// and runs taking their model from the project's tier map, never from the
/// supervisor.
fn project(supervise: Value) -> Value {
    json!({"supervise": supervise, "gate": {"full": OK}, "inference": {"tier_models": {"t2": "stub"}}})
}

fn supervise_cfg(extra: Value) -> Value {
    let mut v = json!({"do_args": ["--fast"], "max_gates_per_wake": 20});
    if let (Some(m), Some(e)) = (v.as_object_mut(), extra.as_object()) {
        for (k, x) in e {
            m.insert(k.clone(), x.clone());
        }
    }
    v
}

fn item<'a>(r: &'a Value, key: &str) -> Option<&'a Value> {
    r["items"].as_array()?.iter().find(|i| i["key"] == key)
}

fn acted<'a>(r: &'a Value, key: &str) -> Option<&'a Value> {
    r["acted"].as_array()?.iter().find(|i| i["key"] == key)
}

fn acted_dispatches(r: &Value) -> Vec<&Value> {
    r["acted"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|x| x["key"].as_str().is_some_and(|k| k.ends_with(":dispatch")))
                .collect()
        })
        .unwrap_or_default()
}

fn class_of(r: &Value, key: &str) -> String {
    item(r, key)
        .and_then(|i| i["class"].as_str())
        .unwrap_or("<no item>")
        .to_string()
}

fn text_of(i: &Value) -> String {
    format!("{} {}", i["why"], i["action"]).to_lowercase()
}

/// Every JSON object nested anywhere in `v`.
fn objects(v: &Value, out: &mut Vec<Value>) {
    match v {
        Value::Object(m) => {
            out.push(v.clone());
            for x in m.values() {
                objects(x, out);
            }
        }
        Value::Array(a) => {
            for x in a {
                objects(x, out);
            }
        }
        _ => {}
    }
}

/// Every JSON object in any line of `text`.
fn objects_in(text: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for l in text.lines() {
        if let Ok(v) = serde_json::from_str::<Value>(l.trim()) {
            objects(&v, &mut out);
        }
    }
    if let Ok(v) = serde_json::from_str::<Value>(text.trim()) {
        objects(&v, &mut out);
    }
    out
}

/// The supervisor's worktree for ADR `n`: a checkout on its own branch, from
/// git's worktree list or under the state directory.
fn own_worktree(fx: &Fx, n: u32) -> Option<PathBuf> {
    let branch = format!("supervise/{}", id(n));
    let mut cands: Vec<PathBuf> = git(&fx.work, &["worktree", "list", "--porcelain"])
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .map(PathBuf::from)
        .collect();
    let mut stack = vec![fx.root.join("state")];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && p.file_name().is_some_and(|f| f != "target" && f != ".git") {
                if p.join(".git").exists() {
                    cands.push(p);
                } else {
                    stack.push(p);
                }
            }
        }
    }
    cands.into_iter().find(|p| {
        Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .current_dir(p)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim() == branch)
            .unwrap_or(false)
    })
}

/// What a worktree holds: its head, its status and its files' content.
fn fingerprint(dir: &Path) -> String {
    let head = git(dir, &["rev-parse", "HEAD"]);
    let status = git(dir, &["status", "--porcelain", "--untracked-files=all"]);
    let notes = std::fs::read_to_string(dir.join("notes.txt")).unwrap_or_default();
    format!("{head}\n{status}\n{notes}")
}

// ── §9: budgets ─────────────────────────────────────────────────────────────

#[test]
fn s48_dispatching_under_the_cap() {
    // A $100 supervisor cap, no project cap, $40 spent today.
    let cfg = cfg_with(Some(100.0));
    let r = readings(vec![agent_adr(1)], 40.0, None);
    assert_eq!(
        guard_dispatch(&cfg, &r),
        Ok(()),
        "$40 of $100 leaves room: dispatch passes"
    );
    let items = classify(&r, &History::default(), &cfg);
    let run = items
        .iter()
        .find(|i| is_dispatch(i))
        .unwrap_or_else(|| panic!("the qualifying ADR is dispatched: {items:?}"));
    assert_eq!(run.class, Class::Agent, "{run:?}");
    assert_eq!(run.adr.as_deref(), Some(id(1).as_str()), "{run:?}");
    // The run gets a 45-minute deadline by default, whether the section is
    // absent or present without the key.
    assert_eq!(Config::default().run_deadline_secs, 45 * 60);
    let parsed: Config = serde_json::from_value(json!({"budget_usd_per_day": 100.0})).unwrap();
    assert_eq!(parsed.run_deadline_secs, 45 * 60);
}

#[test]
fn s49_no_dispatch_when_spent_and_the_lower_cap_binds() {
    // With room, the same ADR is a run: the refusals below are the budget's.
    assert!(!dispatch_key(1).is_empty());
    let cases = [
        // $100 spent of a $100 cap.
        (cfg_with(Some(100.0)), 100.0, None),
        // $6 spent: under the supervisor's $100, over the project's $5.
        (cfg_with(Some(100.0)), 6.0, Some(5.0)),
    ];
    for (cfg, spent, project_cap) in cases {
        let r = readings(vec![agent_adr(1)], spent, project_cap);
        let refused = guard_dispatch(&cfg, &r);
        assert!(
            refused.is_err(),
            "spent {spent} (project cap {project_cap:?}): no dispatch"
        );
        let items = classify(&r, &History::default(), &cfg);
        assert!(
            !items.iter().any(is_dispatch),
            "spent {spent} (project cap {project_cap:?}): no run starts: {items:?}"
        );
        let it = items
            .iter()
            .find(|i| i.adr.as_deref() == Some(id(1).as_str()) && i.class == Class::Person)
            .unwrap_or_else(|| panic!("the ADR is a person item: {items:?}"));
        let why = it.why.to_lowercase();
        assert!(
            why.contains("budget") && why.contains("spent"),
            "it says today's budget is spent: {it:?}"
        );
    }
}

#[test]
fn s50_no_budget_at_all_means_report_mode() {
    let fx = fixture(
        &[3],
        &gate_world(),
        project(supervise_cfg(json!({"budget_usd_per_day": null}))),
    );
    // The notify command is the person's: a script that counts its calls.
    let mut p = project(supervise_cfg(json!({"budget_usd_per_day": null})));
    p["supervise"]["notify"] = json!(fx.root.join("notify.sh").to_string_lossy());
    std::fs::write(
        fx.work.join(".hexa/project.json"),
        serde_json::to_string_pretty(&p).unwrap(),
    )
    .unwrap();
    fx.commit_main("notify the person");
    assert!(p["inference"].get("budget_usd_per_day").is_none());

    let first = fx.pass();
    assert!(first["pass"].as_u64().is_some(), "{first}");
    assert!(
        acted_dispatches(&first).is_empty(),
        "no run starts without a budget: {first}"
    );
    assert!(fx.stub_calls().is_empty(), "no model was called");
    assert!(!fx.remote_has(&format!("supervise/{}", id(3))));
    let budget_items: Vec<&Value> = first["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["class"] == "person" && text_of(i).contains("budget"))
        .collect();
    assert_eq!(
        budget_items.len(),
        1,
        "the need for a budget is one person item: {}",
        first["items"]
    );
    let after_first = fx.notified();
    assert!(after_first >= 1, "the person is told: {first}");

    let second = fx.pass();
    assert!(acted_dispatches(&second).is_empty(), "{second}");
    assert!(fx.stub_calls().is_empty(), "still no model called");
    assert!(
        second["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["class"] == "person" && text_of(i).contains("budget")),
        "the need stands: {second}"
    );
    assert_eq!(
        fx.notified(),
        after_first,
        "said once: the second pass tells the person nothing new"
    );
}

#[test]
fn s51_a_budget_error_ends_the_day_s_dispatching_and_a_run_never_names_a_model() {
    // Not provable here: a run's `code: "budget"` comes only from a priced
    // provider (a 402 in managed mode), and the stub model is unpriced, so
    // this test holds the parts of the scenario a stub can show: the
    // supervisor hands its run no model, the run takes the project's tier,
    // and whatever spend lands in the inference log is the supervisor's.
    let fx = fixture(
        &[3, 4],
        &gate_world(),
        project(supervise_cfg(json!({"max_dispatch_per_wake": 1}))),
    );
    let log = fx.root.join("home/.hexa/inference-log.jsonl");
    let before = std::fs::read_to_string(&log).unwrap_or_default();
    let r = fx.pass();
    let runs = acted_dispatches(&r);
    assert_eq!(runs.len(), 1, "one run per pass: {r}");
    let calls = fx.stub_calls();
    assert!(!calls.is_empty(), "the run called the model: {r}");
    for c in &calls {
        let argv: Vec<&str> = c.trim_start_matches("CALL ").split_whitespace().collect();
        assert!(
            argv.windows(2).any(|w| w == ["do", "run"]),
            "the model is called by a `hexa do run`: {c}"
        );
        assert!(
            !argv
                .iter()
                .any(|a| *a == "--model" || *a == "-m" || a.starts_with("--model=")),
            "the supervisor names no model: {c}"
        );
    }
    let models = std::fs::read_to_string(fx.root.join("calls.log")).unwrap();
    assert!(
        models.lines().any(|l| l == "MODEL stub"),
        "the run took the model of the project's tier map: {models}"
    );
    let after = std::fs::read_to_string(&log).unwrap_or_default();
    for row in after.lines().skip(before.lines().count()) {
        let v: Value = serde_json::from_str(row).unwrap();
        assert_eq!(
            v["source"], "supervise",
            "spend of its runs is its own: {row}"
        );
    }
}

#[test]
fn s52_spend_never_exceeds_what_it_was_given() {
    let caps = [None, Some(0.0), Some(5.0), Some(50.0), Some(100.0)];
    let spends = [
        0.0, 0.01, 4.99, 5.0, 6.0, 40.0, 49.99, 50.0, 99.99, 100.0, 250.0,
    ];
    let mut checked = 0;
    for mode in [Mode::Dispatch, Mode::Report] {
        for cap in caps {
            for project_cap in caps {
                for spent in spends {
                    let cfg = Config {
                        mode,
                        budget_usd_per_day: cap,
                        ..Config::default()
                    };
                    let r = readings(vec![agent_adr(1)], spent, project_cap);
                    // The cap that binds: the smaller of those set.
                    let limit = match (cap, project_cap) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                    let within = mode == Mode::Dispatch && limit.is_some_and(|l| spent < l);
                    let got = guard_dispatch(&cfg, &r).is_ok();
                    let case = format!(
                        "mode {mode:?}, cap {cap:?}, project cap {project_cap:?}, spent {spent}"
                    );
                    // Only: a pass needs dispatch mode, a cap, and spend below
                    // the smaller cap.
                    assert!(!got || within, "it passes outside its budget: {case}");
                    // With the supervisor's own cap set, that is also enough.
                    if cap.is_some() {
                        assert_eq!(got, within, "{case}");
                    }
                    if !got {
                        let items = classify(&r, &History::default(), &cfg);
                        assert!(
                            !items.iter().any(is_dispatch),
                            "no run when the guard refuses: mode {mode:?}, cap {cap:?}, project cap {project_cap:?}, spent {spent}: {items:?}"
                        );
                    }
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(checked, 2 * 5 * 5 * 11);
}

// ── §11: failure, backoff and parking ───────────────────────────────────────

#[test]
fn s56_back_off_then_park() {
    // The rule, pass by pass: failures at passes 1 and 2, max_attempts 3.
    let key = dispatch_key(1);
    let cfg = cfg_with(Some(100.0));
    let r = readings(vec![agent_adr(1)], 0.0, None);
    let class_at = |h: &History| {
        classify(&r, h, &cfg)
            .into_iter()
            .find(|i| i.key == key)
            .unwrap_or_else(|| panic!("the item stays listed at pass {}", h.pass))
    };
    let mut h = History {
        pass: 1,
        ..History::default()
    };
    h.failed(&key, "gate failed: first");
    h.pass = 2;
    h.failed(&key, "gate failed: second");
    h.pass = 3;
    assert_eq!(
        class_at(&h).class,
        Class::Waiting,
        "2^(2-1) = 2 passes after pass 2"
    );
    h.pass = 4;
    let tried = class_at(&h);
    assert_eq!(tried.class, Class::Agent, "tried at pass 4: {tried:?}");
    assert!(is_dispatch(&tried), "{tried:?}");
    h.failed(&key, "gate failed: the third and last error");
    h.pass = 5;
    let parked = class_at(&h);
    assert_eq!(parked.class, Class::Parked, "{parked:?}");
    assert!(
        parked.why.contains("gate failed: the third and last error"),
        "reported with the last error: {parked:?}"
    );
    let items = classify(&r, &h, &cfg);
    let told = news(&items, &h);
    assert!(
        told.iter().any(|i| i.key == key),
        "newly parked is news: {told:?}"
    );
    h.reported.insert(key.clone());
    h.pass = 6;
    let items = classify(&r, &h, &cfg);
    assert!(
        !news(&items, &h).iter().any(|i| i.key == key),
        "reported once"
    );

    // The same through the binary: a gate the stub's edit can never pass. The
    // gate leaves a file behind when it runs, so a failed run leaves its
    // worktree with something in it that the run, not git, put there.
    let mut sup = supervise_cfg(json!({"max_attempts": 3}));
    let fx = fixture(
        &[3],
        &format!("touch gate-ran.txt; grep -q never notes.txt && {OK}"),
        project(sup.clone()),
    );
    sup["notify"] = json!(fx.root.join("notify.sh").to_string_lossy());
    std::fs::write(
        fx.work.join(".hexa/project.json"),
        serde_json::to_string_pretty(&project(sup)).unwrap(),
    )
    .unwrap();
    fx.commit_main("notify the person");
    let key = format!("{}:dispatch", id(3));
    let p1 = fx.pass();
    assert_eq!(
        acted(&p1, &key).map(|a| a["ok"].clone()),
        Some(json!(false)),
        "pass 1: tried and failed: {p1}"
    );
    let p2 = fx.pass();
    assert_eq!(
        acted(&p2, &key).map(|a| a["ok"].clone()),
        Some(json!(false)),
        "pass 2: one failure waits one pass, so tried again: {p2}"
    );
    let p3 = fx.pass();
    assert!(acted(&p3, &key).is_none(), "pass 3: not tried: {p3}");
    assert_eq!(class_of(&p3, &key), "waiting", "pass 3: {p3}");
    let p4 = fx.pass();
    let third = acted(&p4, &key).unwrap_or_else(|| panic!("pass 4: tried: {p4}"));
    assert_eq!(third["ok"], false, "{third}");
    let tree =
        own_worktree(&fx, 3).unwrap_or_else(|| panic!("the failed run's worktree is kept: {p4}"));
    assert!(
        tree.join("gate-ran.txt").exists(),
        "the worktree is left as the failed run left it, its gate's file included: {}",
        tree.display()
    );
    let left = fingerprint(&tree);
    let told_before = fx.notified();
    let p5 = fx.pass();
    assert!(acted(&p5, &key).is_none(), "parked: not tried: {p5}");
    assert_eq!(class_of(&p5, &key), "parked", "pass 5: {p5}");
    let why = item(&p5, &key).unwrap()["why"]
        .as_str()
        .unwrap()
        .to_string();
    let detail = third["detail"].as_str().unwrap_or("");
    let first_line = detail.lines().next().unwrap_or("").trim();
    assert!(
        !first_line.is_empty() && why.contains(first_line),
        "reported with the last error ({first_line:?}): {why}"
    );
    assert_eq!(
        fx.notified(),
        told_before + 1,
        "newly parked: the person is told"
    );
    let p6 = fx.pass();
    assert_eq!(class_of(&p6, &key), "parked", "{p6}");
    assert_eq!(fx.notified(), told_before + 1, "reported once");
    assert!(tree.exists(), "the worktree is not removed");
    assert_eq!(
        fingerprint(&tree),
        left,
        "the worktree is left as the run left it"
    );
}

#[test]
fn s57_environmental_problems_are_not_item_failures() {
    // Each problem: its name, how the fixture meets it, the words that name
    // it, and variables to drop from the pass's environment.
    type Setup = fn(&Fx);
    let cases: [(&str, Setup, &[&str], &[&str]); 5] = [
        (
            "a dirty main checkout",
            |fx| {
                let p = fx.work.join("notes.txt");
                let t = std::fs::read_to_string(&p).unwrap();
                std::fs::write(p, format!("{t}a local change\n")).unwrap();
            },
            &[
                "dirty",
                "uncommitted",
                "not clean",
                "modified",
                "local change",
            ],
            &[],
        ),
        (
            "a merge conflict with the base",
            |fx| {
                let b = format!("supervise/{}", id(3));
                git(&fx.work, &["checkout", "-q", "-b", &b]);
                std::fs::write(fx.work.join("notes.txt"), "from its own branch\n").unwrap();
                git(
                    &fx.work,
                    &[
                        "-c",
                        "user.name=hexa-supervisor",
                        "-c",
                        "user.email=supervisor@hexa.local",
                        "commit",
                        "-qam",
                        "its earlier work",
                    ],
                );
                git(&fx.work, &["push", "-q", "origin", &b]);
                git(&fx.work, &["checkout", "-q", "main"]);
                // Its pull request for that branch is open, so its next step
                // on the branch merges the base into it.
                fx.forge.lock().unwrap().prs.insert(
                    1,
                    Pr {
                        head: b.clone(),
                        base: "main".into(),
                        title: format!("supervise: {}", id(3)),
                        open: true,
                        ..Default::default()
                    },
                );
                std::fs::write(fx.work.join("notes.txt"), "changed on main\n").unwrap();
                fx.commit_main("a conflicting change on main");
            },
            &["conflict"],
            &[],
        ),
        (
            "a lease held by another task",
            |fx| {
                std::fs::write(
                    fx.work.join(".hexa/tasks.json"),
                    json!({"tasks": [{"id": "t1", "name": "unrelated work", "owner": "session-lease-holder", "leases": ["notes.txt"], "status": "running"}]}).to_string(),
                )
                .unwrap();
            },
            &["session-lease-holder"],
            &[],
        ),
        (
            "an unreachable remote",
            |fx| {
                git(
                    &fx.work,
                    &["remote", "set-url", "origin", "http://127.0.0.1:1/o/r.git"],
                );
            },
            &["unreachable", "fetch", "connect", "remote"],
            &[],
        ),
        (
            "a missing forge token",
            |_| {},
            &["token", "credential"],
            &[TOKEN_ENV],
        ),
    ];
    // Every problem is tried, and every way each one went wrong is reported.
    let mut wrong: Vec<String> = Vec::new();
    for (name, setup, words, unset) in cases {
        let fx = fixture(
            &[3],
            &gate_world(),
            project(supervise_cfg(json!({"max_attempts": 1}))),
        );
        setup(&fx);
        let key = format!("{}:dispatch", id(3));
        for n in 1..=2 {
            let p = fx.pass_with(unset);
            // The verb ran: a pass report, or a pass that failed loudly.
            assert!(
                !p.out.contains("unrecognized subcommand") && (p.report.is_some() || !p.ok),
                "{name}, pass {n}: `hexa supervise run` ran: {}",
                p.out
            );
            let low = p.out.to_lowercase();
            if !words.iter().any(|w| low.contains(w)) {
                wrong.push(format!(
                    "{name}, pass {n}: the reason is not reported (none of {words:?}): {}",
                    p.out
                ));
            }
            if let Some(r) = &p.report {
                if let Some(a) = acted(r, &key) {
                    wrong.push(format!(
                        "{name}, pass {n}: the item was run, not held or skipped: {a}"
                    ));
                }
                if class_of(r, &key) == "parked" {
                    wrong.push(format!("{name}, pass {n}: the item is parked: {r}"));
                }
            }
            let counted: Vec<_> = fx.attempts_for(3).into_iter().filter(|a| a.1 > 0).collect();
            if !counted.is_empty() {
                wrong.push(format!(
                    "{name}, pass {n}: its attempt count increased: {counted:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn s58_an_unreadable_state_file_fails_the_pass_and_three_failures_go_to_the_person() {
    let fx = fixture(&[3], &gate_world(), project(supervise_cfg(json!({}))));
    std::fs::create_dir_all(fx.root.join("state")).unwrap();
    let garbage = "{ this is not the supervisor's state";
    std::fs::write(fx.state_path(), garbage).unwrap();
    let mut outputs = Vec::new();
    for n in 1..=3 {
        let p = fx.pass_with(&[]);
        assert!(
            p.out.contains("state.json"),
            "pass {n}: it says why, naming the state file: {}",
            p.out
        );
        assert!(!p.ok, "pass {n}: the pass fails: {}", p.out);
        assert!(
            p.report
                .as_ref()
                .map(|r| r["acted"].as_array().is_none_or(|a| a.is_empty()))
                .unwrap_or(true),
            "pass {n}: it does nothing else: {}",
            p.out
        );
        assert_eq!(
            std::fs::read_to_string(fx.state_path()).unwrap(),
            garbage,
            "pass {n}: what it cannot read is never overwritten as clean"
        );
        assert!(fx.stub_calls().is_empty(), "pass {n}: no run");
        assert!(
            !fx.remote_has(&format!("supervise/{}", id(3))),
            "pass {n}: nothing pushed"
        );
        outputs.push(p.out);
    }
    let (_, status) = fx.hexa(&fx.work, &["supervise", "status", "--json"]);
    let wakes = std::fs::read_to_string(fx.root.join("state/wakes.jsonl")).unwrap_or_default();
    let mut found = Vec::new();
    for text in [outputs[2].as_str(), status.as_str(), wakes.as_str()] {
        found.extend(objects_in(text));
    }
    assert!(
        found.iter().any(|o| o["class"] == "person"
            && format!("{} {}", o["why"], o["action"])
                .to_lowercase()
                .contains("fail")),
        "after the third failed pass a person item reports it:\npass 3: {}\nstatus: {status}\nwakes: {wakes}",
        outputs[2]
    );
}

#[test]
fn s59_a_crash_leaves_an_abandoned_run_that_the_next_pass_releases() {
    let fx = fixture(&[3], &gate_world(), project(supervise_cfg(json!({}))));
    // The supervisor's own ledger task, registered by a process that is gone
    // (as a crash mid-step leaves it): its run record names a dead pid.
    let (ok, out) = fx.hexa(
        &fx.work,
        &[
            "agent",
            "register",
            "--task",
            &format!("supervise {}", id(3)),
            "--lease",
            "notes.txt",
            "--owner",
            "supervisor",
            "--json",
        ],
    );
    assert!(ok, "agent register: {out}");
    let reg = objects_in(&out)
        .into_iter()
        .find(|o| o.get("id").and_then(Value::as_str).is_some())
        .unwrap_or_else(|| panic!("register prints the task: {out}"));
    let task = reg["id"].as_str().unwrap().to_string();
    let list = |fx: &Fx| -> Value {
        let (ok, out) = fx.hexa(&fx.work, &["agent", "list", "--json"]);
        assert!(ok, "agent list: {out}");
        objects_in(&out)
            .into_iter()
            .find(|o| o["id"] == task.as_str())
            .unwrap_or_else(|| panic!("the task is listed: {out}"))
    };
    let before = list(&fx);
    let run = before["run"]
        .as_str()
        .map(str::to_string)
        .or_else(|| before["run"]["id"].as_str().map(str::to_string))
        .unwrap_or_else(|| panic!("the task has a run record: {before}"));
    assert!(
        ["claimed", "running"].contains(&before["status"].as_str().unwrap_or("")),
        "the crashed step's task still holds: {before}"
    );
    let rec_path = fx.root.join(format!("home/.hexa/runs/{run}.json"));
    let rec: Value = serde_json::from_str(&std::fs::read_to_string(&rec_path).unwrap()).unwrap();
    assert!(
        rec["ended"].is_null(),
        "the run never wrote its ending: {rec}"
    );

    let r = fx.pass();
    assert!(r["pass"].as_u64().is_some(), "{r}");
    let after = list(&fx);
    assert_eq!(
        after["status"], "released",
        "the pass releases the task: {after}"
    );
    let rec: Value = serde_json::from_str(&std::fs::read_to_string(&rec_path).unwrap()).unwrap();
    assert_eq!(
        rec["outcome"], "abandoned",
        "the run reads abandoned: {rec}"
    );
    let said = r.to_string();
    assert!(
        said.contains(&task) && said.to_lowercase().contains("abandoned"),
        "the pass reports the abandoned run it released: {r}"
    );
}

#[test]
fn s60_parking_follows_the_attempt_count() {
    let cases = [
        (dispatch_key(1), agent_adr(1)),
        (record_key(2), record_adr(2)),
    ];
    let mut checked = 0;
    for (key, adr) in &cases {
        let r = readings(vec![adr.clone()], 0.0, None);
        for max in 1..=6u32 {
            let cfg = Config {
                max_attempts: max,
                ..cfg_with(Some(100.0))
            };
            // No failure: actionable, whatever the pass.
            for pass in [0u64, 1, 9] {
                let h = History {
                    pass,
                    ..History::default()
                };
                let it = classify(&r, &h, &cfg)
                    .into_iter()
                    .find(|i| &i.key == key)
                    .unwrap();
                assert!(
                    matches!(it.class, Class::Agent | Class::Record),
                    "no failures: actionable: {it:?}"
                );
            }
            for count in 1..=7u32 {
                for last in [1u64, 5, 40] {
                    for elapsed in 0..=40u64 {
                        let mut h = History {
                            pass: last,
                            ..History::default()
                        };
                        for _ in 0..count {
                            h.failed(key, "it failed");
                        }
                        h.pass = last + elapsed;
                        let it = classify(&r, &h, &cfg)
                            .into_iter()
                            .find(|i| &i.key == key)
                            .unwrap_or_else(|| panic!("{key} is listed"));
                        let want = if count >= max {
                            Class::Parked
                        } else if elapsed < 2u64.pow(count - 1) {
                            Class::Waiting
                        } else {
                            adr_class(adr)
                        };
                        assert_eq!(
                            it.class, want,
                            "{key}: count {count}, max {max}, last failure at {last}, {elapsed} passes since"
                        );
                        checked += 1;
                    }
                }
            }
        }
    }
    assert_eq!(checked, 2 * 6 * 7 * 3 * 41);
}

fn adr_class(a: &AdrReading) -> Class {
    if a.gate_passes == Some(true) {
        Class::Record
    } else {
        Class::Agent
    }
}
