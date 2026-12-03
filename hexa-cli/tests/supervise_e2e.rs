//! `hexa supervise` end to end (ADR-2611290029), in a throwaway project:
//! a bare repository as the remote, a stub in place of the model, and a fake
//! Forgejo API that opens, reports on and merges pull requests for real in the
//! bare repository. Nothing here reaches a network or a real forge.
//!
//! Ids are assembled at run time: the citation checker scans source, and a
//! literal id here would claim a decision exists.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

const TOKEN_ENV: &str = "SUPERVISE_E2E_TOKEN";
const OK: &str = "echo 'test result: ok. 1 passed; 0 failed'";

fn id(n: u32) -> String {
    format!("ADR-{}", 2701010000 + n)
}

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
    changes_requested: bool,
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

    /// A real merge in the bare repository: clone, merge, push back.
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
            ("GET", ["pulls", _, "reviews"]) => {
                let r = if self.changes_requested {
                    json!([{"user": {"login": "rev"}, "state": "REQUEST_CHANGES"}])
                } else {
                    json!([])
                };
                (200, r)
            }
            ("POST", ["pulls", n, "merge"]) => {
                let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
                let n: u64 = n.parse().unwrap_or(0);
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
        changes_requested: false,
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
            .env(TOKEN_ENV, "e2e-token")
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

    /// One pass; its JSON report.
    fn pass(&self) -> Value {
        let (_, out) = self.hexa(&self.work, &["supervise", "run", "--json"]);
        let line = out
            .lines()
            .rev()
            .find(|l| l.starts_with('{'))
            .unwrap_or_else(|| panic!("no JSON report:\n{out}"));
        serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"))
    }

    fn config(&self, supervise: Value) {
        self.project(json!({"supervise": supervise, "gate": {"full": OK}}));
    }

    /// The person commits a whole `.hexa/project.json` to main.
    fn project(&self, project: Value) {
        std::fs::write(
            self.work.join(".hexa/project.json"),
            serde_json::to_string_pretty(&project).unwrap(),
        )
        .unwrap();
        self.commit_main("project settings");
    }

    /// The person commits whatever changed in the work tree to main and pushes it.
    fn commit_main(&self, msg: &str) {
        git(&self.work, &["add", "-A"]);
        git(&self.work, &["commit", "-qm", msg, "--allow-empty"]);
        git(&self.work, &["push", "-q", "origin", "main"]);
    }

    /// A file as it stands on the remote's `branch`, or None.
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
}

fn adr_text(n: u32, status: &str, gate: &str, extra: &str, drivers: bool) -> String {
    let i = id(n);
    let title = format!("{}{}", status[..1].to_uppercase(), &status[1..]);
    let drivers = if drivers {
        format!("**Drivers:** gary, 2026-11-28: \"please build decision {n} now\".\n")
    } else {
        "**Drivers:** none recorded.\n".into()
    };
    format!(
        "---\nid: {i}\nstatus: {status}\ndate: 2026-11-20\n---\n# {i}: Decision {n}\n\n**Status:** {title}\n**Date:** 2026-11-20\n{drivers}{extra}\n## Decision\n\n1. **The thing.** It does the thing.\n\n## Gate\n\n`{gate}`\n"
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

/// What each seeded ADR is, by its number.
struct Seed {
    n: u32,
    status: &'static str,
    gate: String,
    extra: &'static str,
    drivers: bool,
    /// None: no spec. Some(false): drafted. Some(true): accepted and sealed.
    spec: Option<bool>,
    /// A workplan step naming this file.
    edit: Option<&'static str>,
}

fn fixture(seeds: &[Seed], supervise: Value) -> Fx {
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
            adr_text(s.n, s.status, &s.gate, s.extra, s.drivers),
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
        // Every ADR has a workplan: open where a step names a file to edit, done otherwise.
        let wp = match s.edit {
            Some(f) => {
                json!({"id": format!("wp{}", s.n), "adr": i, "status": "active", "steps": [{"id": "s1", "description": "build it", "files": [f], "status": "pending"}]})
            }
            None => {
                json!({"id": format!("wp{}", s.n), "adr": i, "status": "completed", "steps": [{"id": "s1", "description": "build it", "status": "done"}]})
            }
        };
        {
            std::fs::write(
                work.join(format!("docs/workplans/wp{}.json", s.n)),
                wp.to_string(),
            )
            .unwrap();
        }
    }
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
    // The remote is the fake forge's address; git reaches the bare repository behind it.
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

fn base_config() -> Value {
    json!({"do_args": ["--fast", "--model", "stub"], "max_gates_per_wake": 20})
}

fn item<'a>(r: &'a Value, key: &str) -> Option<&'a Value> {
    r["items"].as_array()?.iter().find(|i| i["key"] == key)
}

fn acted<'a>(r: &'a Value, key: &str) -> Option<&'a Value> {
    r["acted"].as_array()?.iter().find(|i| i["key"] == key)
}

fn why(r: &Value, key: &str) -> String {
    item(r, key)
        .map(|i| format!("{} {}", i["class"], i["why"]))
        .unwrap_or_else(|| format!("no item {key} in {}", r["items"]))
}

// ── The happy path: every delegated step happens when its safeguards hold ──

#[test]
fn a_supervisor_drives_each_adr_to_its_end_and_takes_the_delegated_steps() {
    let gate_c = format!("grep -q world notes.txt && {OK}");
    let seeds = [
        // Proposed, no spec, 8 days old (21 is the warning): the person's.
        Seed {
            n: 1,
            status: "proposed",
            gate: OK.into(),
            extra: "",
            drivers: true,
            spec: None,
            edit: None,
        },
        // Proposed, spec drafted and complete, the owner asked: spec accepted, then the ADR.
        Seed {
            n: 2,
            status: "proposed",
            gate: OK.into(),
            extra: "",
            drivers: true,
            spec: Some(false),
            edit: None,
        },
        // Accepted, sealed, gate fails, a workplan names the file: a run on its branch.
        Seed {
            n: 3,
            status: "accepted",
            gate: gate_c.clone(),
            extra: "",
            drivers: true,
            spec: Some(true),
            edit: Some("notes.txt"),
        },
        // Accepted, sealed, gate passes, not marked built: recorded built.
        Seed {
            n: 4,
            status: "accepted",
            gate: OK.into(),
            extra: "",
            drivers: true,
            spec: Some(true),
            edit: None,
        },
        // Accepted, sealed, built, gate passes, landed: marked Completed.
        Seed {
            n: 5,
            status: "accepted",
            gate: OK.into(),
            extra: "**Built:** all on 2026-11-27.\n",
            drivers: true,
            spec: Some(true),
            edit: None,
        },
        // Held by another agent in the task ledger: left alone.
        Seed {
            n: 7,
            status: "accepted",
            gate: "false".into(),
            extra: "",
            drivers: true,
            spec: Some(true),
            edit: Some("held.txt"),
        },
    ];
    let fx = fixture(&seeds, base_config());
    // Another agent holds ADR 7, claimed through the ledger's own verb.
    let task = format!("work on {}", id(7));
    let (ok, out) = fx.hexa(
        &fx.work,
        &["agent", "register", "--task", &task, "--lease", "held.txt", "--owner", "session-9", "--json"],
    );
    assert!(ok, "register another agent's task: {out}");

    let first = fx.pass();
    assert!(
        why(&first, &format!("{}:spec", id(1))).contains("person"),
        "{}",
        why(&first, &format!("{}:spec", id(1)))
    );
    assert!(
        acted(&first, &format!("{}:accept-spec", id(2))).is_some_and(|a| a["ok"] == true),
        "{first}"
    );
    let run = acted(&first, &format!("{}:dispatch", id(3)))
        .unwrap_or_else(|| panic!("no dispatch: {first}"));
    assert_eq!(run["ok"], true, "{run}");
    assert!(
        run["detail"].as_str().unwrap().contains("pull request #"),
        "a pull request is opened: {run}"
    );
    assert!(
        acted(&first, &format!("{}:built", id(4))).is_some_and(|a| a["ok"] == true),
        "{first}"
    );
    assert!(
        acted(&first, &format!("{}:complete", id(5))).is_some_and(|a| a["ok"] == true),
        "{first}"
    );
    assert!(
        why(&first, &format!("{}:held", id(7))).contains("session-9"),
        "{first}"
    );
    assert!(
        acted(&first, &format!("{}:dispatch", id(7))).is_none(),
        "held work is not touched"
    );
    // The run's edit is on the ADR's own branch, not on main.
    let b3 = format!("supervise/{}", id(3));
    assert!(fx.remote_file(&b3, "notes.txt").unwrap().contains("world"));
    assert!(
        !fx.remote_file("main", "notes.txt")
            .unwrap()
            .contains("world"),
        "main is never pushed"
    );

    // Pass on until nothing is left to do: merges land the branches, then close-outs follow.
    let mut all = vec![first];
    for _ in 0..10 {
        let r = fx.pass();
        let busy = r["acted"].as_array().is_some_and(|a| !a.is_empty());
        all.push(r);
        if !busy {
            break;
        }
    }
    let ever = |key: &str| {
        all.iter()
            .any(|r| acted(r, key).is_some_and(|a| a["ok"] == true))
    };
    assert!(
        ever(&format!("{}:accept-adr", id(2))),
        "ADR 2 accepted after its spec"
    );
    assert!(
        ever(&format!("{}:built", id(3))),
        "ADR 3's units recorded built after its gate passed"
    );
    assert!(
        ever(&format!("{}:complete", id(3))),
        "ADR 3 closed once landed"
    );
    assert!(
        ever(&format!("{}:complete", id(4))),
        "ADR 4 closed once landed"
    );
    assert!(
        all.iter()
            .any(|r| r["acted"].as_array().unwrap().iter().any(|a| a["key"]
                .as_str()
                .unwrap()
                .ends_with(":merge")
                && a["ok"] == true)),
        "it merges its own pull requests"
    );

    let main_adr = |n: u32| {
        fx.remote_file("main", &format!("docs/adrs/{}-decision.md", id(n)))
            .unwrap()
    };
    assert!(
        main_adr(2).contains("**Status:** Accepted"),
        "{}",
        main_adr(2)
    );
    let spec2: Value = serde_json::from_str(
        &fx.remote_file("main", &format!("docs/specs/{}.json", id(2)))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(spec2["accepted"]["by"], "hexa-supervisor");
    for n in [3, 4, 5] {
        assert!(
            main_adr(n).contains("Completed"),
            "ADR {n} completed on main:\n{}",
            main_adr(n)
        );
    }
    assert!(main_adr(3).contains("**Built:**"));
    assert!(
        fx.remote_file("main", "notes.txt")
            .unwrap()
            .contains("world"),
        "the run's work landed through its pull request"
    );
    assert!(
        main_adr(1).contains("**Status:** Proposed"),
        "ADR 1 is untouched"
    );
    assert!(
        main_adr(7).contains("**Status:** Accepted") && !main_adr(7).contains("**Built:**"),
        "held ADR 7 untouched"
    );
    let f = fx.forge.lock().unwrap();
    assert!(
        f.prs.values().all(|p| !p.open),
        "every pull request it opened is merged"
    );
    assert!(
        f.prs.values().all(|p| p.head.starts_with("supervise/")),
        "only its own branches"
    );
    drop(f);
    // Nothing reached the person's checkout.
    assert_eq!(
        git(
            &fx.work,
            &["status", "--porcelain", "--", "docs", "notes.txt"]
        ),
        ""
    );

    // Status shows the state; a second process sees the same.
    let (ok, out) = fx.hexa(&fx.work, &["supervise", "status", "--json"]);
    assert!(ok, "{out}");
    let st: Value = serde_json::from_str(out.trim()).unwrap();
    assert!(st["pass"].as_u64().unwrap() >= 3, "{st}");
}

// ── Each delegated step refused when its switch is off ─────────────────────

#[test]
fn every_delegated_step_is_refused_when_its_switch_is_off() {
    let seeds = [
        Seed {
            n: 2,
            status: "proposed",
            gate: OK.into(),
            extra: "",
            drivers: true,
            spec: Some(false),
            edit: None,
        },
        Seed {
            n: 3,
            status: "accepted",
            gate: format!("grep -q world notes.txt && {OK}"),
            extra: "",
            drivers: true,
            spec: Some(true),
            edit: Some("notes.txt"),
        },
        Seed {
            n: 5,
            status: "accepted",
            gate: OK.into(),
            extra: "**Built:** all on 2026-11-27.\n",
            drivers: true,
            spec: Some(true),
            edit: None,
        },
    ];
    let mut cfg = base_config();
    cfg["delegate"] = json!({"merge": false, "complete_adr": false, "accept_adr": false, "accept_spec": false, "amend_sealed_test": false, "delete_own_branch": false});
    let fx = fixture(&seeds, cfg);
    let r = fx.pass();
    assert!(
        why(&r, &format!("{}:accept-spec", id(2))).contains("switched off"),
        "{}",
        why(&r, &format!("{}:accept-spec", id(2)))
    );
    assert!(
        why(&r, &format!("{}:complete", id(5))).contains("switched off"),
        "{}",
        why(&r, &format!("{}:complete", id(5)))
    );
    // A run is not a delegated step: it still happens, and opens a pull request.
    assert!(
        acted(&r, &format!("{}:dispatch", id(3))).is_some_and(|a| a["ok"] == true),
        "{r}"
    );
    let r = fx.pass();
    let pr = fx.forge.lock().unwrap().prs.keys().next().copied().unwrap();
    assert!(
        why(&r, &format!("pr{pr}:merge")).contains("switched off"),
        "{}",
        why(&r, &format!("pr{pr}:merge"))
    );
    assert!(fx.forge.lock().unwrap().merges.is_empty(), "nothing merged");
    assert_eq!(
        fx.remote_file("main", &format!("docs/specs/{}.json", id(2)))
            .map(|t| t.contains("\"accepted\"")),
        Some(false)
    );
}

// ── Each delegated step refused when its safeguard is not met ──────────────

#[test]
fn an_adr_is_completed_only_when_its_workplan_is_complete_and_every_test_passes() {
    let seeds = [Seed {
        n: 5,
        status: "accepted",
        gate: OK.into(),
        extra: "**Built:** all on 2026-11-27.\n",
        drivers: true,
        spec: Some(true),
        edit: None,
    }];
    let fx = fixture(&seeds, base_config());
    let key = format!("{}:complete", id(5));
    let wp = fx.work.join("docs/workplans/wp5.json");
    let done_plan = std::fs::read_to_string(&wp).unwrap();

    // A step left open in its workplan: refused, the step named.
    std::fs::write(
        &wp,
        json!({"id": "wp5", "adr": id(5), "status": "active", "steps": [
            {"id": "s1", "description": "build it", "status": "done"},
            {"id": "s2", "description": "document it", "status": "pending"}]})
        .to_string(),
    )
    .unwrap();
    fx.commit_main("an open step");
    let r = fx.pass();
    assert!(acted(&r, &key).is_none(), "{r}");
    assert!(
        why(&r, &key).contains("workplan is not complete: wp5.json: s2"),
        "{}",
        why(&r, &key)
    );

    // No workplan at all: refused.
    std::fs::remove_file(&wp).unwrap();
    fx.commit_main("no workplan");
    let r = fx.pass();
    assert!(
        why(&r, &key).contains("no workplan references it"),
        "{}",
        why(&r, &key)
    );
    std::fs::write(&wp, &done_plan).unwrap();
    fx.commit_main("workplan done");

    // Any failing test in the full suite: refused, though the ADR's own gate passes.
    fx.project(json!({"supervise": base_config(), "gate": {"full": "echo 'test result: FAILED. 9 passed; 1 failed'; exit 101"}}));
    let r = fx.pass();
    assert!(acted(&r, &key).is_none(), "{r}");
    assert!(why(&r, &key).contains("does not pass"), "{}", why(&r, &key));

    // A suite that runs no tests is not a pass.
    fx.project(json!({"supervise": base_config(), "gate": {"full": "echo 'running 0 tests'"}}));
    let r = fx.pass();
    assert!(why(&r, &key).contains("does not pass"), "{}", why(&r, &key));

    // No full suite declared: refused, and it says what to declare.
    fx.project(json!({"supervise": base_config()}));
    let r = fx.pass();
    assert!(why(&r, &key).contains("gate.full"), "{}", why(&r, &key));
    assert!(
        fx.remote_file("main", &format!("docs/adrs/{}-decision.md", id(5)))
            .unwrap()
            .contains("**Status:** Accepted"),
        "nothing closed it so far"
    );

    // Both hold: closed, through `hexa adr complete` with no override, and merged.
    fx.config(base_config());
    let mut closed = false;
    for _ in 0..4 {
        let r = fx.pass();
        if acted(&r, &key).is_some_and(|a| a["ok"] == true) {
            closed = true;
        }
        if fx
            .remote_file("main", &format!("docs/adrs/{}-decision.md", id(5)))
            .unwrap()
            .contains("Completed")
        {
            break;
        }
    }
    assert!(
        closed,
        "closed once the workplan is done and every test passes"
    );
    assert!(fx
        .remote_file("main", &format!("docs/adrs/{}-decision.md", id(5)))
        .unwrap()
        .contains("Completed"));
}

#[test]
fn a_run_marks_its_workplan_step_done_so_the_adr_can_close() {
    let seeds = [Seed {
        n: 3,
        status: "accepted",
        gate: format!("grep -q world notes.txt && {OK}"),
        extra: "",
        drivers: true,
        spec: Some(true),
        edit: Some("notes.txt"),
    }];
    let fx = fixture(&seeds, base_config());
    let r = fx.pass();
    assert!(
        acted(&r, &format!("{}:dispatch", id(3))).is_some_and(|a| a["ok"] == true),
        "{r}"
    );
    let plan: Value = serde_json::from_str(
        &fx.remote_file(&format!("supervise/{}", id(3)), "docs/workplans/wp3.json")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(plan["steps"][0]["status"], "done", "{plan}");
    assert_eq!(plan["status"], "completed", "{plan}");
}

#[test]
fn a_merge_waits_for_reported_green_checks_and_no_change_request() {
    let seeds = [Seed {
        n: 3,
        status: "accepted",
        gate: format!("grep -q world notes.txt && {OK}"),
        extra: "",
        drivers: true,
        spec: Some(true),
        edit: Some("notes.txt"),
    }];
    let fx = fixture(&seeds, base_config());
    fx.forge.lock().unwrap().ci = String::new();
    fx.pass();
    let pr = fx.forge.lock().unwrap().prs.keys().next().copied().unwrap();
    let key = format!("pr{pr}:merge");
    let r = fx.pass();
    assert!(
        why(&r, &key).contains("no CI check"),
        "no check reported is not green: {}",
        why(&r, &key)
    );
    fx.forge.lock().unwrap().ci = "failure".into();
    let r = fx.pass();
    assert!(acted(&r, &key).is_none(), "red CI is never merged: {r}");
    fx.forge.lock().unwrap().ci = "pending".into();
    let r = fx.pass();
    assert!(
        why(&r, &key).contains("Waiting") || why(&r, &key).contains("waiting"),
        "{}",
        why(&r, &key)
    );
    fx.forge.lock().unwrap().ci = "success".into();
    fx.forge.lock().unwrap().changes_requested = true;
    let r = fx.pass();
    assert!(
        why(&r, &key).contains("asked for changes"),
        "{}",
        why(&r, &key)
    );
    assert!(fx.forge.lock().unwrap().merges.is_empty());
    fx.forge.lock().unwrap().changes_requested = false;
    let mut merged = false;
    for _ in 0..3 {
        let r = fx.pass();
        merged |= acted(&r, &key).is_some_and(|a| a["ok"] == true);
    }
    assert!(merged, "once green with nothing asked, it merges");
}

#[test]
fn an_adr_is_not_accepted_without_the_owners_quote_or_when_the_supervisor_wrote_it() {
    let seeds = [
        Seed {
            n: 2,
            status: "proposed",
            gate: OK.into(),
            extra: "",
            drivers: false,
            spec: Some(true),
            edit: None,
        },
        Seed {
            n: 6,
            status: "proposed",
            gate: OK.into(),
            extra: "",
            drivers: true,
            spec: Some(true),
            edit: None,
        },
    ];
    let fx = fixture(&seeds, base_config());
    // ADR 6 is rewritten as if the supervisor had first committed it.
    let p = format!("docs/adrs/{}-decision.md", id(6));
    let text = std::fs::read_to_string(fx.work.join(&p)).unwrap();
    git(&fx.work, &["rm", "-q", &p]);
    git(&fx.work, &["commit", "-qm", "drop"]);
    std::fs::write(fx.work.join(&p), text).unwrap();
    git(&fx.work, &["add", &p]);
    git(
        &fx.work,
        &[
            "-c",
            "user.name=hexa-supervisor",
            "-c",
            "user.email=supervisor@hexa.local",
            "commit",
            "-qm",
            "supervisor wrote it",
        ],
    );
    git(&fx.work, &["push", "-q", "origin", "main"]);
    let r = fx.pass();
    assert!(
        why(&r, &format!("{}:accept-adr", id(2))).contains("quotes no request"),
        "{}",
        why(&r, &format!("{}:accept-adr", id(2)))
    );
    assert!(
        why(&r, &format!("{}:accept-adr", id(6))).contains("supervisor wrote it"),
        "{}",
        why(&r, &format!("{}:accept-adr", id(6)))
    );
    assert!(r["acted"].as_array().unwrap().is_empty(), "{r}");
}

#[test]
fn a_spec_is_not_accepted_when_incomplete_or_uncommitted() {
    let seeds = [Seed {
        n: 2,
        status: "proposed",
        gate: OK.into(),
        extra: "",
        drivers: true,
        spec: Some(false),
        edit: None,
    }];
    let fx = fixture(&seeds, base_config());
    // Drop the negative scenario: no longer complete.
    let p = fx.work.join(format!("docs/specs/{}.json", id(2)));
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    v["specs"].as_array_mut().unwrap().pop();
    std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    git(&fx.work, &["commit", "-qam", "incomplete"]);
    git(&fx.work, &["push", "-q", "origin", "main"]);
    let r = fx.pass();
    assert!(
        why(&r, &format!("{}:accept-spec", id(2))).contains("does not cover"),
        "{}",
        why(&r, &format!("{}:accept-spec", id(2)))
    );
}

#[test]
fn a_sealed_test_is_amended_only_for_an_edit_on_its_own_branch() {
    let seeds = [
        Seed {
            n: 3,
            status: "accepted",
            gate: OK.into(),
            extra: "",
            drivers: true,
            spec: Some(true),
            edit: None,
        },
        Seed {
            n: 8,
            status: "accepted",
            gate: OK.into(),
            extra: "",
            drivers: true,
            spec: Some(true),
            edit: None,
        },
    ];
    let fx = fixture(&seeds, base_config());
    // ADR 8's sealed test edited on main by someone: refused.
    std::fs::write(
        fx.work.join("tests/t8.rs"),
        "#[test]\nfn s01_works() { assert!(true) }\n#[test]\nfn s02_refuses() {}\n",
    )
    .unwrap();
    git(&fx.work, &["commit", "-qam", "edit a sealed test on main"]);
    git(&fx.work, &["push", "-q", "origin", "main"]);
    // ADR 3's sealed test edited and committed on the supervisor's own branch: amended.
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
    let r = fx.pass();
    let k8 = format!("{}:amend:tests/t8.rs", id(8));
    assert!(why(&r, &k8).contains("did not create"), "{}", why(&r, &k8));
    let k3 = format!("{}:amend:tests/t3.rs", id(3));
    assert!(acted(&r, &k3).is_some_and(|a| a["ok"] == true), "{r}");
    let spec: Value = serde_json::from_str(
        &fx.remote_file(&b, &format!("docs/specs/{}.json", id(3)))
            .unwrap(),
    )
    .unwrap();
    assert!(
        spec.to_string().contains("hexa-supervisor"),
        "the amendment is recorded through hexa spec amend: {spec}"
    );
}

#[test]
fn its_own_branch_is_deleted_after_a_closed_pull_request_s_grace_and_can_be_restored() {
    let seeds = [Seed {
        n: 3,
        status: "accepted",
        gate: format!("grep -q world notes.txt && {OK}"),
        extra: "",
        drivers: true,
        spec: Some(true),
        edit: Some("notes.txt"),
    }];
    let mut cfg = base_config();
    cfg["delegate"] = json!({"merge": false});
    let fx = fixture(&seeds, cfg);
    fx.pass();
    let b = format!("supervise/{}", id(3));
    assert!(fx.remote_has(&b));
    let pr = fx.forge.lock().unwrap().prs.keys().next().copied().unwrap();
    // Closed unmerged today: inside the grace period.
    {
        let mut f = fx.forge.lock().unwrap();
        let p = f.prs.get_mut(&pr).unwrap();
        p.open = false;
        p.closed_at = Some(chrono::Utc::now().to_rfc3339());
    }
    let r = fx.pass();
    let key = format!("pr{pr}:delete");
    assert!(why(&r, &key).contains("grace"), "{}", why(&r, &key));
    assert!(fx.remote_has(&b));
    // A closed pull request is the person's no: nothing more is pushed for that ADR.
    let declined = format!("{}:declined", id(3));
    assert!(
        why(&r, &declined).contains("closed unmerged"),
        "{}",
        why(&r, &declined)
    );
    assert_eq!(
        fx.forge.lock().unwrap().prs.len(),
        1,
        "no second pull request"
    );
    // Closed ten days ago: deleted, its head recorded first.
    fx.forge.lock().unwrap().prs.get_mut(&pr).unwrap().closed_at =
        Some((chrono::Utc::now() - chrono::Duration::days(10)).to_rfc3339());
    let head = git(&fx.bare, &["rev-parse", &format!("refs/heads/{b}")]);
    let r = fx.pass();
    assert!(acted(&r, &key).is_some_and(|a| a["ok"] == true), "{r}");
    assert!(!fx.remote_has(&b), "deleted");
    let wakes = std::fs::read_to_string(fx.root.join("state/wakes.jsonl")).unwrap();
    assert!(
        wakes.contains(&format!("git push origin {head}:refs/heads/{b}")),
        "the restore command is recorded: {wakes}"
    );
    let r = fx.pass();
    assert!(
        why(&r, &declined).contains("closed unmerged"),
        "still declined after the branch is gone: {r}"
    );
    let (ok, out) = fx.hexa(&fx.work, &["supervise", "status", "--unpark", &declined]);
    assert!(ok, "{out}");
    let r = fx.pass();
    assert!(
        acted(&r, &format!("{}:dispatch", id(3))).is_some(),
        "the person's unpark lets it try again: {r}"
    );
}

// ── What stays with the person, whatever the config ────────────────────────

#[test]
fn it_never_writes_its_own_config_or_the_founding_goals_or_pushes_main() {
    let seeds = [
        Seed {
            n: 3,
            status: "accepted",
            gate: format!("grep -q world .hexa/project.json && {OK}"),
            extra: "",
            drivers: true,
            spec: Some(true),
            edit: Some(".hexa/project.json"),
        },
        Seed {
            n: 4,
            status: "accepted",
            gate: format!("grep -q world founding-goals.md && {OK}"),
            extra: "",
            drivers: true,
            spec: Some(true),
            edit: Some("founding-goals.md"),
        },
    ];
    let mut cfg = base_config();
    cfg["max_dispatch_per_wake"] = json!(5);
    let fx = fixture(&seeds, cfg);
    let main_before = git(&fx.bare, &["rev-parse", "refs/heads/main"]);
    let r = fx.pass();
    let a3 = acted(&r, &format!("{}:dispatch", id(3))).unwrap_or_else(|| panic!("{r}"));
    assert_eq!(a3["ok"], false);
    assert!(
        a3["detail"].as_str().unwrap().contains("own settings"),
        "{a3}"
    );
    let a4 = acted(&r, &format!("{}:dispatch", id(4))).unwrap_or_else(|| panic!("{r}"));
    assert_eq!(a4["ok"], false);
    assert!(
        a4["detail"].as_str().unwrap().contains("founding-goals.md"),
        "{a4}"
    );
    assert!(
        !fx.remote_has(&format!("supervise/{}", id(3)))
            && !fx.remote_has(&format!("supervise/{}", id(4))),
        "nothing was pushed"
    );
    assert_eq!(
        git(&fx.bare, &["rev-parse", "refs/heads/main"]),
        main_before,
        "main is never pushed"
    );
}

#[test]
fn no_budget_left_means_no_run_and_report_mode_writes_nothing() {
    let seeds = [Seed {
        n: 3,
        status: "accepted",
        gate: format!("grep -q world notes.txt && {OK}"),
        extra: "",
        drivers: true,
        spec: Some(true),
        edit: Some("notes.txt"),
    }];
    let mut cfg = base_config();
    cfg["budget_usd_per_day"] = json!(0.0);
    let fx = fixture(&seeds, cfg);
    let r = fx.pass();
    assert!(
        why(&r, &format!("{}:dispatch", id(3))).contains("budget is spent"),
        "{}",
        why(&r, &format!("{}:dispatch", id(3)))
    );
    let mut cfg = base_config();
    cfg["mode"] = json!("report");
    fx.config(cfg);
    let r = fx.pass();
    assert!(r["acted"].as_array().unwrap().is_empty(), "{r}");
    assert!(!fx.remote_has(&format!("supervise/{}", id(3))));
}

#[test]
fn a_failing_run_backs_off_then_parks_and_unpark_clears_it() {
    // A gate the stub's edit cannot pass.
    let seeds = [Seed {
        n: 3,
        status: "accepted",
        gate: format!("grep -q never notes.txt && {OK}"),
        extra: "",
        drivers: true,
        spec: Some(true),
        edit: Some("notes.txt"),
    }];
    let mut cfg = base_config();
    cfg["max_attempts"] = json!(2);
    let fx = fixture(&seeds, cfg);
    let key = format!("{}:dispatch", id(3));
    let r1 = fx.pass();
    assert_eq!(acted(&r1, &key).unwrap()["ok"], false);
    let r2 = fx.pass();
    assert_eq!(
        acted(&r2, &key).map(|a| a["ok"].clone()),
        Some(json!(false)),
        "one failure waits one pass: {r2}"
    );
    let r3 = fx.pass();
    assert!(why(&r3, &key).contains("parked"), "{}", why(&r3, &key));
    let (ok, out) = fx.hexa(&fx.work, &["supervise", "status", "--unpark", &key]);
    assert!(ok, "{out}");
    let r4 = fx.pass();
    assert!(acted(&r4, &key).is_some(), "tried again after unpark: {r4}");
}

/// The supervisor reads main where main is tracked. A checkout whose main
/// tracks a remote other than `origin`, with an old `origin` still configured,
/// had the supervisor judge every ADR against that old remote's main: it wrote
/// a second `**Built:**` line into an ADR whose main already held one.
#[test]
fn the_supervisor_reads_the_remote_main_tracks_not_a_stale_origin() {
    let seeds = [Seed {
        n: 9,
        status: "accepted",
        gate: OK.into(),
        extra: "",
        drivers: true,
        spec: Some(true),
        edit: None,
    }];
    let fx = fixture(&seeds, base_config());
    let w = &fx.work;
    // main now tracks `github`; `origin` is an old mirror, frozen before the Built line.
    git(w, &["remote", "rename", "origin", "github"]);
    git(w, &["branch", "-u", "github/main", "main"]);
    let stale = fx.root.join("stale.git");
    git(&fx.root, &["clone", "-q", "--bare", &fx.bare.to_string_lossy(), &stale.to_string_lossy()]);
    git(w, &["remote", "add", "origin", &stale.to_string_lossy()]);
    git(w, &["fetch", "-q", "origin"]);
    git(w, &["remote", "set-head", "origin", "main"]);
    // The person records the ADR built on main, and pushes main where it is tracked.
    let f = w.join(format!("docs/adrs/{}-decision.md", id(9)));
    let text = std::fs::read_to_string(&f).unwrap();
    std::fs::write(&f, text.replace("**Drivers:**", "**Built:** all on 2026-11-30: its gate passes on main.\n**Drivers:**")).unwrap();
    git(w, &["commit", "-qam", "record it built"]);
    git(w, &["push", "-q", "github", "main"]);
    let r = fx.pass();
    let key = format!("{}:built", id(9));
    assert!(
        item(&r, &key).is_none() && acted(&r, &key).is_none(),
        "main already says built; the supervisor read the stale origin: {r}"
    );
}
