//! ADR-2611290029, the sealed scenarios on passes, wakes, the pass lock, the
//! absence of a cache, reading the sources, `wakes.jsonl` and `notify`:
//! S01–S12 and S44–S47 of `docs/specs/ADR-2611290029.json`.
//!
//! Rule-level scenarios go through the port (`hexa_core::ports::supervisor`);
//! the rest run the `hexa` binary in a throwaway project: a bare repository as
//! the remote, a stub in place of the model, a fake Forgejo in front of the
//! bare repository, and a notify socket for `serve`. Nothing here reaches a
//! network, a real forge or a real model.
//!
//! Fixture ids are assembled at run time: the citation checker scans source,
//! and a literal id here would claim a decision exists.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hexa_core::ports::supervisor::{
    classify, news, Action, AdrReading, Class, Config, History, Item, Readings, SpecState, Workplan,
};
use serde_json::{json, Value};

const TOKEN_ENV: &str = "ADR_PASS_REPORT_TOKEN";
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

fn wait_for(secs: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    f()
}

fn write_exe(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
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
    forge: Arc<Mutex<Forge>>,
}

/// A hexa invocation's outcome: its exit status, stdout and stderr.
struct Out {
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

impl Out {
    fn all(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }

    /// The last JSON object printed on stdout, else on stderr.
    fn json(&self) -> Option<Value> {
        let last = |s: &str| {
            s.lines()
                .rev()
                .filter(|l| l.trim_start().starts_with('{'))
                .find_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        };
        let whole = |s: &str| serde_json::from_str::<Value>(s.trim()).ok();
        last(&self.stdout)
            .or_else(|| whole(&self.stdout))
            .or_else(|| last(&self.stderr))
            .or_else(|| whole(&self.stderr))
    }
}

static SOCKETS: AtomicUsize = AtomicUsize::new(0);

impl Fx {
    fn state(&self) -> PathBuf {
        self.root.join("state")
    }

    fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }

    fn cmd(&self, dir: &Path, args: &[&str]) -> Command {
        let path = format!(
            "{}:{}",
            self.bin().display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
        c.args(args)
            .current_dir(dir)
            .env("PATH", path)
            .env("HOME", self.root.join("home"))
            .env("HEXA_HOME", self.root.join("home/.hexa"))
            .env("HEXA_SUPERVISE_STATE", self.state())
            .env("HEXA_COMPLETION_COMMAND", self.root.join("stub.sh"))
            .env("CARGO_TARGET_DIR", self.root.join("target"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env(TOKEN_ENV, "e2e-token")
            .env("NO_COLOR", "1")
            .env("GIT_AUTHOR_NAME", "person")
            .env("GIT_AUTHOR_EMAIL", "person@example.com")
            .env("GIT_COMMITTER_NAME", "person")
            .env("GIT_COMMITTER_EMAIL", "person@example.com")
            .env_remove("NOTIFY_SOCKET");
        c
    }

    fn hexa(&self, dir: &Path, args: &[&str]) -> Out {
        let o = self
            .cmd(dir, args)
            .stdin(Stdio::null())
            .output()
            .expect("hexa runs");
        Out {
            status: o.status,
            stdout: String::from_utf8_lossy(&o.stdout).to_string(),
            stderr: String::from_utf8_lossy(&o.stderr).to_string(),
        }
    }

    /// One `hexa supervise run --json` pass: whether it exited 0, and its JSON report.
    fn run_pass(&self) -> (bool, Value) {
        let o = self.hexa(&self.work, &["supervise", "run", "--json"]);
        let v = o
            .json()
            .unwrap_or_else(|| panic!("`hexa supervise run --json` printed no JSON:\n{}", o.all()));
        (o.status.success(), v)
    }

    /// `hexa supervise status --json`, which must exit 0 and print JSON.
    fn status_json(&self) -> Value {
        let o = self.hexa(&self.work, &["supervise", "status", "--json"]);
        assert!(
            o.status.success(),
            "`hexa supervise status --json` exits 0:\n{}",
            o.all()
        );
        o.json()
            .unwrap_or_else(|| panic!("status printed no JSON:\n{}", o.all()))
    }

    /// Start `hexa supervise serve` against a notify socket and wait for READY=1.
    fn serve(&self) -> Serving {
        let n = SOCKETS.fetch_add(1, Ordering::SeqCst);
        let path = self.root.join(format!("n{n}.sock"));
        let _ = std::fs::remove_file(&path);
        let sock = UnixDatagram::bind(&path).unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        let child = self
            .cmd(&self.work, &["supervise", "serve"])
            .env("NOTIFY_SOCKET", &path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("hexa supervise serve starts");
        // systemd always reads its notify socket; so does this test, from a
        // thread, or a full socket would stall the process's notifications.
        let msgs = Arc::new(Mutex::new(Vec::<String>::new()));
        let done = Arc::new(AtomicBool::new(false));
        {
            let (msgs, done) = (Arc::clone(&msgs), Arc::clone(&done));
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while !done.load(Ordering::SeqCst) {
                    if let Ok(n) = sock.recv(&mut buf) {
                        let m = String::from_utf8_lossy(&buf[..n]).to_string();
                        msgs.lock().unwrap().push(m);
                    }
                }
            });
        }
        let mut s = Serving { child, msgs, done };
        s.until("READY=1", 120);
        s
    }

    /// Every pass line of `wakes.jsonl`, in order.
    fn passes(&self) -> Vec<Value> {
        std::fs::read_to_string(self.state().join("wakes.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| v.get("pass").is_some())
            .collect()
    }

    /// The person commits whatever changed in the work tree to main and pushes it.
    fn commit_main(&self, msg: &str) {
        git(&self.work, &["add", "-A"]);
        git(&self.work, &["commit", "-qm", msg, "--allow-empty"]);
        git(&self.work, &["push", "-q", "origin", "main"]);
    }
}

/// A running `serve`; killed if a test ends without stopping it.
struct Serving {
    child: Child,
    /// Every notification the process sent, in order.
    msgs: Arc<Mutex<Vec<String>>>,
    done: Arc<AtomicBool>,
}

impl Serving {
    /// Wait until a notification line starts with `want`; panics after `secs`.
    fn until(&mut self, want: &str, secs: u64) {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if self
                .msgs
                .lock()
                .unwrap()
                .iter()
                .any(|m| m.lines().any(|l| l.starts_with(want)))
            {
                return;
            }
            if let Ok(Some(st)) = self.child.try_wait() {
                panic!(
                    "serve exited ({st:?}) before {want}; got {:?}",
                    self.msgs.lock().unwrap()
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!(
            "no {want} within {secs}s; got {:?}",
            self.msgs.lock().unwrap()
        );
    }

    fn signal(&self, sig: i32) {
        // SAFETY: kill(2) on a child this test spawned.
        unsafe { libc::kill(self.child.id() as i32, sig) };
    }

    /// SIGTERM, then wait for the exit.
    fn stop(&mut self) -> ExitStatus {
        self.signal(libc::SIGTERM);
        let end = Instant::now() + Duration::from_secs(120);
        while Instant::now() < end {
            if let Ok(Some(st)) = self.child.try_wait() {
                return st;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("serve did not stop within 120s of SIGTERM");
    }

    /// End a serve whose stopping is not what the test is about.
    fn halt(mut self) {
        self.kill9();
    }

    /// What systemd's watchdog, or a crash, does: SIGKILL.
    fn kill9(&mut self) {
        self.signal(libc::SIGKILL);
        let _ = self.child.wait();
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        self.done.store(true, Ordering::SeqCst);
    }
}

fn today() -> String {
    chrono::Utc::now().format("%Y-%m-%d").to_string()
}

fn adr_text(n: u32, status: &str, gate: &str, extra: &str, drivers: bool) -> String {
    let i = id(n);
    let date = today();
    let title = format!("{}{}", status[..1].to_uppercase(), &status[1..]);
    let drivers = if drivers {
        format!("**Drivers:** gary, {date}: \"please build decision {n} now\".\n")
    } else {
        "**Drivers:** none recorded.\n".into()
    };
    format!(
        "---\nid: {i}\nstatus: {status}\ndate: {date}\n---\n# {i}: Decision {n}\n\n**Status:** {title}\n**Date:** {date}\n{drivers}{extra}\n## Decision\n\n1. **The thing.** It does the thing.\n\n## Gate\n\n`{gate}`\n"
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
#[derive(Clone)]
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

fn seed(n: u32, status: &'static str, gate: &str, spec: Option<bool>) -> Seed {
    Seed {
        n,
        status,
        gate: gate.into(),
        extra: "",
        drivers: true,
        spec,
        edit: None,
    }
}

fn fixture(seeds: &[Seed], supervise: Value) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join("home/.hexa")).unwrap();
    std::fs::create_dir_all(root.join("bin")).unwrap();
    write_exe(
        &root.join("stub.sh"),
        "#!/bin/sh\ncat >/dev/null\nprintf 'MODE: append\\n```\\nworld\\n```\\n'\n",
    );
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
        forge,
    };
    for s in seeds.iter().filter(|s| s.spec == Some(true)) {
        let i = id(s.n);
        let o = fx.hexa(&work, &["spec", "accept", &i, "--by", "person"]);
        assert!(o.status.success(), "spec accept {i}: {}", o.all());
        let o = fx.hexa(&work, &["spec", "seal", &i]);
        assert!(o.status.success(), "spec seal {i}: {}", o.all());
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
    let o = fx.hexa(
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
    assert!(o.status.success(), "forge add: {}", o.all());
    fx
}

fn base_config() -> Value {
    json!({"do_args": ["--fast", "--model", "stub"], "max_gates_per_wake": 20})
}

/// A config whose schedule and fetch never fire during a test.
fn quiet_config(mode: &str) -> Value {
    let mut c = base_config();
    c["mode"] = json!(mode);
    c["interval_secs"] = json!(3600);
    c["fetch_interval_secs"] = json!(3600);
    c
}

fn items(r: &Value) -> Vec<Value> {
    r["items"].as_array().cloned().unwrap_or_default()
}

fn item<'a>(r: &'a Value, key: &str) -> Option<&'a Value> {
    r["items"].as_array()?.iter().find(|i| i["key"] == key)
}

fn acted<'a>(r: &'a Value, key: &str) -> Option<&'a Value> {
    r["acted"].as_array()?.iter().find(|i| i["key"] == key)
}

/// The classified items of a report: key, class and kind of action.
fn item_set(r: &Value) -> BTreeSet<(String, String, String)> {
    items(r)
        .iter()
        .map(|i| {
            (
                i["key"].as_str().unwrap_or("").to_string(),
                i["class"].to_string(),
                i["action"]["kind"].to_string(),
            )
        })
        .collect()
}

/// The actions of a report: key and whether it succeeded.
fn acted_set(r: &Value) -> BTreeSet<(String, String)> {
    r["acted"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|a| {
            (
                a["key"].as_str().unwrap_or("").to_string(),
                a["ok"].to_string(),
            )
        })
        .collect()
}

/// A gate that logs when it starts and ends, and takes `secs` seconds.
fn logging_gate(log: &Path, secs: u32) -> String {
    let l = log.display();
    format!("echo start >> {l}; sleep {secs}; echo end >> {l}; {OK}")
}

/// The lines of a gate log, and whether two runs ever overlapped in it.
fn gate_log(log: &Path) -> (Vec<String>, bool) {
    let lines: Vec<String> = std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    let mut open = 0i32;
    let mut overlapped = false;
    for l in &lines {
        match l.as_str() {
            "start" => {
                open += 1;
                overlapped |= open > 1;
            }
            "end" => open -= 1,
            _ => {}
        }
    }
    (lines, overlapped)
}

/// A gate run has started and not yet ended.
fn gate_running(log: &Path) -> bool {
    let (lines, _) = gate_log(log);
    let starts = lines.iter().filter(|l| *l == "start").count();
    let ends = lines.iter().filter(|l| *l == "end").count();
    starts > ends
}

fn is_rfc3339(s: &str) -> bool {
    chrono::DateTime::parse_from_rfc3339(s).is_ok()
}

/// Every value in a JSON tree, with the key it sits under.
fn walk<'a>(v: &'a Value, key: &str, out: &mut Vec<(String, &'a Value)>) {
    out.push((key.to_string(), v));
    match v {
        Value::Object(m) => m.iter().for_each(|(k, x)| walk(x, k, out)),
        Value::Array(a) => a.iter().for_each(|x| walk(x, key, out)),
        _ => {}
    }
}

fn all_values(v: &Value) -> Vec<(String, &Value)> {
    let mut out = Vec::new();
    walk(v, "", &mut out);
    out
}

// ── S01–S04: the verb ───────────────────────────────────────────────────────

/// Whether a status report says the service runs: a top-level field about the
/// service (running, serving, service, alive, pid) read as yes or no.
fn says_serving(st: &Value) -> Option<bool> {
    fn truth(v: &Value) -> Option<bool> {
        match v {
            Value::Bool(b) => Some(*b),
            Value::Null => Some(false),
            Value::Number(_) => Some(true),
            Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
                Some(true)
            }
            Value::String(s) => {
                let s = s.to_ascii_lowercase();
                if [
                    "not running",
                    "stopped",
                    "inactive",
                    "down",
                    "dead",
                    "failed",
                ]
                .iter()
                .any(|w| s.contains(w))
                {
                    Some(false)
                } else if ["running", "active", "up", "serving"]
                    .iter()
                    .any(|w| s.contains(w))
                {
                    Some(true)
                } else {
                    None
                }
            }
            Value::Object(m) => m.values().find_map(truth),
            Value::Array(_) => None,
        }
    }
    let m = st.as_object()?;
    m.iter()
        .filter(|(k, _)| {
            let k = k.to_ascii_lowercase();
            ["running", "serving", "service", "alive", "pid"]
                .iter()
                .any(|w| k.contains(w))
        })
        .find_map(|(_, v)| truth(v))
}

/// The objects of a status report that stand for one ADR: those holding its id
/// as a value, or sitting under its id as a key. The report's root is not one.
fn per_adr<'a>(st: &'a Value, adr: &str) -> Vec<&'a Value> {
    fn go<'a>(v: &'a Value, key: &str, adr: &str, root: bool, out: &mut Vec<&'a Value>) {
        match v {
            Value::Object(m) => {
                let names = m.values().any(|x| x.as_str() == Some(adr));
                if !root && (names || key == adr) {
                    out.push(v);
                }
                m.iter().for_each(|(k, x)| go(x, k, adr, false, out));
            }
            Value::Array(a) => a.iter().for_each(|x| go(x, key, adr, false, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    go(st, "", adr, true, &mut out);
    out
}

fn mentions_pr(o: &Value, n: u64) -> bool {
    all_values(o).iter().any(|(k, v)| match v {
        Value::Number(x) => {
            let k = k.to_ascii_lowercase();
            x.as_u64() == Some(n) && (k.contains("pr") || k.contains("pull"))
        }
        Value::String(s) => {
            s.contains(&format!("#{n}"))
                || s.contains(&format!("/pulls/{n}"))
                || s.contains(&format!("/pull/{n}"))
        }
        _ => false,
    })
}

/// When the supervisor last touched it: a timestamp, or a field named for it
/// (last, touched, when, time) with a value.
fn has_time(o: &Value) -> bool {
    all_values(o).iter().any(|(k, v)| {
        let k = k.to_ascii_lowercase();
        v.as_str().is_some_and(is_rfc3339)
            || (["last", "touch", "when", "time"]
                .iter()
                .any(|w| k.contains(w))
                && (v.is_number() || v.as_str().is_some_and(|s| !s.is_empty())))
    })
}

fn names_who_it_waits_on(o: &Value) -> bool {
    const WHO: [&str; 7] = [
        "person",
        "agent",
        "supervisor",
        "record",
        "held",
        "parked",
        "waiting",
    ];
    all_values(o).iter().any(|(k, v)| {
        (k.to_ascii_lowercase().contains("wait") && !v.is_null())
            || v.as_str()
                .is_some_and(|s| WHO.contains(&s.to_ascii_lowercase().as_str()))
    })
}

fn names_what_is_left(o: &Value, adr: &str) -> bool {
    all_values(o).iter().any(|(_, v)| {
        v.as_str()
            .is_some_and(|s| !s.trim().is_empty() && s != adr && s.split_whitespace().count() > 1)
    })
}

#[test]
fn s01_status_reads_the_state_files_whether_or_not_the_service_runs() {
    let seeds = [
        // Proposed, no spec: waits on the person.
        seed(1, "proposed", OK, None),
        // Accepted and sealed, gate fails, a workplan names the file: a run and a pull request.
        Seed {
            edit: Some("notes.txt"),
            ..seed(
                3,
                "accepted",
                &format!("grep -q world notes.txt && {OK}"),
                Some(true),
            )
        },
    ];
    let mut cfg = quiet_config("dispatch");
    cfg["delegate"] = json!({"merge": false});
    let fx = fixture(&seeds, cfg);

    let (ok, first) = fx.run_pass();
    assert!(ok, "a pass completes: {first}");
    let run = acted(&first, &format!("{}:dispatch", id(3)))
        .unwrap_or_else(|| panic!("the accepted ADR is worked: {first}"));
    assert_eq!(run["ok"], true, "{run}");
    let pr = *fx
        .forge
        .lock()
        .unwrap()
        .prs
        .keys()
        .next()
        .expect("the run opened a pull request");

    // The service runs: status reads the same files and says it runs.
    let mut s = fx.serve();
    assert!(
        wait_for(120, || fx.passes().len() >= 2),
        "serve's first pass is recorded: {:?}",
        fx.passes()
    );
    let up = fx.status_json();
    assert_eq!(
        says_serving(&up),
        Some(true),
        "status says the service is running: {up}"
    );

    // The service is stopped: status still reads the state files, and says so.
    let st = s.stop();
    assert!(st.success(), "a clean stop: {st:?}");
    assert!(
        fx.state().join("wakes.jsonl").exists(),
        "the passes wrote wakes.jsonl"
    );
    let down = fx.status_json();
    assert_eq!(
        says_serving(&down),
        Some(false),
        "status says the service is not running: {down}"
    );
    for (adr, pr) in [(id(1), None), (id(3), Some(pr))] {
        let objs = per_adr(&down, &adr);
        assert!(!objs.is_empty(), "status has an entry for {adr}: {down}");
        let full = objs.iter().any(|o| {
            names_what_is_left(o, &adr)
                && names_who_it_waits_on(o)
                && has_time(o)
                && pr.is_none_or(|n| mentions_pr(o, n))
        });
        assert!(
            full,
            "status says, for {adr}, what is left, who it waits on, {} and when the supervisor last touched it: {objs:?}",
            if pr.is_some() { "its pull request" } else { "(no pull request)" }
        );
    }
}

#[test]
fn s02_run_and_serve_share_one_pass() {
    let seeds = [
        seed(1, "proposed", OK, None),
        seed(2, "proposed", OK, Some(false)),
        seed(4, "accepted", OK, Some(true)),
    ];
    let cfg = quiet_config("dispatch");
    let a = fixture(&seeds, cfg.clone());
    let b = fixture(&seeds, cfg);

    let (ok, by_run) = a.run_pass();
    assert!(ok, "run's pass completes: {by_run}");
    assert!(
        !item_set(&by_run).is_empty() && !acted_set(&by_run).is_empty(),
        "the pass classifies items and acts: {by_run}"
    );

    let s = b.serve();
    assert!(
        wait_for(120, || !b.passes().is_empty()),
        "serve performs a pass"
    );
    s.halt();
    let by_serve = b.passes()[0].clone();

    assert_eq!(
        item_set(&by_run),
        item_set(&by_serve),
        "the same classified items:\nrun:   {by_run}\nserve: {by_serve}"
    );
    assert_eq!(
        acted_set(&by_run),
        acted_set(&by_serve),
        "the same actions:\nrun:   {by_run}\nserve: {by_serve}"
    );
}

/// A verb's output with every timestamp in it replaced, so two runs a second
/// apart compare equal when nothing else differs.
fn scrub_times(s: &str) -> String {
    let b = s.as_bytes();
    let digits =
        |i: usize, n: usize| i + n <= b.len() && b[i..i + n].iter().all(u8::is_ascii_digit);
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        let stamp = digits(i, 4)
            && b.get(i + 4) == Some(&b'-')
            && digits(i + 5, 2)
            && b.get(i + 7) == Some(&b'-')
            && digits(i + 8, 2)
            && matches!(b.get(i + 10), Some(b'T') | Some(b' '))
            && digits(i + 11, 2)
            && b.get(i + 13) == Some(&b':')
            && digits(i + 14, 2);
        if !stamp {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        }
        let mut j = i + 16;
        while j < b.len() && (b[j].is_ascii_digit() || b":.+-Z".contains(&b[j])) {
            j += 1;
        }
        out.push_str("<time>");
        i = j;
    }
    out
}

fn copy_tree(from: &Path, to: &Path) {
    let o = Command::new("cp")
        .args(["-a", &from.to_string_lossy(), &to.to_string_lossy()])
        .output()
        .unwrap();
    assert!(o.status.success(), "cp -a {}", from.display());
}

#[test]
fn s03_no_other_verb_depends_on_the_supervisor() {
    let seeds = [
        seed(1, "proposed", OK, None),
        seed(4, "accepted", OK, Some(true)),
    ];
    let fx = fixture(&seeds, quiet_config("report"));
    let verbs: [&[&str]; 4] = [
        &["adr", "board", "--json"],
        &["finish", "--json"],
        &["loop", "resume"],
        &["spec", "check"],
    ];
    let run_all = || -> Vec<(Option<i32>, String)> {
        verbs
            .iter()
            .map(|v| {
                let o = fx.hexa(&fx.work, v);
                (o.status.code(), scrub_times(&o.stdout))
            })
            .collect()
    };

    // Never installed, never run: each verb runs, and nothing reaches for a supervisor.
    assert!(!fx.state().exists());
    let fresh = run_all();
    let board: Value = serde_json::from_str(fresh[0].1.trim())
        .unwrap_or_else(|e| panic!("adr board --json prints JSON ({e}): {}", fresh[0].1));
    assert!(board.to_string().contains(&id(4)), "the board ran: {board}");
    assert!(
        !fx.state().exists(),
        "no verb reached for the supervisor's state"
    );

    // The supervisor runs once, so its files exist; then every case reads the same files.
    let o = fx.hexa(&fx.work, &["supervise", "install"]);
    assert!(o.status.success(), "install: {}", o.all());
    let s = fx.serve();
    assert!(wait_for(120, || !fx.passes().is_empty()), "serve is up");
    s.halt();
    let snap = fx.root.join("snap");
    std::fs::create_dir_all(&snap).unwrap();
    for d in ["work", "home", "state"] {
        copy_tree(&fx.root.join(d), &snap.join(d));
    }
    let restore = || {
        for d in ["work", "home", "state"] {
            std::fs::remove_dir_all(fx.root.join(d)).unwrap();
            copy_tree(&snap.join(d), &fx.root.join(d));
        }
    };

    // Not installed.
    let o = fx.hexa(&fx.work, &["supervise", "uninstall"]);
    assert!(o.status.success(), "uninstall: {}", o.all());
    assert!(!fx
        .root
        .join("config/systemd/user/hexa-supervise.service")
        .exists());
    let absent = run_all();
    restore();

    // Installed and stopped.
    let o = fx.hexa(&fx.work, &["supervise", "install"]);
    assert!(o.status.success(), "install: {}", o.all());
    assert!(fx
        .root
        .join("config/systemd/user/hexa-supervise.service")
        .exists());
    let stopped = run_all();
    restore();

    // Running.
    let passes = fx.passes().len();
    let s = fx.serve();
    assert!(
        wait_for(120, || fx.passes().len() > passes),
        "serve is up and has passed"
    );
    let running = run_all();
    s.halt();

    for (i, v) in verbs.iter().enumerate() {
        assert_eq!(
            absent[i],
            running[i],
            "`hexa {}` gives the same result not installed as with the supervisor running",
            v.join(" ")
        );
        assert_eq!(
            stopped[i],
            running[i],
            "`hexa {}` gives the same result installed and stopped as with the supervisor running",
            v.join(" ")
        );
    }
}

#[test]
fn s04_dry_run_writes_nothing_and_errors_are_structured() {
    let fx = fixture(&[seed(1, "proposed", OK, None)], quiet_config("report"));
    let calls = fx.root.join("systemctl.log");
    write_exe(
        &fx.bin().join("systemctl"),
        &format!("#!/bin/sh\necho \"$@\" >> {}\n", calls.display()),
    );

    let o = fx.hexa(&fx.work, &["supervise", "install", "--dry-run"]);
    assert!(o.status.success(), "install --dry-run exits 0: {}", o.all());
    assert!(
        o.all().contains("hexa-supervise"),
        "the dry run says what it would write: {}",
        o.all()
    );
    assert!(
        !fx.root
            .join("config/systemd/user/hexa-supervise.service")
            .exists()
            && !fx
                .root
                .join("home/.config/systemd/user/hexa-supervise.service")
                .exists(),
        "no unit file is written"
    );
    assert!(!calls.exists(), "no systemctl runs");

    let o = fx.hexa(
        &fx.work,
        &["supervise", "run", "--project", "/does/not/exist"],
    );
    let err = o.json().unwrap_or_else(|| {
        panic!(
            "a JSON error object when stdout is not a terminal:\n{}",
            o.all()
        )
    });
    for k in ["code", "hint", "field", "retryable"] {
        assert!(err.get(k).is_some(), "the error has `{k}`: {err}");
    }
    assert!(!o.status.success(), "it exits non-zero: {}", o.all());
}

// ── S05–S09: wakes, the lock, no cache, restarts ────────────────────────────

#[test]
fn s05_a_burst_of_local_changes_is_one_pass_after_the_quiet_period() {
    let fx = fixture(&[seed(1, "proposed", OK, None)], quiet_config("report"));
    let s = fx.serve();
    assert!(
        wait_for(120, || fx.passes().len() == 1),
        "the first pass: {:?}",
        fx.passes()
    );
    // Let the start pass settle.
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(fx.passes().len(), 1);

    for k in 0..5 {
        if k > 0 {
            std::thread::sleep(Duration::from_secs(2));
        }
        std::fs::write(fx.work.join("notes.txt"), format!("change {k}\n")).unwrap();
        git(&fx.work, &["commit", "-qam", &format!("change {k}")]);
    }
    let last = Instant::now();
    // Nothing before the quiet period ends.
    while last.elapsed() < Duration::from_secs(29) {
        assert_eq!(
            fx.passes().len(),
            1,
            "no pass starts before 30 quiet seconds: {:?}",
            fx.passes()
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(
        wait_for(60, || fx.passes().len() >= 2),
        "a pass follows the quiet period: {:?}",
        fx.passes()
    );
    std::thread::sleep(Duration::from_secs(15));
    assert_eq!(
        fx.passes().len(),
        2,
        "exactly one pass for the burst: {:?}",
        fx.passes()
    );
    s.halt();
}

/// A project whose one ADR has a gate that takes a few seconds and logs when
/// it starts and ends, so a pass in progress can be seen from outside.
fn slow_fixture(mode: &str) -> (Fx, tempfile::TempDir, PathBuf) {
    let logs = tempfile::tempdir().unwrap();
    let log = logs.path().join("gate.log");
    let fx = fixture(
        &[seed(4, "accepted", &logging_gate(&log, 4), Some(true))],
        quiet_config(mode),
    );
    let _ = std::fs::remove_file(&log);
    (fx, logs, log)
}

#[test]
fn s06_a_wake_during_a_pass_is_folded_into_one_later_pass() {
    let (fx, _logs, log) = slow_fixture("report");
    let s = fx.serve();
    assert!(
        wait_for(120, || fx.passes().len() == 1),
        "the first pass: {:?}",
        fx.passes()
    );
    assert!(
        !gate_log(&log).0.is_empty(),
        "a pass runs the ADR's gate (the fixture's slow step)"
    );
    // A pass in progress.
    let o = fx.hexa(&fx.work, &["supervise", "wake"]);
    assert!(o.status.success(), "wake: {}", o.all());
    assert!(
        wait_for(30, || gate_running(&log)),
        "the woken pass is running"
    );
    // Two wakes and a SIGUSR1 while it runs.
    for _ in 0..2 {
        let o = fx.hexa(&fx.work, &["supervise", "wake"]);
        assert!(o.status.success(), "wake: {}", o.all());
    }
    s.signal(libc::SIGUSR1);
    assert_eq!(
        fx.passes().len(),
        1,
        "the second pass had not ended when the wakes were sent"
    );
    assert!(
        wait_for(120, || fx.passes().len() >= 3),
        "one more pass after the current one: {:?}",
        fx.passes()
    );
    // Long enough for any further pass to start and end.
    std::thread::sleep(Duration::from_secs(20));
    assert_eq!(
        fx.passes().len(),
        3,
        "the wakes fold into exactly one later pass: {:?}",
        fx.passes()
    );
    let (lines, overlapped) = gate_log(&log);
    assert!(!overlapped, "passes never run concurrently: {lines:?}");
    s.halt();
}

#[test]
fn s07_a_manual_run_never_overlaps_a_pass_that_serve_holds() {
    let (fx, _logs, log) = slow_fixture("report");
    let s = fx.serve();
    assert!(
        wait_for(120, || fx.passes().len() == 1),
        "the first pass: {:?}",
        fx.passes()
    );
    let o = fx.hexa(&fx.work, &["supervise", "wake"]);
    assert!(o.status.success(), "wake: {}", o.all());
    assert!(
        wait_for(30, || gate_running(&log)),
        "serve's pass is running and holds the lock"
    );
    let starts_before = gate_log(&log).0.iter().filter(|l| *l == "start").count();
    let o = fx.hexa(&fx.work, &["supervise", "run", "--json"]);
    let r = o
        .json()
        .unwrap_or_else(|| panic!("run prints a JSON report:\n{}", o.all()));
    assert!(
        r.get("pass").is_some() || r.get("busy").is_some() || r.get("code").is_some(),
        "run answered: {r}"
    );
    assert!(wait_for(60, || !gate_running(&log)), "every pass finished");
    let (lines, overlapped) = gate_log(&log);
    assert!(
        !overlapped,
        "the manual run performed no pass while serve held the lock: {lines:?}"
    );
    if r["busy"] == true {
        assert_eq!(
            lines.iter().filter(|l| *l == "start").count(),
            starts_before,
            "a run that found the lock held did no pass: {lines:?}"
        );
    }
    s.halt();
    // No two passes wrote the state: each pass number is recorded once, in order.
    let nums: Vec<u64> = fx
        .passes()
        .iter()
        .filter_map(|p| p["pass"].as_u64())
        .collect();
    let expected: Vec<u64> = (1..=nums.len() as u64).collect();
    assert_eq!(nums, expected, "one writer at a time: {:?}", fx.passes());
}

#[test]
fn s08_no_cache_an_edit_between_passes_is_seen_without_an_event() {
    let x = 1;
    // Report mode: the pass reads and classifies, and takes no step that would
    // move the ADR on before the pass under test reads it.
    let mut cfg = quiet_config("report");
    cfg["interval_secs"] = json!(60);
    let fx = fixture(&[seed(x, "proposed", OK, None)], cfg);
    let s = fx.serve();
    assert!(
        wait_for(120, || !fx.passes().is_empty()),
        "the first pass: {:?}",
        fx.passes()
    );
    let first = fx.passes()[0].clone();
    let needs_spec = format!("{}:spec", id(x));
    assert_eq!(
        item(&first, &needs_spec).map(|i| i["class"].clone()),
        Some(json!("person")),
        "the first pass says the ADR needs a spec: {first}"
    );

    // Drafted, committed and complete between passes; nothing wakes it but the schedule.
    std::fs::write(
        fx.work.join(format!("docs/specs/{}.json", id(x))),
        spec_json(x),
    )
    .unwrap();
    fx.commit_main("draft the spec");
    let o = fx.hexa(&fx.work, &["spec", "check", &id(x)]);
    assert!(o.status.success(), "the spec is complete: {}", o.all());
    let after = fx.passes().len() as u64 + 2;
    assert!(
        wait_for(300, || fx
            .passes()
            .iter()
            .any(|p| p["pass"].as_u64() >= Some(after))),
        "a scheduled pass runs after the edit: {:?}",
        fx.passes()
    );
    let later = fx
        .passes()
        .into_iter()
        .find(|p| p["pass"].as_u64() >= Some(after))
        .unwrap();
    s.halt();
    assert!(
        item(&later, &needs_spec).is_none(),
        "the old reading is not reused: {later}"
    );
    let accept = format!("{}:accept-spec", id(x));
    assert!(
        item(&later, &accept).is_some() || acted(&later, &accept).is_some(),
        "the ADR is classified from its new spec state: {later}"
    );
}

#[test]
fn s09_a_restart_loses_nothing() {
    let failing = format!("grep -q never notes.txt && {OK}");
    let cases: Vec<(Vec<Seed>, u32)> = vec![
        (
            vec![
                seed(1, "proposed", OK, None),
                Seed {
                    edit: Some("notes.txt"),
                    ..seed(3, "accepted", &failing, Some(true))
                },
            ],
            1,
        ),
        (
            vec![
                seed(2, "proposed", OK, Some(false)),
                seed(4, "accepted", OK, Some(true)),
            ],
            3,
        ),
        (
            vec![
                Seed {
                    edit: Some("notes.txt"),
                    ..seed(3, "accepted", &failing, Some(true))
                },
                seed(5, "proposed", OK, None),
                seed(6, "proposed", OK, Some(false)),
            ],
            2,
        ),
    ];
    let mut moved = 0;
    for (k, (seeds, max_attempts)) in cases.iter().enumerate() {
        let mut cfg = quiet_config("dispatch");
        cfg["max_attempts"] = json!(max_attempts);
        let steady = fixture(seeds, cfg.clone());
        let restarted = fixture(seeds, cfg);

        // Unrestarted: two passes in one process.
        let s = steady.serve();
        assert!(wait_for(180, || steady.passes().len() == 1), "case {k}");
        let o = steady.hexa(&steady.work, &["supervise", "wake"]);
        assert!(o.status.success(), "case {k}: wake: {}", o.all());
        assert!(
            wait_for(180, || steady.passes().len() == 2),
            "case {k}: {:?}",
            steady.passes()
        );
        s.halt();

        // Killed with SIGKILL between passes, then started again.
        let mut s = restarted.serve();
        assert!(wait_for(180, || restarted.passes().len() == 1), "case {k}");
        s.kill9();
        let s = restarted.serve();
        assert!(
            wait_for(180, || restarted.passes().len() == 2),
            "case {k}: {:?}",
            restarted.passes()
        );
        s.halt();

        let (a, b) = (&steady.passes()[1], &restarted.passes()[1]);
        moved += usize::from(item_set(&steady.passes()[0]) != item_set(a));
        assert_eq!(a["pass"], 2, "case {k}: {a}");
        assert_eq!(
            b["pass"], 2,
            "case {k}: the pass count survives the kill: {b}"
        );
        assert!(!item_set(a).is_empty(), "case {k}: {a}");
        assert_eq!(
            item_set(a),
            item_set(b),
            "case {k}: the same items after a kill -9:\nsteady:    {a}\nrestarted: {b}"
        );
        assert_eq!(
            acted_set(a),
            acted_set(b),
            "case {k}: the same actions after a kill -9:\nsteady:    {a}\nrestarted: {b}"
        );
    }
    assert!(
        moved > 0,
        "in some case the second pass differs from the first, so what carried over mattered"
    );
}

// ── S10–S12: reading the sources ────────────────────────────────────────────

fn reading(id: &str, status: &str, age_days: i64, spec: SpecState) -> AdrReading {
    AdrReading {
        id: id.into(),
        status: status.into(),
        age_days,
        units_total: 1,
        unbuilt: vec!["1".into()],
        gate: Some(OK.into()),
        gate_passes: None,
        spec,
        legacy: false,
        held_by: None,
        owner_quote: None,
        supervisor_authored: false,
        edit_file: None,
        sealed_drift: vec![],
        unlanded: false,
        declined: false,
        workplan: Workplan::Missing,
        suite: None,
        suite_passes: None,
    }
}

#[test]
fn s10_a_proposed_adr_is_reported_before_ci_goes_red() {
    let x = id(10);
    let cfg = Config {
        stale_warn_days: 21,
        ..Config::default()
    };
    let r = Readings {
        adrs: vec![reading(&x, "proposed", 22, SpecState::None)],
        ..Readings::default()
    };
    let out = classify(&r, &History::default(), &cfg);
    let key = format!("{x}:stale");
    let it = out
        .iter()
        .find(|i| i.key == key)
        .unwrap_or_else(|| panic!("an item keyed {key}: {out:?}"));
    assert_eq!(it.class, Class::Person, "{it:?}");
    assert!(it.why.contains("22"), "it names the age: {it:?}");
    assert!(
        it.why.contains("30") && it.why.to_ascii_lowercase().contains("ci"),
        "it says CI fails at 30: {it:?}"
    );
    match &it.action {
        Action::Report { command } => assert!(
            command.contains(&format!("hexa spec draft {x}")),
            "the command the person runs: {it:?}"
        ),
        other => panic!("a report with the person's command, not {other:?}"),
    }

    // Under the warning age, or with a spec, nothing stale is said.
    let young = Readings {
        adrs: vec![reading(&x, "proposed", 20, SpecState::None)],
        ..Readings::default()
    };
    assert!(
        !classify(&young, &History::default(), &cfg)
            .iter()
            .any(|i| i.key == key),
        "20 days is under the warning"
    );
}

#[test]
fn s11_an_unreadable_source_fails_the_pass_and_is_never_nothing_to_do() {
    let fx = fixture(&[seed(1, "proposed", OK, None)], quiet_config("dispatch"));
    // An ADR file the board cannot read.
    std::fs::write(
        fx.work.join(format!("docs/adrs/{}-broken.md", id(9))),
        b"\xff\xfe not text\n",
    )
    .unwrap();
    fx.commit_main("an unreadable ADR");
    let board = fx.hexa(&fx.work, &["adr", "board", "--json"]);
    assert!(
        !board.status.success(),
        "the given: the board exits with an error: {}",
        board.all()
    );

    let o = fx.hexa(&fx.work, &["supervise", "run", "--json"]);
    let r = o
        .json()
        .unwrap_or_else(|| panic!("the pass answers in JSON:\n{}", o.all()));
    assert!(
        !o.status.success(),
        "the pass fails: exit {:?}, {r}",
        o.status.code()
    );
    assert!(
        o.all().to_ascii_lowercase().contains("board"),
        "it names the board as the source: {}",
        o.all()
    );
    assert!(
        items(&r).is_empty(),
        "no items are classified from a partial read: {r}"
    );
    assert!(
        r["acted"].as_array().is_none_or(|a| a.is_empty()),
        "no action is taken: {r}"
    );
    assert_ne!(r["clean"], true, "the project is not reported clean: {r}");
    assert!(
        fx.forge.lock().unwrap().prs.is_empty(),
        "nothing reached the forge"
    );
}

#[test]
fn s12_an_absent_optional_source_is_not_a_failure() {
    let fx = fixture(
        &[
            seed(1, "proposed", OK, None),
            seed(4, "accepted", OK, Some(true)),
        ],
        quiet_config("report"),
    );
    std::fs::remove_dir_all(fx.work.join("docs/workplans")).unwrap();
    fx.commit_main("no workplans");
    let (ok, r) = fx.run_pass();
    assert!(ok, "the pass completes: {r}");
    assert!(
        item(&r, &format!("{}:spec", id(1))).is_some(),
        "the other sources were read: {r}"
    );
    assert!(
        r["errors"].as_array().is_none_or(|e| e.is_empty()),
        "no source failed: {r}"
    );
    assert!(
        !r.to_string().contains("reconcile"),
        "`hexa plan reconcile` was not read: {r}"
    );
    assert!(
        !fx.work.join("docs/workplans").exists(),
        "nothing created the workplans directory"
    );
}

// ── S44–S47: the report ─────────────────────────────────────────────────────

#[test]
fn s44_each_pass_appends_one_line_to_wakes_jsonl() {
    let mut cfg = quiet_config("dispatch");
    cfg["interval_secs"] = json!(60);
    let fx = fixture(
        &[
            seed(1, "proposed", OK, None),
            seed(2, "proposed", OK, Some(false)),
        ],
        cfg,
    );
    let s = fx.serve();
    assert!(
        wait_for(180, || fx.passes().len() >= 2),
        "a pass triggered by the schedule: {:?}",
        fx.passes()
    );
    s.halt();

    let lines = fx.passes();
    let nums: Vec<u64> = lines.iter().filter_map(|p| p["pass"].as_u64()).collect();
    let expected: Vec<u64> = (1..=nums.len() as u64).collect();
    assert_eq!(nums, expected, "exactly one line per pass: {lines:?}");

    let work = fx.work.display().to_string();
    for line in &lines {
        let m = line.as_object().unwrap();
        assert!(
            m.values().any(|v| v.as_str().is_some_and(is_rfc3339)),
            "the time: {line}"
        );
        assert!(
            line["trigger"].as_str().is_some_and(|t| !t.is_empty()),
            "the trigger: {line}"
        );
        assert!(
            m.keys().any(|k| k.contains("project")) || line.to_string().contains(&work),
            "each project: {line}"
        );
        let its = line["items"]
            .as_array()
            .unwrap_or_else(|| panic!("each item: {line}"));
        assert!(
            its.iter().all(|i| i["class"].is_string()),
            "each item with its class: {line}"
        );
        assert!(
            m.iter().any(|(k, v)| k.contains("act") && v.is_array()),
            "the actions: {line}"
        );
        assert!(
            m.keys().any(|k| k.contains("skip")),
            "what was skipped and why: {line}"
        );
        assert!(
            m.iter().any(|(k, v)| k.contains("spen") && v.is_number()),
            "the spend: {line}"
        );
    }
    assert_ne!(
        lines[1]["trigger"], lines[0]["trigger"],
        "the second pass came from the schedule, not the start"
    );
    // Actions carry their result objects.
    let results: Vec<&Value> = lines
        .iter()
        .flat_map(|l| {
            l.as_object()
                .unwrap()
                .iter()
                .filter(|(k, v)| k.contains("act") && v.is_array())
                .flat_map(|(_, v)| v.as_array().unwrap().iter())
        })
        .collect();
    assert!(!results.is_empty(), "some pass acted: {lines:?}");
    assert!(
        results
            .iter()
            .all(|a| a.is_object() && (a.get("ok").is_some() || a.get("result").is_some())),
        "each action with its result: {results:?}"
    );
}

/// A notify command that logs each call, one argument per line.
fn notify_script(fx: &Fx) -> (String, PathBuf) {
    let log = fx.root.join("notify.log");
    let script = fx.root.join("notify.sh");
    write_exe(
        &script,
        &format!(
            "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n--arg--\\n' \"$a\" >> {l}; done\nprintf '==call==\\n' >> {l}\n",
            l = log.display()
        ),
    );
    (format!("{} {{summary}} {{json}}", script.display()), log)
}

fn notify_calls(log: &Path) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    text.split("==call==\n")
        .filter(|c| !c.is_empty())
        .map(|c| {
            c.split("\n--arg--\n")
                .map(str::to_string)
                .filter(|a| !a.is_empty())
                .collect()
        })
        .collect()
}

/// Every way a message could leave the machine but `notify`, as logging fakes.
fn fake_messengers(fx: &Fx) -> PathBuf {
    let log = fx.root.join("messengers.log");
    for m in [
        "sendmail",
        "mail",
        "mailx",
        "msmtp",
        "notify-send",
        "wall",
        "write",
    ] {
        write_exe(
            &fx.bin().join(m),
            &format!("#!/bin/sh\necho \"{m} $*\" >> {}\n", log.display()),
        );
    }
    log
}

/// Whether some file in the state directory records `key` as reported.
fn recorded_as_reported(state: &Path, key: &str) -> bool {
    let Ok(rd) = std::fs::read_dir(state) else {
        return false;
    };
    rd.flatten().any(|e| {
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        let docs: Vec<Value> = serde_json::from_str::<Value>(&text)
            .map(|v| vec![v])
            .unwrap_or_else(|_| {
                text.lines()
                    .filter_map(|l| serde_json::from_str(l).ok())
                    .collect()
            });
        docs.iter().any(|d| {
            all_values(d).iter().any(|(k, v)| {
                k == "reported"
                    && v.as_array()
                        .is_some_and(|a| a.iter().any(|x| x.as_str() == Some(key)))
            })
        })
    })
}

#[test]
fn s45_notify_runs_for_something_new() {
    let fx = fixture(&[seed(1, "proposed", OK, None)], json!({}));
    let (notify, log) = notify_script(&fx);
    let mut cfg = quiet_config("report");
    cfg["notify"] = json!(notify);
    std::fs::write(
        fx.work.join(".hexa/project.json"),
        serde_json::to_string_pretty(&json!({"supervise": cfg, "gate": {"full": OK}})).unwrap(),
    )
    .unwrap();
    fx.commit_main("notify");

    let key = format!("{}:spec", id(1));
    let (ok, r) = fx.run_pass();
    assert!(ok, "the pass completes: {r}");
    assert_eq!(
        item(&r, &key).map(|i| i["class"].clone()),
        Some(json!("person")),
        "a person item not reported before: {r}"
    );
    let calls = notify_calls(&log);
    assert_eq!(calls.len(), 1, "notify runs once: {calls:?}");
    let call = &calls[0];
    assert!(
        call.iter().any(|a| a.contains(&id(1))),
        "the summary is substituted: {call:?}"
    );
    assert!(
        call.iter()
            .any(|a| serde_json::from_str::<Value>(a).is_ok_and(|v| v.is_object())),
        "the JSON is substituted: {call:?}"
    );
    assert!(
        recorded_as_reported(&fx.state(), &key),
        "the item is recorded as reported"
    );
}

#[test]
fn s46_nothing_new_notifies_no_one() {
    let key = format!("{}:spec", id(1));

    // Already reported: the next pass says nothing.
    let fx = fixture(&[seed(1, "proposed", OK, None)], json!({}));
    let (notify, log) = notify_script(&fx);
    let messengers = fake_messengers(&fx);
    let mut cfg = quiet_config("report");
    cfg["notify"] = json!(notify);
    std::fs::write(
        fx.work.join(".hexa/project.json"),
        serde_json::to_string_pretty(&json!({"supervise": cfg, "gate": {"full": OK}})).unwrap(),
    )
    .unwrap();
    fx.commit_main("notify");
    let (ok, r) = fx.run_pass();
    assert!(ok && item(&r, &key).is_some(), "the first pass: {r}");
    assert_eq!(notify_calls(&log).len(), 1, "the first pass reports it");
    let (ok, r) = fx.run_pass();
    assert!(ok, "the next pass completes: {r}");
    assert!(
        item(&r, &key).is_some(),
        "the same person item is still there: {r}"
    );
    assert_eq!(
        notify_calls(&log).len(),
        1,
        "nothing new: notify does not run again"
    );
    assert!(
        !messengers.exists(),
        "no mail or message by other means: {}",
        std::fs::read_to_string(&messengers).unwrap_or_default()
    );

    // `notify` null: a new person item notifies no one.
    let fx = fixture(&[seed(1, "proposed", OK, None)], quiet_config("report"));
    let messengers = fake_messengers(&fx);
    let (ok, r) = fx.run_pass();
    assert!(ok, "the pass completes: {r}");
    assert_eq!(
        item(&r, &key).map(|i| i["class"].clone()),
        Some(json!("person")),
        "a new person item: {r}"
    );
    assert!(
        !messengers.exists(),
        "with notify null, no mail or message by any means: {}",
        std::fs::read_to_string(&messengers).unwrap_or_default()
    );
}

#[test]
fn s47_each_thing_is_said_once() {
    const CLASSES: [Class; 6] = [
        Class::Agent,
        Class::Record,
        Class::Person,
        Class::Held,
        Class::Parked,
        Class::Waiting,
    ];
    // A small deterministic generator: no new dependency.
    let mut state: u64 = 0x0026_1129_0029;
    let mut next = move || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        state >> 33
    };
    let mut nonempty = 0;
    for case in 0..500 {
        let n = (next() % 12) as usize;
        let list: Vec<Item> = (0..n)
            .map(|k| {
                let class = CLASSES[(next() % 6) as usize];
                Item {
                    key: format!("{}:k{}", id(case % 7), next() % 9 + k as u64 * 10),
                    adr: Some(id(case % 7)),
                    class,
                    action: Action::None,
                    why: format!("case {case} item {k}"),
                }
            })
            .collect();
        let mut h = History {
            pass: next() % 5,
            ..History::default()
        };
        for i in &list {
            if next() % 2 == 0 {
                h.reported.insert(i.key.clone());
            }
        }
        // Keys reported that no item holds now.
        for j in 0..(next() % 3) {
            h.reported.insert(format!("gone:{case}:{j}"));
        }
        let got: Vec<&Item> = news(&list, &h);
        let want: Vec<&Item> = list
            .iter()
            .filter(|i| {
                matches!(i.class, Class::Person | Class::Parked) && !h.reported.contains(&i.key)
            })
            .collect();
        let as_keys = |v: &[&Item]| -> BTreeSet<(String, Class)> {
            v.iter().map(|i| (i.key.clone(), i.class)).collect()
        };
        assert_eq!(
            as_keys(&got),
            as_keys(&want),
            "case {case}: news is the unreported person and parked items\nitems: {list:?}\nreported: {:?}",
            h.reported
        );
        assert_eq!(got.len(), want.len(), "case {case}: each once");
        assert!(
            got.iter().all(|i| !matches!(
                i.class,
                Class::Agent | Class::Record | Class::Held | Class::Waiting
            )),
            "case {case}: never agent, record, held or waiting items"
        );
        nonempty += usize::from(!got.is_empty());
    }
    assert!(nonempty > 100, "the cases exercise news: {nonempty}");
}
