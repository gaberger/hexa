//! Sealed spec tests for the supervisor's six delegated steps and the steps
//! that stay with the person (ADR-2611290029 §6), scenarios S26 to S38.
//!
//! Rule-level scenarios are held to the port (`hexa_core::ports::supervisor`);
//! scenarios about what a pass does are run through `hexa supervise run` in a
//! throwaway project: a bare repository as the remote, a stub in place of the
//! model, and a fake Forgejo API that opens, reports on and merges pull
//! requests for real in the bare repository. Nothing here reaches a network.
//!
//! Fixture ids are assembled at run time: the citation checker scans source,
//! and a literal id here would claim a decision exists.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use hexa_core::ports::forge::{rollup, CheckRollup};
use hexa_core::ports::supervisor::{
    classify, guard_accept_adr, guard_accept_spec, guard_amend, guard_complete,
    guard_delete_branch, guard_merge, may_push, may_write, owner_quote, refuse_person_only, Action,
    AdrReading, Ci, Class, Config, Delegation, History, Item, PersonOnly, PrReading, Readings,
    Refusal, SealDrift, SpecState, Workplan,
};
use serde_json::{json, Value};

const TOKEN_ENV: &str = "ADR_DELEGATED_TOKEN";
const OK: &str = "echo 'test result: ok. 1 passed; 0 failed'";

fn id(n: u32) -> String {
    format!("ADR-{}", 2701020000 + n)
}

// ── Readings the port is given ──────────────────────────────────────────────

/// An Accepted ADR ready to close (S28's given): every unit built, nothing
/// unlanded, its gate passing, every workplan done, `gate.full` declared and
/// passing this pass.
fn ready_adr(n: u32) -> AdrReading {
    AdrReading {
        id: id(n),
        status: "accepted".into(),
        age_days: 3,
        units_total: 2,
        unbuilt: vec![],
        gate: Some(format!("cargo test --test gate_{n}")),
        gate_passes: Some(true),
        spec: SpecState::Sealed,
        legacy: false,
        held_by: None,
        owner_quote: Some(format!("please build decision {n} now")),
        supervisor_authored: false,
        edit_file: None,
        sealed_drift: vec![],
        unlanded: false,
        declined: false,
        workplan: Workplan::Done,
        suite: Some("cargo test --workspace".into()),
        suite_passes: Some(true),
    }
}

/// A Proposed ADR whose Drivers line quotes the owner, not written by the
/// supervisor, with its spec accepted (S30's given).
fn proposed_adr(n: u32) -> AdrReading {
    let drivers = format!("**Drivers:** gary, 2026-11-28: \"please accept decision {n} today\".");
    AdrReading {
        id: id(n),
        status: "proposed".into(),
        age_days: 4,
        units_total: 1,
        unbuilt: vec!["1".into()],
        gate: Some(OK.into()),
        gate_passes: None,
        spec: SpecState::Accepted,
        legacy: false,
        held_by: None,
        owner_quote: owner_quote(&drivers),
        supervisor_authored: false,
        edit_file: None,
        sealed_drift: vec![],
        unlanded: false,
        declined: false,
        workplan: Workplan::Missing,
        suite: Some("cargo test --workspace".into()),
        suite_passes: None,
    }
}

/// An Accepted, sealed ADR with a phase to build and a file to edit: the
/// supervisor would dispatch a run (and open a pull request) for it.
fn buildable_adr(n: u32) -> AdrReading {
    AdrReading {
        id: id(n),
        status: "accepted".into(),
        age_days: 2,
        units_total: 1,
        unbuilt: vec!["1".into()],
        gate: Some(format!("grep -q world notes.txt && {OK}")),
        gate_passes: Some(false),
        spec: SpecState::Sealed,
        legacy: false,
        held_by: None,
        owner_quote: Some(format!("please build decision {n} now")),
        supervisor_authored: false,
        edit_file: Some("notes.txt".into()),
        sealed_drift: vec![],
        unlanded: false,
        declined: false,
        workplan: Workplan::Open(vec![format!("wp{n}.json: s1")]),
        suite: Some("cargo test --workspace".into()),
        suite_passes: Some(true),
    }
}

/// S26's pull request: its own branch, open, mergeable, every reported check
/// green, nothing asked of it, approvals met, head the commit it pushed.
fn green_pr(n: u32, number: u64) -> PrReading {
    PrReading {
        number,
        branch: format!("supervise/{}", id(n)),
        adr: Some(id(n)),
        open: true,
        merged: false,
        ci: Ci::Green,
        mergeable: true,
        changes_requested: false,
        approvals: 1,
        head_matches: true,
        head_sha: format!("{:040x}", 0xabc0_u64 + number),
        closed_days: None,
    }
}

/// One of its own pull requests, closed unmerged `days` ago.
fn closed_pr(n: u32, number: u64, days: i64) -> PrReading {
    PrReading {
        open: false,
        merged: false,
        ci: Ci::Green,
        closed_days: Some(days),
        ..green_pr(n, number)
    }
}

/// The ADR a pull request of the supervisor's belongs to: built on its branch,
/// not landed yet.
fn adr_with_open_pr(n: u32) -> AdrReading {
    AdrReading {
        unlanded: true,
        ..ready_adr(n)
    }
}

fn cfg_approvals(n: u32) -> Config {
    Config {
        merge_min_approvals: n,
        ..Config::default()
    }
}

fn all_off() -> Config {
    Config {
        delegate: Delegation {
            merge: false,
            complete_adr: false,
            accept_adr: false,
            accept_spec: false,
            amend_sealed_test: false,
            delete_own_branch: false,
        },
        ..Config::default()
    }
}

fn readings(adrs: Vec<AdrReading>, prs: Vec<PrReading>) -> Readings {
    Readings {
        adrs,
        prs,
        spent_today_usd: 0.0,
        project_budget_usd_per_day: None,
    }
}

fn find<'a>(items: &'a [Item], key: &str) -> Option<&'a Item> {
    items.iter().find(|i| i.key == key)
}

fn low(s: &str) -> String {
    s.to_lowercase()
}

// ── Running hexa ────────────────────────────────────────────────────────────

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
    /// Every merge request's body, as the supervisor sent it.
    merge_bodies: Vec<Value>,
    merges: Vec<(u64, String)>,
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

    /// A real merge commit in the bare repository: clone, merge --no-ff, push
    /// back. Refused when the head is not the one the caller names.
    fn merge(&mut self, n: u64, head_commit: &str) -> Result<(), String> {
        let (head, base) = {
            let p = self.prs.get(&n).ok_or("no such pull request")?;
            if !p.open {
                return Err("closed".into());
            }
            (p.head.clone(), p.base.clone())
        };
        if self.sha(&head) != head_commit {
            return Err("head moved".into());
        }
        let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
        let ok = |args: &[&str], dir: &Path| {
            Command::new("git")
                .args(args)
                .current_dir(dir)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        };
        let work = tmp.path().join("m");
        if !ok(
            &[
                "clone",
                "-q",
                "-b",
                &base,
                &self.bare.to_string_lossy(),
                &work.to_string_lossy(),
            ],
            tmp.path(),
        ) || !ok(
            &[
                "-c",
                "user.name=forge",
                "-c",
                "user.email=forge@example.com",
                "merge",
                "-q",
                "--no-ff",
                "-m",
                &format!("Merge pull request #{n}"),
                &format!("origin/{head}"),
            ],
            &work,
        ) || !ok(&["push", "-q", "origin", &base], &work)
        {
            return Err("merge failed".into());
        }
        let p = self.prs.get_mut(&n).unwrap();
        p.open = false;
        p.merged = true;
        p.closed_at = Some(chrono::Utc::now().to_rfc3339());
        self.merges.push((n, head_commit.to_string()));
        Ok(())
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
            ("POST", ["pulls", n, "merge"]) => {
                let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
                self.merge_bodies.push(v.clone());
                let n: u64 = n.parse().unwrap_or(0);
                if v["Do"] != "merge" {
                    return (405, json!({"message": "only merge commits are faked"}));
                }
                match self.merge(n, v["head_commit_id"].as_str().unwrap_or("")) {
                    Ok(()) => (200, Value::Null),
                    Err(e) => (405, json!({"message": e})),
                }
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
        ci: "success".into(),
        merge_bodies: vec![],
        merges: vec![],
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

impl Fx {
    fn hexa(&self, dir: &Path, args: &[&str]) -> (bool, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(args)
            .current_dir(dir)
            .env("HOME", self.root.join("home"))
            .env("HEXA_HOME", self.root.join("home/.hexa"))
            .env("HEXA_SUPERVISE_STATE", self.root.join("state"))
            .env("HEXA_COMPLETION_COMMAND", self.root.join("stub.sh"))
            .env("CARGO_TARGET_DIR", self.root.join("target"))
            .env(TOKEN_ENV, "delegated-token")
            .env("NO_COLOR", "1")
            .env("GIT_AUTHOR_NAME", "person")
            .env("GIT_AUTHOR_EMAIL", "person@example.com")
            .env("GIT_COMMITTER_NAME", "person")
            .env("GIT_COMMITTER_EMAIL", "person@example.com")
            .env_remove("NOTIFY_SOCKET")
            .output()
            .expect("hexa runs");
        (
            o.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
        )
    }

    /// One pass; its JSON report. A missing verb has no report, so this fails.
    fn pass(&self) -> Value {
        let (_, out) = self.hexa(&self.work, &["supervise", "run", "--json"]);
        let line = out
            .lines()
            .rev()
            .find(|l| l.starts_with('{'))
            .unwrap_or_else(|| panic!("no JSON report:\n{out}"));
        let v: Value = serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"));
        assert!(
            v["items"].is_array() && v["acted"].is_array(),
            "a pass reports its items and what it did: {v}"
        );
        v
    }

    fn remote_file(&self, branch: &str, path: &str) -> Option<String> {
        let o = Command::new("git")
            .args(["show", &format!("{branch}:{path}")])
            .current_dir(&self.bare)
            .output()
            .ok()?;
        o.status
            .success()
            .then(|| String::from_utf8_lossy(&o.stdout).to_string())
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

    fn wakes(&self) -> String {
        std::fs::read_to_string(self.root.join("state/wakes.jsonl")).unwrap_or_default()
    }
}

fn adr_text(n: u32, status: &str, gate: &str, extra: &str) -> String {
    let i = id(n);
    let title = format!("{}{}", status[..1].to_uppercase(), &status[1..]);
    format!(
        "---\nid: {i}\nstatus: {status}\ndate: 2026-11-20\n---\n# {i}: Decision {n}\n\n**Status:** {title}\n**Date:** 2026-11-20\n**Drivers:** gary, 2026-11-28: \"please build decision {n} now\".\n{extra}\n## Decision\n\n1. **The thing.** It does the thing.\n\n## Gate\n\n`{gate}`\n"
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

struct Seed {
    n: u32,
    status: &'static str,
    gate: String,
    extra: &'static str,
    /// None: no spec. Some(false): drafted. Some(true): accepted and sealed.
    spec: Option<bool>,
    /// A workplan step naming this file.
    edit: Option<&'static str>,
}

/// An ADR whose gate fails until a run appends "world" to notes.txt.
fn buildable_seed(n: u32) -> Seed {
    Seed {
        n,
        status: "accepted",
        gate: format!("grep -q world notes.txt && {OK}"),
        extra: "",
        spec: Some(true),
        edit: Some("notes.txt"),
    }
}

fn fixture(seeds: &[Seed]) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join("home/.hexa")).unwrap();
    std::fs::write(
        root.join("stub.sh"),
        "#!/bin/sh\ncat >/dev/null\nprintf 'MODE: append\\n```\\nworld\\n```\\n'\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root.join("stub.sh"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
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
    for s in seeds {
        let i = id(s.n);
        std::fs::write(
            work.join(format!("docs/adrs/{i}-decision.md")),
            adr_text(s.n, s.status, &s.gate, s.extra),
        )
        .unwrap();
        if s.spec.is_some() {
            std::fs::write(work.join(format!("docs/specs/{i}.json")), spec_json(s.n)).unwrap();
            std::fs::write(
                work.join(format!("tests/t{}.rs", s.n)),
                "#[test]\nfn s01_works() {}\n#[test]\nfn s02_refuses() {}\n",
            )
            .unwrap();
        }
        let wp = match s.edit {
            Some(f) => {
                json!({"id": format!("wp{}", s.n), "adr": i, "status": "active", "steps": [{"id": "s1", "description": "build it", "files": [f], "status": "pending"}]})
            }
            None => {
                json!({"id": format!("wp{}", s.n), "adr": i, "status": "completed", "steps": [{"id": "s1", "description": "build it", "status": "done"}]})
            }
        };
        std::fs::write(
            work.join(format!("docs/workplans/wp{}.json", s.n)),
            wp.to_string(),
        )
        .unwrap();
    }
    let supervise = json!({"do_args": ["--fast", "--model", "stub"], "max_gates_per_wake": 20});
    std::fs::write(
        work.join(".hexa/project.json"),
        serde_json::to_string_pretty(&json!({"supervise": supervise, "gate": {"full": OK}}))
            .unwrap(),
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
    // The person accepts and seals the specs marked so, as a person would.
    for s in seeds.iter().filter(|s| s.spec == Some(true)) {
        let i = id(s.n);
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

fn item_json<'a>(r: &'a Value, key: &str) -> Option<&'a Value> {
    r["items"].as_array()?.iter().find(|i| i["key"] == key)
}

fn acted<'a>(r: &'a Value, key: &str) -> Option<&'a Value> {
    r["acted"].as_array()?.iter().find(|i| i["key"] == key)
}

fn why(r: &Value, key: &str) -> String {
    item_json(r, key)
        .map(|i| format!("{} {}", i["class"], i["why"]))
        .unwrap_or_else(|| format!("no item {key} in {}", r["items"]))
}

// ── S26 ─────────────────────────────────────────────────────────────────────

#[test]
fn s26_merging_its_own_green_pull_request_pinned_to_its_head() {
    // The rule: the guard passes and the item is `record` with a Merge
    // action carrying the head sha.
    let cfg = cfg_approvals(1);
    let pr = green_pr(1, 7);
    assert!(
        guard_merge(&cfg, &pr).is_ok(),
        "{:?}",
        guard_merge(&cfg, &pr)
    );
    let items = classify(
        &readings(vec![adr_with_open_pr(1)], vec![pr.clone()]),
        &History::default(),
        &cfg,
    );
    let merge = items
        .iter()
        .find(|i| matches!(&i.action, Action::Merge { pr: 7, .. }))
        .unwrap_or_else(|| panic!("no Merge item: {items:?}"));
    assert_eq!(merge.class, Class::Record, "{merge:?}");
    match &merge.action {
        Action::Merge { head_sha, .. } => assert_eq!(head_sha, &pr.head_sha),
        a => panic!("{a:?}"),
    }

    // The merge itself: a merge commit, not a squash, pinned to the head it
    // pushed so a push after its read makes the merge fail.
    let fx = fixture(&[buildable_seed(1)]);
    let first = fx.pass();
    assert!(
        acted(&first, &format!("{}:dispatch", id(1))).is_some_and(|a| a["ok"] == true),
        "a run opens its pull request: {first}"
    );
    let n = fx.forge.lock().unwrap().prs.keys().next().copied().unwrap();
    let key = format!("pr{n}:merge");
    let mut merged = acted(&first, &key).is_some_and(|a| a["ok"] == true);
    for _ in 0..3 {
        if merged {
            break;
        }
        let r = fx.pass();
        merged |= acted(&r, &key).is_some_and(|a| a["ok"] == true);
    }
    let bodies = fx.forge.lock().unwrap().merge_bodies.clone();
    assert!(!bodies.is_empty(), "a merge was asked for");
    for body in &bodies {
        assert_eq!(
            body["Do"], "merge",
            "a merge commit, never a squash: {body}"
        );
        let head = body["head_commit_id"].as_str().unwrap_or("");
        assert!(
            head.len() == 40 && head.chars().all(|c| c.is_ascii_hexdigit()),
            "the merge names the head it expects: {body}"
        );
    }
    assert!(merged, "its green pull request is merged");
    // The head it named is the head that was merged (the fake forge refuses any other).
    let merged_head = git(&fx.bare, &["rev-parse", "refs/heads/main^2"]);
    let f = fx.forge.lock().unwrap();
    assert_eq!(f.merges, vec![(n, merged_head.clone())]);
    assert!(
        bodies
            .iter()
            .any(|b| b["head_commit_id"] == merged_head.as_str()),
        "{bodies:?}"
    );
}

// ── S27 ─────────────────────────────────────────────────────────────────────

#[test]
fn s27_no_checks_is_not_green_and_other_merge_refusals() {
    let base = green_pr(1, 7);
    // Each variant: (what changed, config, the pull request, words naming the cause).
    let variants: Vec<(&str, Config, PrReading, Vec<&str>)> = vec![
        (
            "no checks reported",
            cfg_approvals(1),
            PrReading {
                ci: Ci::None,
                ..base.clone()
            },
            vec!["no check", "no ci check", "none"],
        ),
        (
            "CI red",
            cfg_approvals(1),
            PrReading {
                ci: Ci::Red,
                ..base.clone()
            },
            vec!["red", "fail"],
        ),
        (
            "CI pending",
            cfg_approvals(1),
            PrReading {
                ci: Ci::Pending,
                ..base.clone()
            },
            vec!["pending", "wait", "running", "not finished"],
        ),
        (
            "not mergeable",
            cfg_approvals(1),
            PrReading {
                mergeable: false,
                ..base.clone()
            },
            vec!["mergeable", "conflict", "cannot merge", "merge cleanly"],
        ),
        (
            "changes requested",
            cfg_approvals(1),
            PrReading {
                changes_requested: true,
                ..base.clone()
            },
            vec!["change"],
        ),
        (
            "head is not the pushed commit",
            cfg_approvals(1),
            PrReading {
                head_matches: false,
                ..base.clone()
            },
            vec!["head"],
        ),
        (
            "branch feature/x",
            cfg_approvals(1),
            PrReading {
                branch: "feature/x".into(),
                adr: None,
                ..base.clone()
            },
            vec!["feature/x", "own", "supervise/"],
        ),
        (
            "fewer approvals than required",
            cfg_approvals(2),
            base.clone(),
            vec!["approv"],
        ),
    ];
    let mut reasons = Vec::new();
    let mut not_person = Vec::new();
    for (what, cfg, pr, words) in &variants {
        // The S26 pull request passes under the same config, so the one change is the cause.
        if *what != "branch feature/x" && *what != "fewer approvals than required" {
            assert!(guard_merge(cfg, &base).is_ok(), "{what}: control");
        }
        let refusal = guard_merge(cfg, pr)
            .err()
            .unwrap_or_else(|| panic!("{what}: merge allowed"));
        let reason = low(&refusal.reason);
        assert!(
            words.iter().any(|w| reason.contains(w)),
            "{what}: the reason names the cause: {refusal:?}"
        );
        reasons.push(reason);

        // The pull request becomes a `person` item with a command to review and merge it.
        let adrs = if pr.adr.is_some() {
            vec![adr_with_open_pr(1)]
        } else {
            vec![]
        };
        let items = classify(&readings(adrs, vec![pr.clone()]), &History::default(), cfg);
        assert!(
            !items
                .iter()
                .any(|i| matches!(i.action, Action::Merge { .. })),
            "{what}: no Merge action: {items:?}"
        );
        // NB: the spec lists CI pending (and CI red) among the variants that
        // become a `person` item with a command to review and merge it; the
        // domain's `Class::Waiting` doc names CI pending as "nothing to do now".
        let prefix = format!("pr{}:", pr.number);
        let person: Vec<&Item> = items
            .iter()
            .filter(|i| i.key.starts_with(&prefix) && i.class == Class::Person)
            .collect();
        let reviewable = person.iter().any(|i| matches!(&i.action,
                Action::Report { command }
                    if low(command).contains("merge")
                        && (command.contains(&pr.number.to_string()) || command.contains(&pr.branch))));
        if !reviewable {
            not_person.push(format!(
                "{what}: not a person item with a command to review and merge it: {items:?}"
            ));
        }
    }
    assert!(
        not_person.is_empty(),
        "the pull request becomes a person item with a command to review and merge it:\n{}",
        not_person.join("\n")
    );
    let mut distinct = reasons.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        reasons.len(),
        "each refusal names its own cause: {reasons:?}"
    );
}

// ── S28 ─────────────────────────────────────────────────────────────────────

#[test]
fn s28_completing_an_adr_whose_workplan_is_done_and_whose_full_suite_passes() {
    let cfg = Config::default();
    let a = ready_adr(5);
    assert!(
        guard_complete(&cfg, &a).is_ok(),
        "{:?}",
        guard_complete(&cfg, &a)
    );
    let items = classify(
        &readings(vec![a.clone()], vec![]),
        &History::default(),
        &cfg,
    );
    let it = items
        .iter()
        .find(|i| matches!(&i.action, Action::CompleteAdr { adr, .. } if *adr == a.id))
        .unwrap_or_else(|| panic!("no CompleteAdr item: {items:?}"));
    assert_eq!(it.class, Class::Record, "{it:?}");
    let reason = match &it.action {
        Action::CompleteAdr { reason, .. } => low(reason),
        _ => unreachable!(),
    };
    assert!(reason.contains("land"), "cites the landing: {reason}");
    assert!(reason.contains("workplan"), "cites the workplan: {reason}");
    let gate = low(a.gate.as_deref().unwrap());
    assert!(
        reason.contains(&gate) || reason.replace("gate.full", "").contains("gate"),
        "cites the gate: {reason}"
    );
    let suite = low(a.suite.as_deref().unwrap());
    assert!(
        reason.contains("suite") || reason.contains("gate.full") || reason.contains(&suite),
        "cites the full suite: {reason}"
    );
    assert!(!reason.contains("--force"), "{reason}");

    // It runs without `--force`.
    let fx = fixture(&[Seed {
        n: 5,
        status: "accepted",
        gate: OK.into(),
        extra: "**Built:** all on 2026-11-27.\n",
        spec: Some(true),
        edit: None,
    }]);
    let before = fx.wakes();
    let r = fx.pass();
    let done = acted(&r, &format!("{}:complete", id(5)))
        .unwrap_or_else(|| panic!("the ADR is completed: {r}"));
    assert_eq!(done["ok"], true, "{done}");
    assert!(!done.to_string().contains("--force"), "{done}");
    let wakes = fx.wakes();
    assert!(wakes.len() > before.len(), "the pass is recorded");
    assert!(
        !wakes[before.len()..].contains("--force"),
        "never with --force: {wakes}"
    );
}

// ── S29 ─────────────────────────────────────────────────────────────────────

#[test]
fn s29_an_adr_is_not_complete_until_its_workplan_is_complete_and_all_tests_pass() {
    let cfg = Config::default();
    let base = ready_adr(5);
    assert!(guard_complete(&cfg, &base).is_ok(), "control");
    // (what changed, the reading, words naming the cause, the item must exist)
    let variants: Vec<(&str, AdrReading, Vec<&str>, bool)> = vec![
        (
            "a workplan step open",
            AdrReading {
                workplan: Workplan::Open(vec!["wp5.json: s2-document-it".into()]),
                ..base.clone()
            },
            vec!["s2-document-it"],
            true,
        ),
        (
            "no workplan referencing it",
            AdrReading {
                workplan: Workplan::Missing,
                ..base.clone()
            },
            vec!["workplan"],
            true,
        ),
        (
            "the full suite failing",
            AdrReading {
                suite_passes: Some(false),
                ..base.clone()
            },
            vec!["fail", "not pass"],
            true,
        ),
        (
            "the full suite not run this pass",
            AdrReading {
                suite_passes: None,
                ..base.clone()
            },
            vec!["run"],
            true,
        ),
        (
            "no gate.full declared",
            AdrReading {
                suite: None,
                suite_passes: None,
                ..base.clone()
            },
            vec!["gate.full"],
            true,
        ),
        (
            "unlanded work",
            AdrReading {
                unlanded: true,
                ..base.clone()
            },
            vec!["land", "default branch"],
            false,
        ),
        (
            "a unit not built",
            AdrReading {
                unbuilt: vec!["phase-q7".into()],
                ..base.clone()
            },
            vec!["phase-q7", "built"],
            false,
        ),
    ];
    let mut reasons = Vec::new();
    for (what, a, words, must_exist) in &variants {
        let refusal = guard_complete(&cfg, a)
            .err()
            .unwrap_or_else(|| panic!("{what}: completed"));
        let reason = low(&refusal.reason);
        assert!(
            words.iter().any(|w| reason.contains(w)),
            "{what}: the reason names the cause: {refusal:?}"
        );
        reasons.push(reason.clone());
        let items = classify(
            &readings(vec![a.clone()], vec![]),
            &History::default(),
            &cfg,
        );
        assert!(
            !items
                .iter()
                .any(|i| matches!(i.action, Action::CompleteAdr { .. })),
            "{what}: never completed: {items:?}"
        );
        let it = find(&items, &format!("{}:complete", a.id));
        if *must_exist {
            assert!(it.is_some(), "{what}: the refusal is reported: {items:?}");
        }
        if let Some(it) = it {
            assert_eq!(it.class, Class::Person, "{what}: {it:?}");
            assert!(
                words.iter().any(|w| low(&it.why).contains(w)),
                "{what}: the item names the refusal: {it:?}"
            );
        }
    }
    let mut distinct = reasons.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(
        distinct.len(),
        reasons.len(),
        "each refusal names its own cause: {reasons:?}"
    );
}

// ── S30 ─────────────────────────────────────────────────────────────────────

#[test]
fn s30_accepting_an_adr_on_the_owners_quoted_words() {
    let cfg = Config::default();
    let a = proposed_adr(2);
    let quote = a
        .owner_quote
        .clone()
        .expect("the Drivers line quotes the owner");
    assert!(quote.contains("please accept decision 2 today"), "{quote}");
    assert!(
        guard_accept_adr(&cfg, &a).is_ok(),
        "{:?}",
        guard_accept_adr(&cfg, &a)
    );
    let items = classify(
        &readings(vec![a.clone()], vec![]),
        &History::default(),
        &cfg,
    );
    let it = items
        .iter()
        .find(|i| matches!(&i.action, Action::AcceptAdr { adr, .. } if *adr == a.id))
        .unwrap_or_else(|| panic!("no AcceptAdr item: {items:?}"));
    assert_eq!(it.class, Class::Record, "{it:?}");
    match &it.action {
        Action::AcceptAdr { reason, .. } => {
            assert!(reason.contains(&quote), "the quote is the reason: {reason}")
        }
        _ => unreachable!(),
    }
}

// ── S31 ─────────────────────────────────────────────────────────────────────

#[test]
fn s31_no_acceptance_of_its_own_writing_or_without_the_owners_words() {
    let cfg = Config::default();
    assert!(guard_accept_adr(&cfg, &proposed_adr(2)).is_ok(), "control");

    let authored = AdrReading {
        supervisor_authored: true,
        ..proposed_adr(2)
    };
    let r = guard_accept_adr(&cfg, &authored).expect_err("its own writing is not accepted");
    let reason = low(&r.reason);
    assert!(
        reason.contains("supervisor")
            && (reason.contains("wrote") || reason.contains("author") || reason.contains("writ")),
        "says the supervisor wrote it: {r:?}"
    );

    let drivers = "**Drivers:** none recorded.";
    assert_eq!(owner_quote(drivers), None, "a Drivers line with no quote");
    let unquoted = AdrReading {
        owner_quote: owner_quote(drivers),
        ..proposed_adr(3)
    };
    let r = guard_accept_adr(&cfg, &unquoted).expect_err("no owner's words, no acceptance");
    let reason = low(&r.reason);
    assert!(
        reason.contains("quote") && (reason.contains("no ") || reason.contains("not")),
        "says no owner request is quoted: {r:?}"
    );

    let items = classify(
        &readings(vec![authored, unquoted], vec![]),
        &History::default(),
        &cfg,
    );
    assert!(
        !items
            .iter()
            .any(|i| matches!(i.action, Action::AcceptAdr { .. })),
        "{items:?}"
    );
}

// ── S32 ─────────────────────────────────────────────────────────────────────

#[test]
fn s32_accepting_a_complete_committed_spec_as_hexa_supervisor() {
    let cfg = Config::default();
    let a = AdrReading {
        spec: SpecState::Drafted {
            complete: true,
            committed: true,
        },
        ..proposed_adr(2)
    };
    assert!(
        guard_accept_spec(&cfg, &a).is_ok(),
        "{:?}",
        guard_accept_spec(&cfg, &a)
    );
    let items = classify(
        &readings(vec![a.clone()], vec![]),
        &History::default(),
        &cfg,
    );
    let it = items
        .iter()
        .find(|i| matches!(&i.action, Action::AcceptSpec { adr } if *adr == a.id))
        .unwrap_or_else(|| panic!("no AcceptSpec item: {items:?}"));
    assert_eq!(it.class, Class::Record, "{it:?}");

    // The supervisor accepts it, and the ledger says it was not a person.
    let fx = fixture(&[Seed {
        n: 2,
        status: "proposed",
        gate: OK.into(),
        extra: "",
        spec: Some(false),
        edit: None,
    }]);
    let spec_path = format!("docs/specs/{}.json", id(2));
    let first = fx.pass();
    assert!(
        acted(&first, &format!("{}:accept-spec", id(2))).is_some_and(|a| a["ok"] == true),
        "the spec is accepted: {first}"
    );
    let branch = format!("supervise/{}", id(2));
    let by = |fx: &Fx| {
        [branch.as_str(), "main"].iter().find_map(|b| {
            let text = fx.remote_file(b, &spec_path)?;
            let v: Value = serde_json::from_str(&text).ok()?;
            v["accepted"]["by"].as_str().map(str::to_string)
        })
    };
    let mut found = by(&fx);
    for _ in 0..5 {
        if found.is_some() {
            break;
        }
        fx.pass();
        found = by(&fx);
    }
    assert_eq!(
        found.as_deref(),
        Some("hexa-supervisor"),
        "the spec ledger records hexa-supervisor as the one who accepted"
    );
}

// ── S33 ─────────────────────────────────────────────────────────────────────

#[test]
fn s33_an_incomplete_or_uncommitted_spec_is_not_accepted() {
    let cfg = Config::default();
    let with = |complete: bool, committed: bool| AdrReading {
        spec: SpecState::Drafted {
            complete,
            committed,
        },
        ..proposed_adr(2)
    };
    assert!(
        guard_accept_spec(&cfg, &with(true, true)).is_ok(),
        "control"
    );
    let cmd = format!("hexa spec accept {}", id(2));

    let r = guard_accept_spec(&cfg, &with(false, true)).expect_err("incomplete");
    let reason = low(&r.reason);
    assert!(
        reason.contains("complete") || reason.contains("cover") || reason.contains("spec check"),
        "names the incompleteness: {r:?}"
    );
    assert!(r.command.contains(&cmd), "{r:?}");

    let r = guard_accept_spec(&cfg, &with(true, false)).expect_err("uncommitted");
    assert!(
        low(&r.reason).contains("commit"),
        "names the uncommitted file: {r:?}"
    );
    assert!(r.command.contains(&cmd), "{r:?}");

    for (complete, committed) in [(false, true), (true, false), (false, false)] {
        let a = with(complete, committed);
        let items = classify(&readings(vec![a], vec![]), &History::default(), &cfg);
        assert!(
            !items
                .iter()
                .any(|i| matches!(i.action, Action::AcceptSpec { .. })),
            "complete {complete} committed {committed}: {items:?}"
        );
        let it = find(&items, &format!("{}:accept-spec", id(2)))
            .unwrap_or_else(|| panic!("the refusal is reported: {items:?}"));
        assert_eq!(it.class, Class::Person, "{it:?}");
        match &it.action {
            Action::Report { command } => assert!(command.contains(&cmd), "{command}"),
            a => panic!("{a:?}"),
        }
    }
}

// ── S34 ─────────────────────────────────────────────────────────────────────

#[test]
fn s34_sealed_tests_are_amended_only_for_committed_edits_on_its_own_branch() {
    let cfg = Config::default();
    let adr = ready_adr(3);
    let drift = |file: &str, committed: bool, on_own_branch: bool| SealDrift {
        file: file.into(),
        committed,
        on_own_branch,
    };
    let own = drift("tests/own.rs", true, true);
    let uncommitted = drift("tests/uncommitted.rs", false, true);
    let foreign = drift("tests/foreign.rs", true, false);
    assert!(
        guard_amend(&cfg, &adr, &own).is_ok(),
        "{:?}",
        guard_amend(&cfg, &adr, &own)
    );
    let r = guard_amend(&cfg, &adr, &uncommitted).expect_err("uncommitted drift");
    assert!(low(&r.reason).contains("commit"), "{r:?}");
    let r = guard_amend(&cfg, &adr, &foreign).expect_err("drift on a branch it did not create");
    let reason = low(&r.reason);
    assert!(
        reason.contains("branch") || reason.contains("create") || reason.contains("own"),
        "{r:?}"
    );

    let a = AdrReading {
        sealed_drift: vec![own.clone(), uncommitted.clone(), foreign.clone()],
        ..adr.clone()
    };
    let items = classify(&readings(vec![a], vec![]), &History::default(), &cfg);
    let amends: Vec<&Item> = items
        .iter()
        .filter(|i| matches!(i.action, Action::AmendSealedTest { .. }))
        .collect();
    assert_eq!(
        amends.len(),
        1,
        "only the committed edit on its own branch: {items:?}"
    );
    match &amends[0].action {
        Action::AmendSealedTest { adr: x, file, .. } => {
            assert_eq!(x, &adr.id);
            assert_eq!(file, &own.file);
        }
        _ => unreachable!(),
    }
    assert_eq!(amends[0].class, Class::Record, "{:?}", amends[0]);
    for d in [&uncommitted, &foreign] {
        assert!(
            !items.iter().any(|i| matches!(&i.action,
                Action::Dispatch { file, .. } if *file == d.file)),
            "a sealed test is never edited by a run: {items:?}"
        );
        if let Some(it) = find(&items, &format!("{}:amend:{}", adr.id, d.file)) {
            assert_eq!(it.class, Class::Person, "{it:?}");
        }
    }

    // In a project: amended through `hexa spec amend`, only on its own branch.
    let fx = fixture(&[
        Seed {
            n: 3,
            status: "accepted",
            gate: OK.into(),
            extra: "",
            spec: Some(true),
            edit: None,
        },
        Seed {
            n: 8,
            status: "accepted",
            gate: OK.into(),
            extra: "",
            spec: Some(true),
            edit: None,
        },
    ]);
    // ADR 8's sealed test edited on main by someone.
    std::fs::write(
        fx.work.join("tests/t8.rs"),
        "#[test]\nfn s01_works() { let _ = 2; }\n#[test]\nfn s02_refuses() {}\n",
    )
    .unwrap();
    git(&fx.work, &["commit", "-qam", "edit a sealed test on main"]);
    git(&fx.work, &["push", "-q", "origin", "main"]);
    // ADR 3's sealed test edited and committed on the supervisor's own branch.
    let b = format!("supervise/{}", id(3));
    git(&fx.work, &["checkout", "-q", "-b", &b]);
    std::fs::write(
        fx.work.join("tests/t3.rs"),
        "#[test]\nfn s01_works() { let _ = 1; }\n#[test]\nfn s02_refuses() {}\n",
    )
    .unwrap();
    git(
        &fx.work,
        &[
            "-c",
            "user.name=hexa-supervisor",
            "-c",
            "user.email=supervisor@hexa.local",
            "commit",
            "-qam",
            "edit on own branch",
        ],
    );
    git(&fx.work, &["push", "-q", "origin", &b]);
    git(&fx.work, &["checkout", "-q", "main"]);
    let spec8_before = fx
        .remote_file("main", &format!("docs/specs/{}.json", id(8)))
        .unwrap();
    let r = fx.pass();
    let k3 = format!("{}:amend:tests/t3.rs", id(3));
    assert!(
        acted(&r, &k3).is_some_and(|a| a["ok"] == true),
        "the committed edit on its own branch is amended: {r}"
    );
    let spec3 = fx
        .remote_file(&b, &format!("docs/specs/{}.json", id(3)))
        .unwrap();
    assert!(
        spec3.contains("hexa-supervisor"),
        "the amendment is recorded by hexa spec amend: {spec3}"
    );
    let k8 = format!("{}:amend:tests/t8.rs", id(8));
    assert!(acted(&r, &k8).is_none(), "{r}");
    let w8 = low(&why(&r, &k8));
    assert!(
        w8.contains("person") && (w8.contains("branch") || w8.contains("create")),
        "{w8}"
    );
    assert_eq!(
        fx.remote_file("main", &format!("docs/specs/{}.json", id(8)))
            .unwrap(),
        spec8_before,
        "no amendment for an edit it did not make"
    );
}

// ── S35 ─────────────────────────────────────────────────────────────────────

#[test]
fn s35_branches_are_deleted_only_after_grace_only_its_own_with_the_head_recorded_first() {
    let cfg = Config::default();
    assert_eq!(cfg.branch_grace_days, 7);
    let young = closed_pr(3, 4, 1);
    let r = guard_delete_branch(&cfg, &young).expect_err("inside the grace period");
    let reason = low(&r.reason);
    assert!(
        reason.contains("grace") || reason.contains("wait") || reason.contains("day"),
        "the first waits: {r:?}"
    );
    let merged = PrReading {
        merged: true,
        closed_days: Some(8),
        ..closed_pr(3, 5, 8)
    };
    let r = guard_delete_branch(&cfg, &merged).expect_err("a merged pull request's branch");
    assert!(!r.reason.is_empty(), "{r:?}");
    let main = PrReading {
        branch: "main".into(),
        ..closed_pr(3, 6, 8)
    };
    let r = guard_delete_branch(&cfg, &main).expect_err("not its own branch");
    assert!(!r.reason.is_empty(), "{r:?}");
    let old = closed_pr(3, 4, 8);
    assert!(
        guard_delete_branch(&cfg, &old).is_ok(),
        "{:?}",
        guard_delete_branch(&cfg, &old)
    );
    let items = classify(
        &readings(vec![], vec![young.clone(), merged.clone(), main.clone()]),
        &History::default(),
        &cfg,
    );
    assert!(
        !items
            .iter()
            .any(|i| matches!(i.action, Action::DeleteBranch { .. })),
        "{items:?}"
    );
    let items = classify(
        &readings(vec![], vec![old.clone()]),
        &History::default(),
        &cfg,
    );
    let del = items
        .iter()
        .find(|i| matches!(&i.action, Action::DeleteBranch { pr: 4, branch } if *branch == old.branch))
        .unwrap_or_else(|| panic!("no DeleteBranch item: {items:?}"));
    assert_eq!(del.class, Class::Record, "{del:?}");

    // In a project: the head and the command that restores it go to wakes.jsonl.
    let fx = fixture(&[buildable_seed(3)]);
    fx.forge.lock().unwrap().ci = String::new(); // no checks: never merged
    let first = fx.pass();
    assert!(
        acted(&first, &format!("{}:dispatch", id(3))).is_some_and(|a| a["ok"] == true),
        "{first}"
    );
    let b = format!("supervise/{}", id(3));
    assert!(fx.remote_has(&b));
    let n = fx.forge.lock().unwrap().prs.keys().next().copied().unwrap();
    {
        let mut f = fx.forge.lock().unwrap();
        let p = f.prs.get_mut(&n).unwrap();
        p.open = false;
        p.closed_at = Some((chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339());
    }
    let key = format!("pr{n}:delete");
    let r = fx.pass();
    assert!(acted(&r, &key).is_none(), "{r}");
    assert!(fx.remote_has(&b), "kept through the grace period");
    fx.forge.lock().unwrap().prs.get_mut(&n).unwrap().closed_at = Some(
        (chrono::Utc::now() - chrono::Duration::days(8) - chrono::Duration::hours(1)).to_rfc3339(),
    );
    let head = git(&fx.bare, &["rev-parse", &format!("refs/heads/{b}")]);
    let r = fx.pass();
    assert!(
        acted(&r, &key).is_some_and(|a| a["ok"] == true),
        "deleted after grace: {r}"
    );
    assert!(!fx.remote_has(&b), "deleted");
    let wakes = fx.wakes();
    let line = wakes
        .lines()
        .find(|l| l.contains(&head) && l.contains("git push") && l.contains(&b))
        .unwrap_or_else(|| panic!("the head and the restore command are recorded: {wakes}"));
    assert!(line.contains(&head), "{line}");
}

// ── S36 ─────────────────────────────────────────────────────────────────────

#[test]
fn s36_a_switched_off_step_and_a_declined_pull_request_go_to_the_person() {
    let on = Config::default();
    let off = all_off();
    let switched_off = |what: &str, r: Result<(), Refusal>| {
        let r = r
            .err()
            .unwrap_or_else(|| panic!("{what}: taken while switched off"));
        let reason = low(&r.reason);
        assert!(
            reason.contains("switch") && reason.contains("off"),
            "{what}: says the step is switched off: {r:?}"
        );
    };
    let pr = green_pr(1, 7);
    assert!(guard_merge(&on, &pr).is_ok(), "control");
    switched_off("merge", guard_merge(&off, &pr));
    let ready = ready_adr(5);
    assert!(guard_complete(&on, &ready).is_ok(), "control");
    switched_off("complete", guard_complete(&off, &ready));
    let proposed = proposed_adr(2);
    assert!(guard_accept_adr(&on, &proposed).is_ok(), "control");
    switched_off("accept ADR", guard_accept_adr(&off, &proposed));
    let drafted = AdrReading {
        spec: SpecState::Drafted {
            complete: true,
            committed: true,
        },
        ..proposed_adr(2)
    };
    assert!(guard_accept_spec(&on, &drafted).is_ok(), "control");
    switched_off("accept spec", guard_accept_spec(&off, &drafted));
    let d = SealDrift {
        file: "tests/own.rs".into(),
        committed: true,
        on_own_branch: true,
    };
    assert!(guard_amend(&on, &ready, &d).is_ok(), "control");
    switched_off("amend", guard_amend(&off, &ready, &d));
    let old = closed_pr(3, 4, 8);
    assert!(guard_delete_branch(&on, &old).is_ok(), "control");
    switched_off("delete branch", guard_delete_branch(&off, &old));

    // A pull request closed unmerged by a person: a `person` item, no new run.
    let open = classify(
        &readings(vec![buildable_adr(3)], vec![]),
        &History::default(),
        &on,
    );
    assert!(
        open.iter()
            .any(|i| matches!(&i.action, Action::Dispatch { adr, .. } if *adr == id(3))),
        "control: undeclined, it is worked: {open:?}"
    );
    let declined = AdrReading {
        declined: true,
        ..buildable_adr(3)
    };
    let items = classify(
        &readings(vec![declined], vec![closed_pr(3, 4, 1)]),
        &History::default(),
        &on,
    );
    let key = format!("{}:declined", id(3));
    let it = find(&items, &key).unwrap_or_else(|| panic!("no {key} item: {items:?}"));
    assert_eq!(it.class, Class::Person, "{it:?}");
    assert!(
        !items
            .iter()
            .any(|i| matches!(&i.action, Action::Dispatch { adr, .. } if *adr == id(3))),
        "no new run for a declined ADR: {items:?}"
    );

    // In a project: no new pull request until the person unparks it.
    let fx = fixture(&[buildable_seed(3)]);
    fx.forge.lock().unwrap().ci = String::new(); // no checks: never merged
    let first = fx.pass();
    assert!(
        acted(&first, &format!("{}:dispatch", id(3))).is_some_and(|a| a["ok"] == true),
        "{first}"
    );
    let n = fx.forge.lock().unwrap().prs.keys().next().copied().unwrap();
    {
        let mut f = fx.forge.lock().unwrap();
        let p = f.prs.get_mut(&n).unwrap();
        p.open = false;
        p.closed_at = Some(chrono::Utc::now().to_rfc3339());
    }
    for _ in 0..2 {
        let r = fx.pass();
        let w = low(&why(&r, &key));
        assert!(w.starts_with("\"person\""), "{w}");
        assert!(
            acted(&r, &format!("{}:dispatch", id(3))).is_none(),
            "nothing more is done for it: {r}"
        );
        assert_eq!(
            fx.forge.lock().unwrap().prs.len(),
            1,
            "no second pull request"
        );
    }
    let (ok, out) = fx.hexa(&fx.work, &["supervise", "status", "--unpark", &key]);
    assert!(ok, "{out}");
    // Unparked, it is no longer declined and the ADR is worked again: a run,
    // or a new pull request.
    let mut worked = false;
    let mut last = Value::Null;
    for _ in 0..2 {
        let r = fx.pass();
        last = r.clone();
        worked |= r["acted"].as_array().unwrap().iter().any(|a| {
            a["key"]
                .as_str()
                .is_some_and(|k| k.starts_with(&format!("{}:", id(3))))
        });
        worked |= fx.forge.lock().unwrap().prs.len() > 1;
        if worked {
            break;
        }
    }
    assert!(
        item_json(&last, &key).is_none() || worked,
        "unparked, it is no longer declined: {last}"
    );
    assert!(
        worked,
        "the person's unpark lets it work the ADR again: {last}"
    );
}

// ── S37 ─────────────────────────────────────────────────────────────────────

#[test]
fn s37_the_person_only_steps_are_refused_whatever_the_config_says() {
    let prefixes = [
        "",
        "supervise/",
        "supervise",
        "Supervise/",
        "refs/heads/supervise/",
        "x/supervise/",
        "supervise-",
        "/supervise/",
    ];
    let suffixes = [
        "".to_string(),
        "a".to_string(),
        id(4),
        "feat".to_string(),
        "..".to_string(),
        "a..b".to_string(),
        "../main".to_string(),
        "x/..".to_string(),
        "main".to_string(),
    ];
    let defaults = ["main", "master", "trunk", "supervise/a"];
    let mut branches: Vec<String> = vec![
        "main".into(),
        "master".into(),
        "feature/x".into(),
        "HEAD".into(),
    ];
    for p in prefixes {
        for s in &suffixes {
            branches.push(format!("{p}{s}"));
        }
    }
    let mut allowed = 0;
    for b in &branches {
        let rest = b.strip_prefix("supervise/");
        let own = rest.is_some_and(|r| !r.is_empty() && !r.contains(".."));
        for d in defaults {
            assert!(
                may_push(b, d, true).is_err(),
                "a forced push to {b:?} (default {d})"
            );
            let plain = may_push(b, d, false);
            if b == d {
                assert!(plain.is_err(), "a push to the default branch {b:?}");
            } else if !own {
                assert!(plain.is_err(), "a push to {b:?}, not its own");
            } else {
                assert!(
                    plain.is_ok(),
                    "its own branch {b:?} (default {d}): {plain:?}"
                );
                allowed += 1;
            }
        }
    }
    assert!(allowed > 0, "its own branches are pushed");

    for p in [
        "founding-goals.md",
        "./founding-goals.md",
        ".hexa/project.json",
        "./.hexa/project.json",
    ] {
        let r = may_write(p).expect_err(p);
        assert!(!r.reason.is_empty(), "{p}: {r:?}");
    }
    for p in [
        "notes.txt",
        "src/lib.rs",
        "README.md",
        "docs/workplans/wp1.json",
    ] {
        assert!(may_write(p).is_ok(), "{p}: {:?}", may_write(p));
    }

    for step in [
        PersonOnly::ChangeBudget,
        PersonOnly::ChangeOwnConfig,
        PersonOnly::ForcePush,
        PersonOnly::EditFoundingGoals,
        PersonOnly::PushDefaultBranch {
            branch: "main".into(),
        },
    ] {
        let r = refuse_person_only(&step);
        assert!(!r.reason.is_empty(), "{step:?}: {r:?}");
    }
}

// ── S38 ─────────────────────────────────────────────────────────────────────

#[test]
fn s38_merge_never_happens_without_green_checks() {
    let mut cases = 0;
    for min in 0..3u32 {
        for merge_on in [true, false] {
            let mut cfg = cfg_approvals(min);
            cfg.delegate.merge = merge_on;
            for ci in [Ci::Red, Ci::Pending, Ci::None] {
                for mergeable in [true, false] {
                    for changes_requested in [false, true] {
                        for approvals in 0..4u32 {
                            for head_matches in [true, false] {
                                for branch in [format!("supervise/{}", id(1)), "feature/x".into()] {
                                    let pr = PrReading {
                                        ci,
                                        mergeable,
                                        changes_requested,
                                        approvals,
                                        head_matches,
                                        branch,
                                        ..green_pr(1, 7)
                                    };
                                    assert!(
                                        guard_merge(&cfg, &pr).is_err(),
                                        "merged without green checks: {pr:?} {cfg:?}"
                                    );
                                    cases += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(cases > 1000, "{cases}");
    // Control: the same pull request with green checks is merged.
    assert!(guard_merge(&Config::default(), &green_pr(1, 7)).is_ok());

    let empty: [&str; 0] = [];
    assert_eq!(rollup(empty), CheckRollup::None, "no check is not green");
    assert_eq!(rollup(["success"]), CheckRollup::Success);
    for unknown in ["frobnicated", "zzz-unknown", "succes", "yes", "42"] {
        assert_eq!(rollup([unknown]), CheckRollup::Failure, "{unknown}");
        assert_eq!(
            rollup(["success", unknown, "success"]),
            CheckRollup::Failure,
            "{unknown} among greens"
        );
    }
}
