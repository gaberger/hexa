//! ADR-2612051106: the panel has an HTML view, served on localhost, that
//! shows and does what the pane does. One test per accepted scenario
//! (docs/specs/ADR-2612051106.json, S01-S22), written from the scenarios.
//!
//! What the tests hold the build to:
//! - `hexa panel serve` prints `http://127.0.0.1:<port>/?t=<token>`; every
//!   route takes the token as the `t` query parameter. Routes: `/` (the page),
//!   `/state` (the `PanelState` as JSON), `/events` (server-sent events, each
//!   `data:` line one `PanelState`), `POST /act` (one JSON action).
//! - `hexa_core::ports::panel`: `PanelSource`, `PanelClock`, `PanelFacts`,
//!   `PanelState`, `Action`, `build_state`, `blocked_reason`.
//! - `hexa_cli::commands::panel`: `PanelDeps`, `start`, and the handle it
//!   returns (`port`, `token`, `wait`, `stop`).
//! - The page is one HTML document whose inline script sets
//!   `window.hexaPanel.render(state)`, which draws under `#app` with
//!   `createElement` and `textContent`. It marks what it draws:
//!   `data-section`, `data-row`, `data-segment`, `data-lane`, `data-step`,
//!   `data-unavailable`.
#![allow(unused, clippy::all)]

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use hexa_cli::commands::panel::{start, PanelDeps};
use hexa_core::ports::panel::{
    blocked_reason, build_state, Action, PanelClock, PanelFacts, PanelSource, PanelState,
};
use serde_json::{json, Value};

const BIN: &str = env!("CARGO_BIN_EXE_hexa");

/// The sandbox's one ADR. Assembled at run time: a literal id in source would
/// claim a decision exists.
fn the_id() -> String {
    format!("ADR-{}", "2701020304")
}

// ── a project on disk, and the real binary ──────────────────────────────────

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git");
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

struct Sandbox {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
    person: Option<String>,
}

impl Sandbox {
    /// A committed project with one accepted ADR whose spec nobody has accepted.
    fn new(person: Option<&str>) -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work");
        let home = tmp.path().join("home");
        fs::create_dir_all(dir.join("docs/adrs")).unwrap();
        fs::create_dir_all(dir.join("docs/specs")).unwrap();
        fs::create_dir_all(dir.join(".hexa")).unwrap();
        fs::create_dir_all(&home).unwrap();
        let id = the_id();
        fs::write(dir.join(".gitignore"), ".hexa/\ntarget/\n").unwrap();
        fs::write(dir.join(".hexa/project.json"), "{\"name\":\"sandbox\"}\n").unwrap();
        fs::write(dir.join("README.md"), "sandbox\n").unwrap();
        // A spec is accepted only where its tests could run: a crate.
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        fs::write(dir.join("src/lib.rs"), "pub fn f() {}\n").unwrap();
        fs::write(
            dir.join(format!("docs/adrs/{id}-a-decision.md")),
            format!(
                "# {id}: A decision\n\n**Status:** Accepted\n**Date:** 2026-11-01\n\n## Context\n\nx\n\n\
                 ## Decision\n\n1. **It holds.** Always.\n\n## Consequences\n\nx\n"
            ),
        )
        .unwrap();
        let sc = |sid: &str, kind: &str| {
            json!({
                "id": sid, "decision": ["§1"], "kind": kind, "description": format!("{sid} holds"),
                "given": "a thing", "when": "it runs", "then": "it holds"
            })
        };
        let spec = json!({
            "adr": id, "feature": "a feature to accept", "description": "d", "accepted": null, "sealed": {},
            "specs": [sc("S1", "example"), sc("S2", "negative")]
        });
        fs::write(
            dir.join(format!("docs/specs/{id}.json")),
            serde_json::to_string_pretty(&spec).unwrap(),
        )
        .unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["config", "user.name", "checkout user"]);
        git(&dir, &["config", "user.email", "t@example.invalid"]);
        git(&dir, &["config", "commit.gpgsign", "false"]);
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-qm", "init"]);
        Sandbox {
            _tmp: tmp,
            dir,
            home,
            person: person.map(str::to_string),
        }
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(BIN);
        c.args(args)
            .current_dir(&self.dir)
            .env("HOME", &self.home)
            .env("HEXA_HOME", self.home.join(".hexa"))
            .env("HEXA_PROJECT_ROOT", &self.dir)
            .env("CLAUDE_PROJECT_DIR", &self.dir)
            .env("NO_COLOR", "1")
            .env_remove("HEXA_PERSON")
            .env_remove("HEXA_TASK")
            .env_remove("HEXA_INTERNAL")
            .env_remove("BROWSER");
        if let Some(p) = &self.person {
            c.env("HEXA_PERSON", p);
        }
        c
    }

    fn hexa(&self, args: &[&str]) -> (i32, String) {
        let o = self.cmd(args).output().expect("run hexa");
        (
            o.status.code().unwrap_or(-1),
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
        )
    }

    fn spec(&self) -> Value {
        serde_json::from_str(
            &fs::read_to_string(self.dir.join(format!("docs/specs/{}.json", the_id()))).unwrap(),
        )
        .unwrap()
    }

    fn spec_is_accepted(&self) -> bool {
        !self.spec()["accepted"].is_null()
    }

    fn commits(&self) -> usize {
        git(&self.dir, &["rev-list", "--count", "HEAD"])
            .parse()
            .unwrap()
    }

    /// The records of running servers: `$HEXA_HOME/panel/*.json`.
    fn records(&self) -> Vec<Value> {
        let Ok(rd) = fs::read_dir(self.home.join(".hexa/panel")) else {
            return Vec::new();
        };
        rd.flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| serde_json::from_str(&fs::read_to_string(e.path()).ok()?).ok())
            .collect()
    }

    fn serve(&self) -> Served {
        self.serve_with(&[])
    }

    /// `hexa panel serve`, up: the URL it printed, taken apart.
    fn serve_with(&self, extra: &[&str]) -> Served {
        let mut args = vec!["panel", "serve"];
        args.extend_from_slice(extra);
        let mut child = self
            .cmd(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn hexa panel serve");
        let stdout = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(line) => {
                    if let Some(url) = url_in(&line) {
                        let (port, token) = url_parts(&url);
                        return Served {
                            child,
                            url,
                            port,
                            token,
                        };
                    }
                    seen.push(line);
                }
                Err(_) => {
                    let _ = child.kill();
                    let mut err = String::new();
                    let _ = child.stderr.take().map(|mut e| e.read_to_string(&mut err));
                    panic!("`hexa panel serve` printed no http://127.0.0.1 URL within 30s.\nstdout: {seen:?}\nstderr: {err}");
                }
            }
        }
    }
}

fn url_in(line: &str) -> Option<String> {
    let at = line.find("http://127.0.0.1:")?;
    Some(line[at..].split_whitespace().next().unwrap().to_string())
}

/// (port, token) of `http://127.0.0.1:<port>/?t=<token>`.
fn url_parts(url: &str) -> (u16, String) {
    let rest = url
        .strip_prefix("http://127.0.0.1:")
        .unwrap_or_else(|| panic!("the URL is on 127.0.0.1: {url}"));
    let port: u16 = rest
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or_else(|_| panic!("the URL has a port: {url}"));
    let token = url
        .split("?t=")
        .nth(1)
        .unwrap_or_else(|| panic!("the URL carries the token as ?t=: {url}"))
        .to_string();
    (port, token)
}

struct Served {
    child: Child,
    url: String,
    port: u16,
    token: String,
}

impl Served {
    fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
    fn path(&self, route: &str) -> String {
        format!("{route}?t={}", self.token)
    }
    /// A request as the page makes it: the token and its own Origin.
    fn as_page(&self, method: &str, route: &str, body: &str) -> Resp {
        http(
            self.port,
            method,
            &self.path(route),
            &[("Origin", self.origin())],
            body,
        )
    }
    fn state(&self) -> Value {
        let r = self.as_page("GET", "/state", "");
        assert_eq!(r.status, 200, "GET /state as the page: {}", r.body);
        serde_json::from_str(&r.body).unwrap_or_else(|e| panic!("/state is JSON ({e}): {}", r.body))
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ── HTTP by hand ─────────────────────────────────────────────────────────────

struct Resp {
    status: u16,
    head: String,
    body: String,
}

fn send(port: u16, method: &str, path: &str, headers: &[(&str, String)], body: &str) -> TcpStream {
    let mut s = TcpStream::connect(("127.0.0.1", port))
        .unwrap_or_else(|e| panic!("connect 127.0.0.1:{port}: {e}"));
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let mut req =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() || method == "POST" {
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    req.push_str("\r\n");
    req.push_str(body);
    s.write_all(req.as_bytes()).unwrap();
    s
}

fn status_of(head: &str) -> u16 {
    head.split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or_else(|| panic!("an HTTP status line, got: {head:?}"))
}

/// The whole response; the server closes when it is done.
fn http(port: u16, method: &str, path: &str, headers: &[(&str, String)], body: &str) -> Resp {
    let mut s = send(port, method, path, headers, body);
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
    Resp {
        status: status_of(head),
        head: head.to_string(),
        body: body.to_string(),
    }
}

/// The status alone: reads the head and hangs up (a stream never ends).
fn status_only(port: u16, method: &str, path: &str, headers: &[(&str, String)], body: &str) -> u16 {
    let mut s = send(port, method, path, headers, body);
    let mut raw = Vec::new();
    let mut buf = [0u8; 512];
    while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => raw.extend_from_slice(&buf[..n]),
        }
    }
    status_of(&String::from_utf8_lossy(&raw))
}

/// An open event stream: `next` is the next `PanelState` the server pushed.
struct Stream {
    s: TcpStream,
    buf: Vec<u8>,
    head_read: bool,
}

impl Stream {
    fn open(port: u16, token: &str) -> Stream {
        let s = send(
            port,
            "GET",
            &format!("/events?t={token}"),
            &[
                ("Origin", format!("http://127.0.0.1:{port}")),
                ("Accept", "text/event-stream".to_string()),
            ],
            "",
        );
        Stream {
            s,
            buf: Vec::new(),
            head_read: false,
        }
    }

    fn fill(&mut self, deadline: Instant) -> bool {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        self.s.set_read_timeout(Some(left)).unwrap();
        let mut b = [0u8; 8192];
        match self.s.read(&mut b) {
            Ok(0) | Err(_) => false,
            Ok(n) => {
                self.buf.extend_from_slice(&b[..n]);
                true
            }
        }
    }

    /// The next state event within `within`, or None.
    fn next(&mut self, within: Duration) -> Option<Value> {
        let deadline = Instant::now() + within;
        loop {
            if !self.head_read {
                if let Some(at) = self.buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&self.buf[..at]).to_string();
                    assert_eq!(status_of(&head), 200, "the event stream opens: {head}");
                    assert!(
                        head.to_lowercase().contains("text/event-stream"),
                        "it is a server-sent-events stream: {head}"
                    );
                    self.buf.drain(..at + 4);
                    self.head_read = true;
                    continue;
                }
            } else if let Some(at) = self.buf.windows(2).position(|w| w == b"\n\n") {
                let event = String::from_utf8_lossy(&self.buf[..at]).to_string();
                self.buf.drain(..at + 2);
                let data: String = event
                    .lines()
                    .filter_map(|l| l.strip_prefix("data:"))
                    .map(str::trim_start)
                    .collect::<Vec<_>>()
                    .join("\n");
                if data.is_empty() {
                    continue; // a comment or a keep-alive
                }
                return Some(
                    serde_json::from_str(&data).unwrap_or_else(|e| {
                        panic!("an event's data is a PanelState ({e}): {data}")
                    }),
                );
            }
            if !self.fill(deadline) {
                return None;
            }
        }
    }
}

// ── fixtures: hexa's JSON, as its verbs print it ─────────────────────────────

fn ask(id: &str, question: &str, options: &[(&str, &str)]) -> Value {
    json!({"id": id, "question": question, "at": "2026-12-05T10:00:00Z",
           "options": options.iter().map(|(l, c)| json!({"label": l, "command": c})).collect::<Vec<_>>()})
}

fn step(n: u64, title: &str, status: &str, closeout: Option<&str>) -> Value {
    let mut s = json!({"n": n, "title": title, "status": status, "waiting_on": null});
    if let Some(c) = closeout {
        s["closeout"] = json!(c);
    }
    s
}

fn loop_entry(adr: &str, checklist: &[Value]) -> Value {
    json!({"adr": adr, "age": "42s", "age_secs": 42, "alive": true, "checklist": checklist,
           "checklist_done": checklist.iter().filter(|c| c["status"] == "done").count(), "checklist_total": checklist.len(),
           "fast_gate": null, "gate": "cargo test", "session": "s-1", "stage": "build", "this_session": true,
           "updated": "2026-12-05T16:16:35Z", "worktree": "/work"})
}

fn status(adr: &str, checklist: &[Value], next: Value) -> Value {
    let l = loop_entry(adr, checklist);
    json!({"ok": true, "project": "/work", "hexa_dir": true,
           "git": {"repo": true, "branch": "main", "head": "abc1234", "upstream": "origin/main", "ahead": 2, "behind": 0, "dirty": 1},
           "loop": {"adr": adr, "stage": "build", "gate": "cargo test", "session": "s-1", "worktree": "/work", "recorded": true, "readable": true,
                    "checklist": checklist, "loops": [l]},
           "next": next, "runs": [], "tasks": [], "agents": [], "recent": []})
}

fn board(adrs: &[(&str, &str, &str, &str)]) -> Value {
    // (id, title, state, status)
    json!({"ok": true, "summary": {"adrs": adrs.len(), "built": 0, "units": adrs.len(), "percent": 0, "drift": 0, "by_state": {}},
           "adrs": adrs.iter().map(|(id, title, state, st)| json!({
               "id": id, "title": format!("{id}: {title}"), "state": state, "status": st, "in_current": true,
               "claimed_by": [], "drift": [], "elsewhere": [], "gate": "recorded", "release": null,
               "units": {"done": 0, "total": 2, "phases": [{"id": "P1", "title": "first", "built": false}, {"id": "P2", "title": "second", "built": false}]}
           })).collect::<Vec<_>>()})
}

fn release(open: &[(&str, &str)], done: &[(&str, &str)]) -> Value {
    json!({"release": "26.12.4", "version": "26.12.4", "is_open": true, "latest_tag": "26.12.3", "next_version": "26.12.5",
           "done": done.iter().map(|d| d.0).collect::<Vec<_>>(), "deferred": [], "deferred_items": [], "later": [],
           "done_items": done.iter().map(|(a, t)| json!({"adr": a, "title": t})).collect::<Vec<_>>(),
           "open": open.iter().map(|(a, t)| json!({"adr": a, "title": t, "missing": ["3 of 4 scenarios have no test", "built 0 of 2"],
               "command": format!("hexa spec tests {a} --crate <crate dir>"),
               "progress": {"scenarios": 4, "tested": 1, "built_done": 0, "built_total": 2}})).collect::<Vec<_>>(),
           "unscheduled_adrs": [], "unscheduled_workplans": []})
}

fn no_release() -> Value {
    json!({"release": null, "version": null, "is_open": false, "latest_tag": "26.12.3", "done": [], "open": [], "deferred": [], "later": [],
           "unscheduled_adrs": [], "unscheduled_workplans": []})
}

fn supervisor(person_items: &[(&str, Option<&str>, &str, &str)]) -> Value {
    // (key, adr, why, command)
    json!({"service": {"running": true, "pid": "1", "state": "running"}, "pass": 3,
           "last": {"at": "2026-12-05T16:16:36Z", "trigger": "local change", "actions": [], "errors": [], "budget_alert": false, "spent_today_usd": 1.5,
                    "items": person_items.iter().map(|(k, a, w, c)| json!({"key": k, "adr": a, "class": "person", "why": w, "action": {"kind": "report", "command": c}})).collect::<Vec<_>>()}})
}

fn specs(rows: &[(&str, &str, &str)]) -> Value {
    // (adr, feature, acceptance)
    Value::Array(rows.iter().map(|(a, f, acc)| json!({"adr": a, "feature": f, "acceptance": acc, "accepted_by": null, "scenarios": 4})).collect())
}

fn finish(items: &[(&str, &str, &str)]) -> Value {
    json!({"base": "main", "project": "work", "open": items.iter().map(|(k, w, f)| json!({"kind": k, "what": w, "fix": f})).collect::<Vec<_>>()})
}

/// A whole, healthy fixture: one ask, one spec to accept, one proposed ADR,
/// two ADRs open in the release, a two-step checklist on the first.
fn facts() -> PanelFacts {
    PanelFacts {
        status: Ok(status(
            "ADR-0000000001",
            &[
                step(1, "Write the parser", "done", None),
                step(2, "Wire the verb", "doing", None),
            ],
            json!({"adr": "ADR-0000000001", "kind": "verify", "text": "run the gate", "command": "hexa spec verify ADR-0000000001"}),
        )),
        board: Ok(board(&[
            (
                "ADR-0000000001",
                "The first decision",
                "building",
                "accepted",
            ),
            (
                "ADR-0000000002",
                "The second decision",
                "accepted",
                "accepted",
            ),
            (
                "ADR-0000000003",
                "A proposed decision",
                "proposed",
                "proposed",
            ),
        ])),
        release: Ok(release(
            &[
                ("ADR-0000000001", "The first decision"),
                ("ADR-0000000002", "The second decision"),
            ],
            &[("ADR-0000000009", "Shipped already")],
        )),
        asks: Ok(json!([ask(
            "push-main",
            "Push main to the remote?",
            &[("Yes, push", "git push"), ("Not yet", "")]
        )])),
        supervisor: Ok(supervisor(&[])),
        finish: Ok(finish(&[])),
        specs: Ok(specs(&[
            ("ADR-0000000002", "the second feature", "none"),
            ("ADR-0000000001", "the first feature", "holds"),
        ])),
        person: Some("Test Person".to_string()),
        version: Some("26.12.3".to_string()),
        ..PanelFacts::default()
    }
}

fn to_json(s: &PanelState) -> Value {
    serde_json::to_value(s).expect("a PanelState serializes")
}

fn arr<'a>(v: &'a Value, what: &str) -> &'a Vec<Value> {
    v.as_array()
        .unwrap_or_else(|| panic!("{what} is a list, got {v}"))
}

/// A part's value: `{"value": …, "unavailable": []}`.
fn part<'a>(state: &'a Value, name: &str) -> &'a Value {
    let p = &state[name];
    assert!(p.is_object(), "the state has a `{name}` part: {state}");
    assert!(
        arr(&p["unavailable"], "unavailable").is_empty(),
        "`{name}` is available: {}",
        p["unavailable"]
    );
    &p["value"]
}

/// Every checklist step drawn, wherever it is drawn: in a lane, or in the loop.
fn all_steps(state: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for l in arr(part(state, "lanes"), "lanes") {
        out.extend(l["checklist"].as_array().cloned().unwrap_or_default());
    }
    out.extend(
        part(state, "loop")["checklist"]
            .as_array()
            .cloned()
            .unwrap_or_default(),
    );
    out
}

// ── the fixture source, a clock that is told the time, a server in this process ──

struct Fixture {
    facts: Mutex<PanelFacts>,
    reads: AtomicUsize,
}

impl Fixture {
    fn of(f: PanelFacts) -> Arc<Fixture> {
        Arc::new(Fixture {
            facts: Mutex::new(f),
            reads: AtomicUsize::new(0),
        })
    }
    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl PanelSource for Fixture {
    fn read(&self) -> PanelFacts {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.facts.lock().unwrap().clone()
    }
}

struct FakeClock(AtomicU64);

impl PanelClock for FakeClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

fn project_dir() -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("work");
    fs::create_dir_all(dir.join(".hexa")).unwrap();
    fs::create_dir_all(dir.join("docs/adrs")).unwrap();
    (t, dir)
}

fn deps(dir: &Path, source: Arc<Fixture>, clock: Arc<FakeClock>) -> PanelDeps {
    let mut d = PanelDeps::new(dir.to_path_buf(), source, clock);
    d.poll = Duration::from_millis(25);
    d
}

fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> impl std::future::Future<Output = T> {
    async move {
        tokio::task::spawn_blocking(f)
            .await
            .expect("the blocking half of the test")
    }
}

// ── the page, drawn without a browser ────────────────────────────────────────

/// A document that records what a script builds: every element made, every
/// attempt to write markup, every alert. Run under node.
const HARNESS: &str = r#"
const fs = require('fs');
const vm = require('vm');
const html = fs.readFileSync(process.argv[2], 'utf8');
const state = JSON.parse(fs.readFileSync(process.argv[3], 'utf8'));
const created = [], violations = [], alerts = [];
class Txt {
  constructor(t) { this.nodeType = 3; this.data = String(t); this.parentNode = null; }
  get textContent() { return this.data; }
  set textContent(v) { this.data = String(v); }
  remove() { if (this.parentNode) this.parentNode.removeChild(this); }
}
class El {
  constructor(tag) {
    this.nodeType = 1; this.tagName = String(tag).toUpperCase(); this.childNodes = []; this.attrs = {};
    this.style = { setProperty(k, v) { this[k] = v; } }; this.dataset = {}; this.parentNode = null; this.className = '';
    const self = this;
    this.classList = {
      add(...c) { for (const x of c) if (!self.className.split(/\s+/).includes(x)) self.className = (self.className + ' ' + x).trim(); },
      remove(...c) { self.className = self.className.split(/\s+/).filter(x => !c.includes(x)).join(' '); },
      contains(c) { return self.className.split(/\s+/).includes(c); },
      toggle(c, on) { const has = this.contains(c); const want = on === undefined ? !has : !!on; if (want) this.add(c); else this.remove(c); return want; },
    };
  }
  get children() { return this.childNodes.filter(c => c.nodeType === 1); }
  get firstChild() { return this.childNodes[0] || null; }
  get lastChild() { return this.childNodes[this.childNodes.length - 1] || null; }
  get parentElement() { return this.parentNode; }
  appendChild(c) { if (c.parentNode) c.parentNode.removeChild(c); this.childNodes.push(c); c.parentNode = this; return c; }
  removeChild(c) { this.childNodes = this.childNodes.filter(x => x !== c); c.parentNode = null; return c; }
  insertBefore(c, ref) {
    if (c.parentNode) c.parentNode.removeChild(c);
    const i = ref ? this.childNodes.indexOf(ref) : -1;
    if (i < 0) this.childNodes.push(c); else this.childNodes.splice(i, 0, c);
    c.parentNode = this; return c;
  }
  append(...xs) { for (const x of xs) this.appendChild(typeof x === 'string' ? new Txt(x) : x); }
  prepend(...xs) { for (const x of xs.reverse()) this.insertBefore(typeof x === 'string' ? new Txt(x) : x, this.childNodes[0]); }
  replaceChildren(...xs) { for (const c of this.childNodes) c.parentNode = null; this.childNodes = []; this.append(...xs); }
  remove() { if (this.parentNode) this.parentNode.removeChild(this); }
  get textContent() { return this.childNodes.map(c => c.textContent).join(''); }
  set textContent(v) { this.replaceChildren(); if (v !== null && v !== undefined && String(v) !== '') this.appendChild(new Txt(v)); }
  get innerText() { return this.textContent; }
  set innerText(v) { this.textContent = v; }
  set innerHTML(v) { violations.push('innerHTML'); }
  set outerHTML(v) { violations.push('outerHTML'); }
  insertAdjacentHTML() { violations.push('insertAdjacentHTML'); }
  setAttribute(k, v) { this.attrs[k] = String(v); if (k === 'id') this.id = String(v); if (k === 'class') this.className = String(v); }
  getAttribute(k) { return k in this.attrs ? this.attrs[k] : null; }
  hasAttribute(k) { return k in this.attrs; }
  removeAttribute(k) { delete this.attrs[k]; }
  addEventListener() {} removeEventListener() {} focus() {} blur() {} scrollIntoView() {} click() {}
  contains(n) { for (let x = n; x; x = x.parentNode) if (x === this) return true; return false; }
}
function walk(n, f) { if (n.nodeType !== 1) return; f(n); for (const c of n.childNodes) walk(c, f); }
const body = new El('body'), head = new El('head'), root = new El('html');
root.appendChild(head); root.appendChild(body);
// The page's own static elements, by id: the script draws under #app.
for (const m of html.replace(/<script[\s\S]*?<\/script>/gi, '').matchAll(/<([a-z0-9]+)[^>]*\sid="([^"]+)"/gi)) {
  const e = new El(m[1]); e.id = m[2]; e.attrs.id = m[2]; body.appendChild(e);
}
const document = {
  body, head, documentElement: root, readyState: 'complete', title: '', hidden: false, visibilityState: 'visible',
  createElement(tag) { created.push(String(tag).toLowerCase()); return new El(tag); },
  createElementNS(ns, tag) { created.push(String(tag).toLowerCase()); return new El(tag); },
  createTextNode(t) { return new Txt(t); },
  createDocumentFragment() { return new El('#fragment'); },
  getElementById(id) { let hit = null; walk(root, e => { if (!hit && (e.id === id || e.attrs.id === id)) hit = e; }); return hit; },
  write() { violations.push('document.write'); },
  addEventListener() {}, removeEventListener() {},
};
const never = new Promise(() => {});
const window = {
  document, location: { search: '?t=test-token', origin: 'http://127.0.0.1:1', href: 'http://127.0.0.1:1/?t=test-token', host: '127.0.0.1:1', pathname: '/' },
  addEventListener() {}, removeEventListener() {},
  setTimeout() { return 0; }, clearTimeout() {}, setInterval() { return 0; }, clearInterval() {},
  requestAnimationFrame() { return 0; },
  fetch() { return never; },
  alert(x) { alerts.push(String(x)); },
  confirm() { return false; },
  matchMedia() { return { matches: false, addEventListener() {}, addListener() {} }; },
  console, JSON, Math, Date, Promise, URLSearchParams, TextDecoder, TextEncoder, AbortController,
  history: { replaceState() {} }, navigator: { clipboard: { writeText() { return never; } } },
};
window.window = window; window.self = window; window.globalThis = window;
const scripts = [...html.matchAll(/<script([^>]*)>([\s\S]*?)<\/script>/gi)];
if (!scripts.length) { console.log(JSON.stringify({ error: 'the page has no script' })); process.exit(0); }
const ctx = vm.createContext(window);
for (const s of scripts) {
  if (/\ssrc\s*=/.test(s[1])) { violations.push('script src'); continue; }
  vm.runInContext(s[2], ctx);
}
if (!window.hexaPanel || typeof window.hexaPanel.render !== 'function') {
  console.log(JSON.stringify({ error: 'the page script does not set window.hexaPanel.render' })); process.exit(0);
}
window.hexaPanel.render(state);
const app = document.getElementById('app');
if (!app) { console.log(JSON.stringify({ error: 'the page has no #app' })); process.exit(0); }
const els = [];
const kebab = k => k.replace(/[A-Z]/g, c => '-' + c.toLowerCase());
walk(root, e => {
  const data = {};
  for (const [k, v] of Object.entries(e.attrs)) if (k.startsWith('data-')) data[k.slice(5)] = v;
  for (const [k, v] of Object.entries(e.dataset)) data[kebab(k)] = String(v);
  const buttons = [];
  walk(e, b => { if (b !== e && b.tagName === 'BUTTON') buttons.push(b.textContent); });
  els.push({ tag: e.tagName.toLowerCase(), cls: e.className, data, text: e.textContent, buttons,
             own: e.childNodes.filter(c => c.nodeType === 3).map(c => c.data).join('') });
});
console.log(JSON.stringify({ els, created, violations, alerts, text: app.textContent }));
"#;

/// What the page draws for `state`: every element under the document, in order.
fn draw(html: &str, state: &Value) -> Value {
    let t = tempfile::tempdir().unwrap();
    fs::write(t.path().join("harness.js"), HARNESS).unwrap();
    fs::write(t.path().join("page.html"), html).unwrap();
    fs::write(
        t.path().join("state.json"),
        serde_json::to_string(state).unwrap(),
    )
    .unwrap();
    let o = Command::new("node")
        .arg(t.path().join("harness.js"))
        .arg(t.path().join("page.html"))
        .arg(t.path().join("state.json"))
        .output()
        .expect("node is needed to draw the page without a browser (CI installs it)");
    assert!(
        o.status.success(),
        "the page script ran: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    let v: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| {
        panic!(
            "the harness prints JSON ({e}): {}",
            String::from_utf8_lossy(&o.stdout)
        )
    });
    assert!(v["error"].is_null(), "{}", v["error"]);
    v
}

fn els<'a>(drawn: &'a Value) -> &'a Vec<Value> {
    arr(&drawn["els"], "els")
}

fn with_data<'a>(drawn: &'a Value, key: &str) -> Vec<&'a Value> {
    els(drawn)
        .iter()
        .filter(|e| e["data"][key].is_string())
        .collect()
}

/// The page and a state, from a server in this process over a fixture.
async fn page_and_state(f: PanelFacts) -> (String, Value) {
    let (_t, dir) = project_dir();
    let h = start(deps(
        &dir,
        Fixture::of(f),
        Arc::new(FakeClock(AtomicU64::new(0))),
    ))
    .await
    .expect("the server starts");
    let (port, token) = (h.port, h.token.clone());
    let out = blocking(move || {
        let origin = format!("http://127.0.0.1:{port}");
        let page = http(port, "GET", &format!("/?t={token}"), &[], "");
        assert_eq!(page.status, 200, "the page: {}", page.head);
        let st = http(
            port,
            "GET",
            &format!("/state?t={token}"),
            &[("Origin", origin)],
            "",
        );
        assert_eq!(st.status, 200, "the state: {}", st.body);
        (
            page.body,
            serde_json::from_str::<Value>(&st.body).expect("the state is JSON"),
        )
    })
    .await;
    h.stop();
    out
}

// ── S01 ──────────────────────────────────────────────────────────────────────

/// S01: `hexa panel serve` binds 127.0.0.1 on a free port and prints the URL
/// with a random token.
#[test]
fn s01_serve_binds_loopback_on_a_free_port_and_prints_the_url_with_a_random_token() {
    let a = Sandbox::new(None);
    let b = Sandbox::new(None);
    let sa = a.serve();
    let sb = b.serve();
    assert!(
        sa.url.starts_with("http://127.0.0.1:"),
        "the URL is on 127.0.0.1: {}",
        sa.url
    );
    assert_ne!(sa.port, 0);
    assert_ne!(sa.port, sb.port, "each server takes a free port of its own");
    assert!(
        sa.token.len() >= 32,
        "the token is long enough to be unguessable: {}",
        sa.token
    );
    assert!(
        sa.token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "the token is URL-safe: {}",
        sa.token
    );
    assert_ne!(
        sa.token, sb.token,
        "the token is random: two servers never share one"
    );
    let r = http(sa.port, "GET", &sa.path("/"), &[], "");
    assert_eq!(r.status, 200, "the printed URL serves the page: {}", r.head);
    assert!(
        r.head.to_lowercase().contains("text/html"),
        "the page is HTML: {}",
        r.head
    );
    assert!(
        r.body.to_lowercase().contains("<!doctype html"),
        "the page is an HTML document"
    );
}

// ── S02 ──────────────────────────────────────────────────────────────────────

/// S02: a second `hexa panel serve` while one runs exits with an error that
/// says the server is already running.
#[test]
fn s02_a_second_serve_is_refused_while_one_runs() {
    let sb = Sandbox::new(None);
    let first = sb.serve();
    let o = sb
        .cmd(&["panel", "serve"])
        .output()
        .expect("the second serve");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(
        !o.status.success(),
        "the second serve exits with an error: {said}"
    );
    assert!(
        said.to_lowercase().contains("already running"),
        "it says the server is already running: {said}"
    );
    assert!(
        said.contains(&first.origin()),
        "it names the one that runs: {said}"
    );
    assert_eq!(
        http(first.port, "GET", &first.path("/"), &[], "").status,
        200,
        "the first still serves"
    );
    assert_eq!(sb.records().len(), 1, "one server is on record");
}

// ── S03 ──────────────────────────────────────────────────────────────────────

/// S03: the page reads its `PanelState` and draws the Road: header, needs,
/// release gauge, lanes, loop and running work.
#[tokio::test(flavor = "multi_thread")]
async fn s03_the_page_draws_the_road_from_its_panel_state() {
    let mut f = facts();
    f.status = Ok({
        let mut s = status(
            "ADR-0000000001",
            &[
                step(1, "Write the parser", "done", None),
                step(2, "Wire the verb", "doing", None),
            ],
            json!({"adr": "ADR-0000000001", "kind": "verify", "text": "run the gate", "command": "hexa spec verify ADR-0000000001"}),
        );
        s["runs"] = json!([{"verb": "harden", "target": "src/parser.rs", "age_secs": 30}]);
        s
    });
    let (html, state) = page_and_state(f).await;
    for key in [
        "header", "needs", "release", "lanes", "loop", "running", "activity",
    ] {
        assert!(!state[key].is_null(), "the PanelState has `{key}`: {state}");
    }
    let d = draw(&html, &state);
    let sections: Vec<&str> = with_data(&d, "section")
        .iter()
        .map(|e| e["data"]["section"].as_str().unwrap())
        .collect();
    let at = |name: &str| {
        sections
            .iter()
            .position(|s| *s == name)
            .unwrap_or_else(|| panic!("the page draws a `{name}` section; it drew {sections:?}"))
    };
    assert!(at("header") < at("needs"), "header first: {sections:?}");
    assert!(
        at("needs") < at("release"),
        "needs above the release gauge: {sections:?}"
    );
    assert!(at("release") < at("lanes"), "then the lanes: {sections:?}");
    at("loop");
    at("running");
    let text = d["text"].as_str().unwrap();
    assert!(
        text.contains("Push main to the remote?"),
        "the ask is a card: {text}"
    );
    assert!(
        text.contains("26.12.3"),
        "the header shows the version: {text}"
    );
    // The gauge: one segment per ADR of the release.
    let segs: Vec<&str> = with_data(&d, "segment")
        .iter()
        .map(|e| e["data"]["segment"].as_str().unwrap())
        .collect();
    for adr in ["ADR-0000000001", "ADR-0000000002", "ADR-0000000009"] {
        assert_eq!(
            segs.iter().filter(|s| **s == adr).count(),
            1,
            "one segment for {adr}: {segs:?}"
        );
    }
    // A lane per open ADR, each with its five steps.
    for adr in ["ADR-0000000001", "ADR-0000000002"] {
        let lanes = with_data(&d, "lane")
            .into_iter()
            .filter(|e| e["data"]["lane"] == adr)
            .count();
        assert_eq!(lanes, 1, "one lane for {adr}");
    }
    let lane1 = with_data(&d, "lane")
        .into_iter()
        .find(|e| e["data"]["lane"] == "ADR-0000000001")
        .unwrap();
    let lane_text = lane1["text"].as_str().unwrap();
    assert!(
        lane_text.contains("The first decision"),
        "the lane names its ADR: {lane_text}"
    );
    assert!(
        lane_text.contains("Wire the verb"),
        "the lane shows its checklist: {lane_text}"
    );
    let steps: Vec<&Value> = with_data(&d, "step");
    assert_eq!(steps.len() % 5, 0, "five steps a lane");
    assert!(
        steps.len() >= 10,
        "two lanes, five steps each: {}",
        steps.len()
    );
    let running = with_data(&d, "section")
        .into_iter()
        .find(|e| e["data"]["section"] == "running")
        .unwrap();
    assert!(
        running["text"].as_str().unwrap().contains("harden"),
        "running work is shown: {}",
        running["text"]
    );
}

// ── S04 ──────────────────────────────────────────────────────────────────────

/// S04: a source that cannot be read is marked unavailable and the page says
/// so by name; it is never drawn as an empty, healthy section.
#[tokio::test(flavor = "multi_thread")]
async fn s04_a_source_that_cannot_be_read_is_unavailable_not_empty() {
    let mut f = facts();
    f.release = Err("exit 1: no release record".to_string());
    f.asks = Err("its JSON does not parse: expected value at line 1 column 1".to_string());
    let state = to_json(&build_state(&f));
    let rel = &state["release"];
    assert!(
        rel["value"].is_null(),
        "an unread release has no value to draw: {rel}"
    );
    let gaps = arr(&rel["unavailable"], "release.unavailable");
    assert_eq!(
        gaps.len(),
        1,
        "the release names its one unread source: {rel}"
    );
    assert!(
        gaps[0]["source"]
            .as_str()
            .unwrap()
            .contains("hexa release status"),
        "by name: {}",
        gaps[0]
    );
    assert!(
        gaps[0]["why"]
            .as_str()
            .unwrap()
            .contains("no release record"),
        "with the reason: {}",
        gaps[0]
    );
    let needs = &state["needs"];
    assert!(
        arr(&needs["unavailable"], "needs.unavailable")
            .iter()
            .any(|g| g["source"].as_str().unwrap().contains("hexa ask list")),
        "the needs say the asks were not read: {needs}"
    );
    // What was read is still shown: the spec to accept comes from another source.
    assert!(
        arr(&needs["value"], "needs.value")
            .iter()
            .any(|n| n["accepts"]["id"] == "ADR-0000000002"),
        "the rest of the needs stand: {needs}"
    );
    // A healthy read marks nothing.
    let healthy = to_json(&build_state(&facts()));
    for key in ["needs", "release", "lanes", "loop", "running"] {
        assert!(
            arr(&healthy[key]["unavailable"], key).is_empty(),
            "`{key}` is available when every source was read: {}",
            healthy[key]
        );
    }

    let (html, served) = page_and_state(f).await;
    let d = draw(&html, &served);
    let notices = with_data(&d, "unavailable");
    let named = |what: &str| {
        notices
            .iter()
            .any(|e| e["text"].as_str().unwrap().contains(what))
    };
    assert!(
        named("hexa release status"),
        "the page names the unread release source: {:?}",
        notices.iter().map(|e| &e["text"]).collect::<Vec<_>>()
    );
    assert!(named("hexa ask list"), "and the unread asks");
    let section = with_data(&d, "section")
        .into_iter()
        .find(|e| e["data"]["section"] == "release")
        .expect("the release section is still drawn");
    let said = section["text"].as_str().unwrap().to_lowercase();
    assert!(
        said.contains("unavailable"),
        "the release section says it is unavailable: {said}"
    );
    assert!(
        with_data(&d, "segment").is_empty(),
        "no gauge is drawn for a release that was not read"
    );
    assert!(
        !said.contains("no release is open"),
        "it does not claim there is no release: {said}"
    );
}

// ── S05, S06 ─────────────────────────────────────────────────────────────────

/// S05: with the page connected, the server pushes a new `PanelState` when
/// `.hexa/` or `docs/` changes, and when the interval elapses.
#[tokio::test(flavor = "multi_thread")]
async fn s05_a_connected_page_is_pushed_a_new_state_on_a_change_and_on_the_interval() {
    // On a change: the interval is far too long to explain the push.
    let (_t, dir) = project_dir();
    let src = Fixture::of(facts());
    let mut d = deps(&dir, src.clone(), Arc::new(FakeClock(AtomicU64::new(0))));
    d.refresh = Duration::from_secs(600);
    let h = start(d).await.expect("the server starts");
    let (port, token) = (h.port, h.token.clone());
    let (src2, dir2) = (src.clone(), dir.clone());
    blocking(move || {
        let mut stream = Stream::open(port, &token);
        let first = stream
            .next(Duration::from_secs(10))
            .expect("a page that connects is sent the state");
        assert!(
            arr(part(&first, "needs"), "needs")
                .iter()
                .any(|n| n["ask"] == "push-main"),
            "it is the PanelState: {first}"
        );
        assert!(
            stream.next(Duration::from_millis(700)).is_none(),
            "nothing is pushed while nothing changes"
        );
        for (rel, id) in [
            (".hexa/asks.jsonl", "docs-change-1"),
            ("docs/adrs/ADR-0000000007-new.md", "docs-change-2"),
        ] {
            {
                let mut f = src2.facts.lock().unwrap();
                f.asks = Ok(json!([ask(
                    id,
                    "A new question?",
                    &[("Yes", ""), ("No", "")]
                )]));
            }
            fs::write(dir2.join(rel), "changed\n").unwrap();
            let pushed = stream
                .next(Duration::from_secs(10))
                .unwrap_or_else(|| panic!("a change to {rel} pushes a new state"));
            assert!(
                arr(part(&pushed, "needs"), "needs")
                    .iter()
                    .any(|n| n["ask"] == id),
                "the pushed state is the new one, after {rel}: {pushed}"
            );
        }
    })
    .await;
    h.stop();

    // On the interval: nothing on disk changes.
    let (_t, dir) = project_dir();
    let src = Fixture::of(facts());
    let mut d = deps(&dir, src.clone(), Arc::new(FakeClock(AtomicU64::new(0))));
    d.refresh = Duration::from_millis(200);
    let h = start(d).await.expect("the server starts");
    let (port, token) = (h.port, h.token.clone());
    blocking(move || {
        let mut stream = Stream::open(port, &token);
        stream
            .next(Duration::from_secs(10))
            .expect("the first state");
        {
            let mut f = src.facts.lock().unwrap();
            f.asks = Ok(json!([ask(
                "on-the-interval",
                "Later?",
                &[("Yes", ""), ("No", "")]
            )]));
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let pushed = stream
                .next(deadline.saturating_duration_since(Instant::now()))
                .expect("the interval pushes a state with nothing changed on disk");
            if arr(part(&pushed, "needs"), "needs")
                .iter()
                .any(|n| n["ask"] == "on-the-interval")
            {
                break;
            }
        }
    })
    .await;
    h.stop();
}

/// S06: with no page connected, a change or the interval pushes nothing: the
/// sources are not even read.
#[tokio::test(flavor = "multi_thread")]
async fn s06_nothing_is_pushed_or_read_while_no_page_is_connected() {
    let (_t, dir) = project_dir();
    let src = Fixture::of(facts());
    let mut d = deps(&dir, src.clone(), Arc::new(FakeClock(AtomicU64::new(0))));
    d.refresh = Duration::from_millis(100);
    let h = start(d).await.expect("the server starts");
    let (port, token) = (h.port, h.token.clone());

    // Never connected.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let before = src.reads();
    fs::write(dir.join(".hexa/asks.jsonl"), "changed\n").unwrap();
    fs::write(dir.join("docs/adrs/ADR-0000000007-new.md"), "changed\n").unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(
        src.reads(),
        before,
        "twelve intervals and two changes with no page: nothing was read to push"
    );

    // Connected, then gone.
    let src2 = src.clone();
    blocking(move || {
        let mut stream = Stream::open(port, &token);
        stream
            .next(Duration::from_secs(10))
            .expect("the first state");
        stream
            .next(Duration::from_secs(10))
            .expect("a connected page is pushed to");
        assert!(
            src2.reads() > before,
            "a connected page makes the server read"
        );
    })
    .await; // the stream is dropped: the page is closed
    tokio::time::sleep(Duration::from_millis(600)).await;
    let settled = src.reads();
    fs::write(dir.join(".hexa/asks.jsonl"), "changed again\n").unwrap();
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(
        src.reads(),
        settled,
        "once the page is gone the server stops reading and pushing"
    );
    h.stop();
}

// ── S07, S08 ─────────────────────────────────────────────────────────────────

fn accept_body() -> String {
    json!({"action": "accept_spec", "adr": the_id()}).to_string()
}

fn accept_needs(state: &Value) -> usize {
    arr(part(state, "needs"), "needs")
        .iter()
        .filter(|n| n["accepts"]["kind"] == "spec" && n["accepts"]["id"] == the_id().as_str())
        .count()
}

/// S07: with a spec pending and the person named, `POST /act` with
/// `accept_spec` accepts it as that person, and the state no longer asks.
#[test]
fn s07_accept_spec_accepts_as_the_named_person_and_the_state_moves_on() {
    let sb = Sandbox::new(Some("Test Person"));
    let s = sb.serve();
    assert_eq!(
        accept_needs(&s.state()),
        1,
        "the pending spec is a need: {}",
        s.state()["needs"]
    );
    let r = s.as_page("POST", "/act", &accept_body());
    assert_eq!(r.status, 200, "accepted: {}", r.body);
    let j: Value = serde_json::from_str(&r.body).expect("the answer is JSON");
    assert_eq!(j["ok"], true, "{j}");
    assert!(
        j["text"].as_str().unwrap().contains("Test Person"),
        "it says who accepted: {j}"
    );
    assert_eq!(
        sb.spec()["accepted"]["by"],
        "Test Person",
        "the spec records the person: {}",
        sb.spec()["accepted"]
    );
    assert_eq!(
        accept_needs(&j["state"]),
        0,
        "the answer carries the updated state: {}",
        j["state"]["needs"]
    );
    assert_eq!(
        accept_needs(&s.state()),
        0,
        "the page's next state no longer asks"
    );
}

/// S08: with no person named, `accept_spec` is refused with an error and the
/// spec stays unaccepted.
#[test]
fn s08_accept_spec_is_refused_when_no_person_is_named() {
    let sb = Sandbox::new(None);
    let s = sb.serve();
    let before = sb.commits();
    let r = s.as_page("POST", "/act", &accept_body());
    assert!(
        r.status >= 400 && r.status != 403 && r.status < 500,
        "refused, and not for the token: {} {}",
        r.status,
        r.body
    );
    let j: Value = serde_json::from_str(&r.body).expect("the refusal is JSON");
    assert_eq!(j["ok"], false, "{j}");
    assert!(
        j["text"].as_str().unwrap().contains("hexa.person"),
        "it says how to name the person: {j}"
    );
    assert!(!sb.spec_is_accepted(), "nothing was accepted");
    assert_eq!(sb.commits(), before, "nothing was committed");
}

// ── S09, S10, S14, S22 ───────────────────────────────────────────────────────

/// S09: any route requested without the token answers 403 and runs nothing.
#[test]
fn s09_a_request_without_the_token_is_refused_and_runs_nothing() {
    let sb = Sandbox::new(Some("Test Person"));
    let s = sb.serve();
    let origin = [("Origin", s.origin())];
    for (method, route) in [
        ("GET", "/"),
        ("GET", "/state"),
        ("GET", "/events"),
        ("POST", "/act"),
        ("GET", "/anything-else"),
    ] {
        let body = if method == "POST" {
            accept_body()
        } else {
            String::new()
        };
        assert_eq!(
            status_only(s.port, method, route, &origin, &body),
            403,
            "{method} {route} without the token"
        );
        assert_eq!(
            status_only(s.port, method, &format!("{route}?t="), &origin, &body),
            403,
            "{method} {route} with an empty token"
        );
        assert_eq!(
            status_only(
                s.port,
                method,
                &format!("{route}?t={}x", s.token),
                &origin,
                &body
            ),
            403,
            "{method} {route} with a wrong token"
        );
    }
    assert!(!sb.spec_is_accepted(), "the refused POST /act ran nothing");
}

/// S10: `POST /act` with a valid token and a foreign Origin answers 403.
#[test]
fn s10_a_foreign_origin_is_refused_even_with_the_token() {
    let sb = Sandbox::new(Some("Test Person"));
    let s = sb.serve();
    for origin in [
        "https://example.com",
        "http://evil.example",
        "http://127.0.0.1.evil.example",
        &format!("http://evil.example:{}", s.port),
        "null",
    ] {
        let r = http(
            s.port,
            "POST",
            &s.path("/act"),
            &[("Origin", origin.to_string())],
            &accept_body(),
        );
        assert_eq!(r.status, 403, "POST /act from {origin}: {}", r.body);
    }
    assert!(!sb.spec_is_accepted(), "nothing ran");
}

/// S14: with the token and the page's own Origin the state is served, 200,
/// and the server listens on 127.0.0.1 only.
#[test]
fn s14_the_token_and_the_pages_own_origin_are_served_on_loopback_only() {
    let sb = Sandbox::new(None);
    let s = sb.serve();
    let r = s.as_page("GET", "/state", "");
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(
        r.head.to_lowercase().contains("application/json"),
        "the state is JSON: {}",
        r.head
    );
    let state: Value = serde_json::from_str(&r.body).expect("the PanelState");
    for key in [
        "header", "needs", "release", "lanes", "loop", "running", "activity",
    ] {
        assert!(!state[key].is_null(), "the PanelState has `{key}`");
    }
    assert!(
        s.url.starts_with("http://127.0.0.1:"),
        "it says it listens on 127.0.0.1: {}",
        s.url
    );
    // This machine's address on its network, if it has one: nothing answers there.
    let outward = UdpSocket::bind("0.0.0.0:0")
        .ok()
        .and_then(|u| {
            u.connect("192.0.2.1:9")
                .ok()
                .and_then(|_| u.local_addr().ok())
        })
        .map(|a| a.ip())
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified());
    if let Some(ip) = outward {
        let reached = TcpStream::connect_timeout(
            &std::net::SocketAddr::new(ip, s.port),
            Duration::from_secs(2),
        );
        assert!(
            reached.is_err(),
            "the server answers on {ip}: it must listen on 127.0.0.1 only"
        );
    }
    // Bound to every interface, the port could not be taken on another address.
    #[cfg(target_os = "linux")]
    {
        let other = TcpListener::bind(("127.0.0.2", s.port));
        assert!(
            other.is_ok(),
            "127.0.0.2:{} is free, so the server is bound to 127.0.0.1 alone: {:?}",
            s.port,
            other.err()
        );
    }
}

/// S22: over every route, method, token and Origin, a request is served only
/// with the right token and the page's own Origin (or none, on a GET of the
/// page itself); every other combination is 403 and runs nothing.
#[test]
fn s22_only_the_right_token_with_the_pages_own_origin_is_served() {
    let sb = Sandbox::new(Some("Test Person"));
    let s = sb.serve();
    let before = sb.commits();
    let same = s.origin();
    let tokens = [
        None,
        // A last character that always differs: a token ending in 0 made this equal the right token.
        Some(format!("{}{}", &s.token[..s.token.len() - 1], if s.token.ends_with('0') { '1' } else { '0' })),
        Some(String::new()),
        Some(s.token.clone()),
    ];
    let origins = [
        None,
        Some("https://example.com".to_string()),
        Some(format!("http://example.com:{}", s.port)),
        Some(same.clone()),
    ];
    let mut served = 0;
    let mut refused = 0;
    for route in ["/", "/state", "/events", "/act", "/not-a-route"] {
        for method in ["GET", "POST", "PUT", "DELETE"] {
            for token in &tokens {
                for origin in &origins {
                    let right_token = token.as_deref() == Some(s.token.as_str());
                    let own_origin = origin.as_deref() == Some(same.as_str());
                    let page_get = method == "GET" && route == "/" && origin.is_none();
                    let expect_served = right_token && (own_origin || page_get);
                    let path = match token {
                        Some(t) => format!("{route}?t={t}"),
                        None => route.to_string(),
                    };
                    let headers: Vec<(&str, String)> =
                        origin.iter().map(|o| ("Origin", o.clone())).collect();
                    // A refused request asks for something real, so that running it would show.
                    let body = if method == "GET" {
                        String::new()
                    } else if expect_served {
                        json!({"action": "not-an-action"}).to_string()
                    } else {
                        accept_body()
                    };
                    let got = status_only(s.port, method, &path, &headers, &body);
                    let what = format!("{method} {route} token={token:?} origin={origin:?}");
                    if expect_served {
                        assert_ne!(got, 403, "{what} is the page's own request");
                        served += 1;
                    } else {
                        assert_eq!(got, 403, "{what}");
                        refused += 1;
                    }
                }
            }
        }
    }
    assert!(
        served >= 20 && refused >= 290,
        "the whole grid ran: {served} served, {refused} refused"
    );
    assert_eq!(
        status_only(
            s.port,
            "GET",
            &s.path("/state"),
            &[("Origin", same.clone())],
            ""
        ),
        200,
        "the page's state request is served"
    );
    assert_eq!(
        status_only(s.port, "GET", &s.path("/"), &[], ""),
        200,
        "the page itself is served to a browser's first GET"
    );
    assert!(!sb.spec_is_accepted(), "no refused request ran its action");
    assert_eq!(sb.commits(), before, "nothing was committed");
}

// ── S11, S12 ─────────────────────────────────────────────────────────────────

/// A `$BROWSER` that writes down what it was asked to open.
fn fake_browser(sb: &Sandbox) -> (PathBuf, PathBuf) {
    let marker = sb.home.join("browser-opened");
    let script = sb.home.join("browser.sh");
    fs::write(
        &script,
        format!("#!/bin/sh\necho \"$1\" >> '{}'\n", marker.display()),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    (script, marker)
}

fn kill_recorded(sb: &Sandbox) {
    for r in sb.records() {
        if let Some(pid) = r["pid"].as_u64() {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
    }
}

/// S11: what the pane's "Open in browser" button runs, `hexa panel open`,
/// starts the server and opens its URL in the browser.
#[test]
fn s11_panel_open_starts_the_server_and_opens_the_url_in_the_browser() {
    let sb = Sandbox::new(None);
    let (browser, marker) = fake_browser(&sb);
    assert!(sb.records().is_empty(), "no server runs yet");
    let o = sb
        .cmd(&["panel", "open"])
        .env("BROWSER", &browser)
        .output()
        .expect("hexa panel open");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert!(o.status.success(), "hexa panel open: {said}");
        let opened = fs::read_to_string(&marker)
            .unwrap_or_else(|_| panic!("the browser was opened: {said}"));
        let url = opened.lines().next().unwrap().trim().to_string();
        let (port, token) = url_parts(&url);
        assert!(said.contains(&url), "it prints the URL it opened: {said}");
        assert_eq!(
            http(port, "GET", &format!("/?t={token}"), &[], "").status,
            200,
            "the server it started serves the page at {url}"
        );
        assert_eq!(sb.records().len(), 1, "one server is on record");
        // Pressed again: the same server, opened again.
        let again = sb
            .cmd(&["panel", "open"])
            .env("BROWSER", &browser)
            .output()
            .expect("hexa panel open, again");
        assert!(again.status.success());
        let opened = fs::read_to_string(&marker).unwrap();
        let urls: Vec<&str> = opened.lines().collect();
        assert_eq!(urls.len(), 2, "the browser was opened twice: {urls:?}");
        assert_eq!(
            urls[0], urls[1],
            "a running server is reused, not started twice"
        );
        assert_eq!(sb.records().len(), 1);
    }));
    kill_recorded(&sb);
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}

/// S12: when the server cannot bind its port, `hexa panel open` fails with
/// the reason and opens no browser.
#[test]
fn s12_panel_open_reports_a_server_that_cannot_start_and_opens_nothing() {
    let sb = Sandbox::new(None);
    let (browser, marker) = fake_browser(&sb);
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let o = sb
        .cmd(&["panel", "open", "--port", &port])
        .env("BROWSER", &browser)
        .output()
        .expect("hexa panel open");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    kill_recorded(&sb);
    assert!(!o.status.success(), "it fails: {said}");
    assert!(
        said.contains(&port),
        "the error names the port it could not bind: {said}"
    );
    assert!(
        !marker.exists(),
        "no browser is opened for a server that did not start"
    );
    assert!(
        !said.contains("?t="),
        "it prints no URL to a server that is not there: {said}"
    );
}

// ── S13 ──────────────────────────────────────────────────────────────────────

/// S13: CLAUDE.md says hexa has no dashboard any verb depends on, and names
/// the page as opt-in.
#[test]
fn s13_claude_md_says_no_dashboard_any_verb_depends_on_and_names_the_page_as_opt_in() {
    let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../CLAUDE.md"))
        .expect("CLAUDE.md at the repository root");
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        flat.contains("no dashboard any verb depends on"),
        "CLAUDE.md says \"no dashboard any verb depends on\""
    );
    assert!(
        !flat.contains("no database, no dashboard, and no network peer"),
        "the old wording, a flat \"no dashboard\", is gone"
    );
    let names_it = flat
        .split(". ")
        .any(|s| s.contains("hexa panel serve") && s.contains("opt-in"));
    assert!(
        names_it,
        "CLAUDE.md names the page (`hexa panel serve`) as opt-in, in one sentence"
    );
}

// ── S15 ──────────────────────────────────────────────────────────────────────

/// S15: an ask whose question holds markup is drawn as those characters: no
/// element is made from it and no script runs.
#[tokio::test(flavor = "multi_thread")]
async fn s15_text_from_hexa_is_drawn_as_text_never_as_markup() {
    let evil = "<img src=x onerror=alert(1)>";
    let mut f = facts();
    f.asks = Ok(json!([ask(
        "evil",
        evil,
        &[
            ("<b onclick=alert(2)>Yes</b>", "<script>alert(3)</script>"),
            ("No", "")
        ]
    )]));
    f.finish = Ok(finish(&[(
        "draft",
        "<iframe src=javascript:alert(4)>",
        "<svg onload=alert(5)>",
    )]));
    f.board = Ok(board(&[
        (
            "ADR-0000000001",
            "<img src=x onerror=alert(6)>",
            "building",
            "accepted",
        ),
        (
            "ADR-0000000002",
            "The second decision",
            "accepted",
            "accepted",
        ),
    ]));
    let (html, state) = page_and_state(f).await;
    let d = draw(&html, &state);
    assert!(
        els(&d).iter().any(|e| e["own"] == evil),
        "the question shows as its own characters"
    );
    assert!(
        d["text"]
            .as_str()
            .unwrap()
            .contains("<b onclick=alert(2)>Yes</b>"),
        "so does an option's label"
    );
    let created: Vec<&str> = arr(&d["created"], "created")
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    for tag in ["img", "script", "iframe", "svg", "b"] {
        assert!(
            !created.contains(&tag),
            "no <{tag}> element is made from hexa's text: {created:?}"
        );
    }
    assert!(
        arr(&d["violations"], "violations").is_empty(),
        "the page writes no markup: {}",
        d["violations"]
    );
    assert!(
        arr(&d["alerts"], "alerts").is_empty(),
        "no script ran: {}",
        d["alerts"]
    );
    // And the page itself: no markup sink, nothing fetched from elsewhere.
    let script = html.to_lowercase();
    for sink in [
        "innerhtml",
        "outerhtml",
        "insertadjacenthtml",
        "document.write",
        "eval(",
        "new function",
    ] {
        assert!(!script.contains(sink), "the page never uses {sink}");
    }
    for outside in [
        "<script src",
        "<link",
        "@import",
        "url(",
        "https://",
        "http://",
    ] {
        assert!(
            !script.contains(outside),
            "the page loads nothing from outside itself: found {outside}"
        );
    }
}

// ── S16 ──────────────────────────────────────────────────────────────────────

/// S16: an action outside the allow-list answers 400 naming the allow-list,
/// and runs nothing.
#[test]
fn s16_an_action_outside_the_allow_list_is_refused_naming_the_list() {
    let sb = Sandbox::new(Some("Test Person"));
    let s = sb.serve();
    let marker = sb.home.join("ran");
    let touch = format!("touch {}", marker.display());
    let bodies = [
        json!({"action": "shell", "command": touch}).to_string(),
        json!({"action": "run", "command": "hexa plan drafts clear"}).to_string(),
        json!({"action": "read", "command": touch}).to_string(),
        json!({"action": "read", "command": "hexa plan drafts clear"}).to_string(),
        json!({"action": "read", "command": format!("hexa status; {touch}")}).to_string(),
        json!({"action": "read", "command": "hexa spec accept ADR-0000000001 --by someone"})
            .to_string(),
        json!({"action": "read", "command": "hexa loop gate true"}).to_string(),
        json!({"command": touch}).to_string(),
        "not json".to_string(),
    ];
    for body in &bodies {
        let r = s.as_page("POST", "/act", body);
        assert_eq!(r.status, 400, "{body} is not on the allow-list: {}", r.body);
        let j: Value = serde_json::from_str(&r.body)
            .unwrap_or_else(|e| panic!("the refusal is JSON ({e}): {}", r.body));
        assert_eq!(j["ok"], false);
        let text = j["text"].as_str().unwrap();
        for allowed in [
            "accept_spec",
            "accept_adr",
            "answer",
            "task_done",
            "stage_done",
            "read",
        ] {
            assert!(
                text.contains(allowed),
                "the refusal names the allow-list ({allowed}): {text}"
            );
        }
    }
    assert!(!marker.exists(), "nothing ran");
    assert!(!sb.spec_is_accepted());
    // A read-only verb is on the list.
    let r = s.as_page(
        "POST",
        "/act",
        &json!({"action": "read", "command": "hexa ask list"}).to_string(),
    );
    assert_eq!(r.status, 200, "a read-only verb runs: {}", r.body);
    let j: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(j["ok"], true, "{j}");
    assert!(
        j["text"]
            .as_str()
            .unwrap()
            .contains("nothing is waiting on you"),
        "with its output: {j}"
    );
}

// ── S17 ──────────────────────────────────────────────────────────────────────

/// S17: a next step with a placeholder, and a step that closes the ADR while
/// work is not on main, have no button, and `POST /act` refuses both with
/// hexa's reason.
#[tokio::test(flavor = "multi_thread")]
async fn s17_a_placeholder_or_a_step_hexa_will_refuse_has_no_button_and_act_refuses_it() {
    let placeholder = "hexa loop gate '<test command>'";
    let mut f = facts();
    f.status = Ok(status(
        "ADR-0000000001",
        &[
            step(1, "Wire the verb", "done", None),
            step(2, "Land on main", "todo", Some("land")),
            step(3, "Close ADR-0000000001", "todo", Some("close")),
        ],
        json!({"adr": "ADR-0000000001", "kind": "gate", "text": "record the gate", "command": placeholder}),
    ));
    f.finish = Ok(finish(&[(
        "unlanded",
        "feature-x: 3 commits not on main",
        "land it: hexa dev worktree merge feature-x",
    )]));
    let built = build_state(&f);
    let state = to_json(&built);

    // The state offers neither.
    let steps = all_steps(&state);
    let close = steps
        .iter()
        .find(|s| s["n"] == 3)
        .expect("the close-out step is in the state");
    let land = steps
        .iter()
        .find(|s| s["n"] == 2)
        .expect("the land step is in the state");
    for s in [close, land] {
        assert!(
            s["act"].is_null(),
            "no action is offered for {}: {s}",
            s["title"]
        );
        assert!(
            s["blocked"].as_str().is_some_and(|b| !b.is_empty()),
            "it says why: {s}"
        );
    }
    assert!(
        close["blocked"]
            .as_str()
            .unwrap()
            .contains("hexa loop stage done"),
        "hexa's reason: a close-out step is closed by stage done: {close}"
    );
    assert!(
        land["blocked"].as_str().unwrap().contains("feature-x"),
        "hexa's reason: what is not on main: {land}"
    );
    let offered = state.to_string();
    assert!(
        !offered.contains("\"action\":\"read\",\"command\":\"hexa loop gate"),
        "the placeholder command is never an action"
    );
    assert!(
        blocked_reason(&Action::TaskDone { n: 3 }, &built).is_some(),
        "the rule refuses the close-out step"
    );
    assert!(
        blocked_reason(&Action::TaskDone { n: 2 }, &built).is_some(),
        "and the land step"
    );
    assert!(
        blocked_reason(&Action::StageDone, &built).is_some_and(|w| w.contains("not all on main")),
        "stage done waits for main"
    );
    assert!(
        blocked_reason(&Action::TaskDone { n: 1 }, &built).is_none(),
        "an ordinary step is not blocked"
    );

    // The page draws no run button for either.
    let (_t, dir) = project_dir();
    let h = start(deps(
        &dir,
        Fixture::of(f),
        Arc::new(FakeClock(AtomicU64::new(0))),
    ))
    .await
    .expect("the server starts");
    let (port, token) = (h.port, h.token.clone());
    blocking(move || {
        let origin = format!("http://127.0.0.1:{port}");
        let page = http(port, "GET", &format!("/?t={token}"), &[], "");
        let st = http(
            port,
            "GET",
            &format!("/state?t={token}"),
            &[("Origin", origin.clone())],
            "",
        );
        let d = draw(&page.body, &serde_json::from_str(&st.body).unwrap());
        let rows = with_data(&d, "row");
        let row_with = |needle: &str| {
            rows.iter()
                .copied()
                .filter(|e| e["text"].as_str().unwrap().contains(needle))
                .min_by_key(|e| e["text"].as_str().unwrap().len())
                .unwrap_or_else(|| panic!("a row shows {needle}"))
        };
        let next = row_with(placeholder);
        assert!(
            arr(&next["buttons"], "buttons").is_empty(),
            "the placeholder step has no button: {}",
            next["buttons"]
        );
        let close = row_with("Close ADR-0000000001");
        assert!(
            arr(&close["buttons"], "buttons").is_empty(),
            "the close-out step has no button: {}",
            close["buttons"]
        );
        assert!(
            close["text"]
                .as_str()
                .unwrap()
                .contains("hexa loop stage done"),
            "it shows hexa's reason: {}",
            close["text"]
        );
        let ordinary = with_data(&d, "row")
            .into_iter()
            .any(|e| !arr(&e["buttons"], "buttons").is_empty());
        assert!(
            ordinary,
            "the page does draw buttons where a step can run (the ask)"
        );

        // And the server refuses both, whoever asks.
        let act = |body: Value| {
            let r = http(
                port,
                "POST",
                &format!("/act?t={token}"),
                &[("Origin", origin.clone())],
                &body.to_string(),
            );
            let j: Value =
                serde_json::from_str(&r.body).unwrap_or_else(|e| panic!("JSON ({e}): {}", r.body));
            (r.status, j)
        };
        let (code, j) = act(json!({"action": "read", "command": placeholder}));
        assert!(
            (400..500).contains(&code) && code != 403,
            "the placeholder is refused: {code} {j}"
        );
        assert_eq!(j["ok"], false);
        assert!(
            j["text"].as_str().unwrap().contains("placeholder"),
            "with the reason: {j}"
        );
        let (code, j) = act(json!({"action": "task_done", "n": 3}));
        assert!(
            (400..500).contains(&code) && code != 403,
            "the close-out step is refused: {code} {j}"
        );
        assert_eq!(j["ok"], false);
        assert!(
            j["text"].as_str().unwrap().contains("hexa loop stage done"),
            "with hexa's reason: {j}"
        );
        let (code, j) = act(json!({"action": "stage_done"}));
        assert!(
            (400..500).contains(&code) && code != 403,
            "stage done is refused off main: {code} {j}"
        );
        assert!(
            j["text"].as_str().unwrap().contains("feature-x"),
            "with what is not on main: {j}"
        );
    })
    .await;
    h.stop();
}

// ── S18 ──────────────────────────────────────────────────────────────────────

/// S18: answering an ask from the page records the answer by the named
/// person, the ask leaves the state, and the answer says what was answered.
#[test]
fn s18_answering_an_ask_records_it_by_the_person_and_the_ask_leaves_the_state() {
    let sb = Sandbox::new(Some("Test Person"));
    let (code, out) = sb.hexa(&[
        "ask",
        "add",
        "ship-it",
        "--question",
        "Ship the release?",
        "--option",
        "Ship it=",
        "--option",
        "Hold=",
    ]);
    assert_eq!(code, 0, "{out}");
    let s = sb.serve();
    let state = s.state();
    let need = arr(part(&state, "needs"), "needs")
        .iter()
        .find(|n| n["ask"] == "ship-it")
        .cloned()
        .unwrap_or_else(|| panic!("the open ask is a need: {}", state["needs"]));
    let buttons = arr(&need["buttons"], "buttons");
    assert_eq!(buttons.len(), 2, "one button per option: {need}");
    assert_eq!(buttons[0]["label"], "Ship it");
    let r = s.as_page("POST", "/act", &buttons[0]["act"].to_string());
    assert_eq!(r.status, 200, "answered: {}", r.body);
    let j: Value = serde_json::from_str(&r.body).unwrap();
    assert_eq!(j["ok"], true, "{j}");
    assert!(
        j["text"].as_str().unwrap().contains("Ship it"),
        "the card is told what was answered: {j}"
    );
    // hexa's own record: the answer, by the person, waiting for the stop hook to hand it to Claude.
    let record = fs::read_to_string(sb.dir.join(".hexa/asks.jsonl")).expect("hexa ask's record");
    let answer = record
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|e| e["kind"] == "answer")
        .unwrap_or_else(|| panic!("an answer is recorded: {record}"));
    assert_eq!(answer["id"], "ship-it");
    assert_eq!(answer["option"], "Ship it", "the first option");
    assert_eq!(answer["by"], "Test Person", "by the named person");
    assert!(
        !record.contains("\"delivered\""),
        "it is left for the stop hook to deliver"
    );
    let after = s.state();
    assert!(
        !arr(part(&after, "needs"), "needs")
            .iter()
            .any(|n| n["ask"] == "ship-it"),
        "the ask has left the state: {}",
        after["needs"]
    );
    assert!(
        arr(&after["activity"], "activity")
            .iter()
            .any(|a| a["text"].as_str().is_some_and(|t| t.contains("Ship it"))),
        "the activity strip keeps what was answered: {}",
        after["activity"]
    );
    assert_eq!(
        sb.hexa(&["ask", "list"]).1.trim(),
        "nothing is waiting on you"
    );
    // An option the ask does not offer is not an answer.
    let (code, out) = sb.hexa(&[
        "ask",
        "add",
        "again",
        "--question",
        "Again?",
        "--option",
        "Yes=",
        "--option",
        "No=",
    ]);
    assert_eq!(code, 0, "{out}");
    let r = s.as_page(
        "POST",
        "/act",
        &json!({"action": "answer", "ask": "again", "option": "Maybe"}).to_string(),
    );
    assert!(
        r.status >= 400,
        "an option that was not offered is refused: {}",
        r.body
    );
}

// ── S19 ──────────────────────────────────────────────────────────────────────

/// S19: with no page connected for 30 minutes, by the clock port, the server
/// exits cleanly and frees its port.
#[tokio::test(flavor = "multi_thread")]
async fn s19_the_server_exits_after_thirty_minutes_with_no_page_connected() {
    const MIN: u64 = 60_000;
    let (_t, dir) = project_dir();
    let clock = Arc::new(FakeClock(AtomicU64::new(1_000_000)));
    let h = start(deps(&dir, Fixture::of(facts()), clock.clone()))
        .await
        .expect("the server starts");
    let (port, token) = (h.port, h.token.clone());
    let up = move || status_only(port, "GET", &format!("/?t={token}"), &[], "");
    assert_eq!(blocking(up.clone()).await, 200);

    // 29 minutes with nobody there: still up.
    clock.0.fetch_add(29 * MIN, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_ok(),
        "29 minutes idle: still listening"
    );

    // A connected page holds it open however long it stays.
    let token2 = h.token.clone();
    let clock2 = clock.clone();
    blocking(move || {
        let mut stream = Stream::open(port, &token2);
        stream
            .next(Duration::from_secs(10))
            .expect("the first state");
        clock2.0.fetch_add(90 * MIN, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            TcpStream::connect(("127.0.0.1", port)).is_ok(),
            "a connected page keeps the server up past 30 minutes"
        );
    })
    .await;

    // The page is gone; the 30 minutes count from then.
    tokio::time::sleep(Duration::from_millis(300)).await;
    clock.0.fetch_add(29 * MIN, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_ok(),
        "29 minutes after the page left: still listening"
    );
    clock.0.fetch_add(2 * MIN, Ordering::SeqCst);
    let ended = tokio::time::timeout(Duration::from_secs(10), h.wait())
        .await
        .expect("31 minutes after the page left, the server exits");
    assert!(ended.is_ok(), "it exits cleanly (exit 0): {ended:?}");
    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_err(),
        "nothing listens any more"
    );
    assert!(
        TcpListener::bind(("127.0.0.1", port)).is_ok(),
        "the port is free"
    );
}

// ── S20 ──────────────────────────────────────────────────────────────────────

/// S20: with the server not running, another verb works as before and starts
/// no server.
#[test]
fn s20_no_other_verb_starts_or_needs_the_server() {
    let sb = Sandbox::new(None);
    for args in [
        &["status"][..],
        &["status", "--json"],
        &["ask", "list"],
        &["finish", "--json"],
        &["adr", "board", "--json"],
    ] {
        let (code, out) = sb.hexa(args);
        assert_eq!(code, 0, "hexa {args:?} works with no panel server: {out}");
        assert!(
            !out.contains("http://127.0.0.1:"),
            "hexa {args:?} points at no server: {out}"
        );
    }
    assert!(
        sb.records().is_empty(),
        "no server was started: {:?}",
        sb.records()
    );
    #[cfg(target_os = "linux")]
    {
        let here = fs::canonicalize(&sb.dir).unwrap();
        let left: Vec<String> = fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .filter(|e| fs::read_link(e.path().join("cwd")).is_ok_and(|c| c == here))
            .map(|e| {
                fs::read_to_string(e.path().join("cmdline"))
                    .unwrap_or_default()
                    .replace('\0', " ")
            })
            .collect();
        assert!(
            left.is_empty(),
            "no process is left running in the project: {left:?}"
        );
    }
    // The verb is there to be asked for, and only when asked.
    let (code, help) = sb.hexa(&["panel", "--help"]);
    assert_eq!(code, 0, "{help}");
    assert!(
        help.contains("serve") && help.contains("open"),
        "hexa panel has serve and open: {help}"
    );
    assert!(sb.records().is_empty());
}

// ── S21 ──────────────────────────────────────────────────────────────────────

/// A small deterministic generator: the property runs the same every time.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn upto(&mut self, n: u64) -> u64 {
        self.next() % (n + 1)
    }
    fn coin(&mut self) -> bool {
        self.next() % 2 == 0
    }
}

/// S21: for any fixture set of hexa JSON, every need, every open ADR of the
/// release and every checklist step appears exactly once in the `PanelState`,
/// with needs before the release.
#[test]
fn s21_every_need_open_adr_and_checklist_step_appears_exactly_once_needs_before_release() {
    let mut rng = Rng(0x2612051106);
    for case in 0..300 {
        let adr = |i: u64| format!("ADR-00000{:05}", i);
        let n_open = rng.upto(5);
        let n_done = rng.upto(2);
        let n_proposed = rng.upto(3);
        let n_pending = rng.upto(3);
        let n_asks = rng.upto(4);
        let n_steps = rng.upto(6);
        let n_sup = rng.upto(2);
        let release_open = rng.coin() || n_open > 0;

        let open: Vec<String> = (0..n_open).map(|i| adr(100 + i)).collect();
        let done: Vec<String> = (0..n_done).map(|i| adr(200 + i)).collect();
        let proposed: Vec<String> = (0..n_proposed).map(|i| adr(300 + i)).collect();
        // A spec to accept: of an open ADR, or of an accepted ADR in no release.
        let pending: Vec<String> = (0..n_pending)
            .map(|i| {
                if (i as usize) < open.len() && rng.coin() {
                    open[i as usize].clone()
                } else {
                    adr(400 + i)
                }
            })
            .collect();
        // The loop's ADR: an open one, one in no release, or none.
        let loop_adr = match rng.upto(2) {
            0 if !open.is_empty() => open[rng.upto(open.len() as u64 - 1) as usize].clone(),
            1 => adr(500),
            _ => "none".to_string(),
        };

        let mut board_rows: Vec<(String, String, &str, &str)> = Vec::new();
        for a in &open {
            board_rows.push((
                a.clone(),
                format!("open {a}"),
                if rng.coin() { "building" } else { "accepted" },
                "accepted",
            ));
        }
        for a in &done {
            board_rows.push((a.clone(), format!("done {a}"), "built", "accepted"));
        }
        for a in &proposed {
            board_rows.push((a.clone(), format!("proposed {a}"), "proposed", "proposed"));
        }
        for a in pending.iter().filter(|a| !open.contains(a)) {
            board_rows.push((
                a.clone(),
                format!("unscheduled {a}"),
                "accepted",
                "accepted",
            ));
        }
        if loop_adr != "none" && !open.contains(&loop_adr) {
            board_rows.push((
                loop_adr.clone(),
                "the loop's".to_string(),
                "building",
                "accepted",
            ));
        }
        let board_refs: Vec<(&str, &str, &str, &str)> = board_rows
            .iter()
            .map(|(a, t, s, st)| (a.as_str(), t.as_str(), *s, *st))
            .collect();

        // Asks: some plain, some offering an acceptance that is also pending on its own.
        let mut asks = Vec::new();
        let mut asked_spec = Vec::new();
        let mut asked_adr = Vec::new();
        for i in 0..n_asks {
            let id = format!("ask-{i}");
            match rng.upto(3) {
                0 if (i as usize) < pending.len() && !asked_spec.contains(&pending[i as usize]) => {
                    let p = &pending[i as usize];
                    asked_spec.push(p.clone());
                    asks.push(ask(
                        &id,
                        &format!("{p}: accept its spec?"),
                        &[
                            ("Accept it", &format!("hexa spec accept {p}")),
                            ("Not yet", ""),
                        ],
                    ));
                }
                1 if (i as usize) < proposed.len()
                    && !asked_adr.contains(&proposed[i as usize]) =>
                {
                    let p = &proposed[i as usize];
                    asked_adr.push(p.clone());
                    asks.push(ask(
                        &id,
                        &format!("Accept {p}?"),
                        &[
                            ("Accept it", &format!("hexa adr accept {p}")),
                            ("Open it to read", &format!("hexa adr accept {p}")),
                        ],
                    ));
                }
                _ => asks.push(ask(
                    &id,
                    &format!("Question {i}?"),
                    &[("Yes", "git push"), ("No", "")],
                )),
            }
        }

        let steps: Vec<Value> = (1..=n_steps)
            .map(|n| {
                let status = ["todo", "doing", "done", "waiting"][rng.upto(3) as usize];
                let closeout = if n == n_steps && rng.coin() {
                    Some("close")
                } else if n + 1 == n_steps && rng.coin() {
                    Some("land")
                } else {
                    None
                };
                step(n, &format!("step {n} of case {case}"), status, closeout)
            })
            .collect();
        let sup: Vec<(String, Option<String>, String, String)> = (0..n_sup)
            .map(|i| {
                (
                    format!("run:flagged-{i}"),
                    None,
                    format!("run flagged-{i} was flagged"),
                    "hexa spend --runs".to_string(),
                )
            })
            .collect();
        let sup_refs: Vec<(&str, Option<&str>, &str, &str)> = sup
            .iter()
            .map(|(k, a, w, c)| (k.as_str(), a.as_deref(), w.as_str(), c.as_str()))
            .collect();
        let open_refs: Vec<(&str, &str)> =
            open.iter().map(|a| (a.as_str(), "an open one")).collect();
        let done_refs: Vec<(&str, &str)> =
            done.iter().map(|a| (a.as_str(), "a done one")).collect();
        let mut spec_rows: Vec<(String, &str)> = pending
            .iter()
            .map(|a| (a.clone(), if rng.coin() { "none" } else { "stale" }))
            .collect();
        spec_rows.dedup_by(|a, b| a.0 == b.0);
        let mut seen = std::collections::BTreeSet::new();
        spec_rows.retain(|r| seen.insert(r.0.clone()));
        let pending: Vec<String> = spec_rows.iter().map(|r| r.0.clone()).collect();
        for a in &done {
            spec_rows.push((a.clone(), "holds"));
        }
        let spec_refs: Vec<(&str, &str, &str)> = spec_rows
            .iter()
            .map(|(a, acc)| (a.as_str(), "a feature", *acc))
            .collect();

        let f = PanelFacts {
            status: Ok(status(
                &loop_adr,
                &steps,
                json!({"text": "carry on", "command": "hexa status", "kind": "go"}),
            )),
            board: Ok(board(&board_refs)),
            release: Ok(if release_open {
                release(&open_refs, &done_refs)
            } else {
                no_release()
            }),
            asks: Ok(Value::Array(asks.clone())),
            supervisor: Ok(supervisor(&sup_refs)),
            finish: Ok(finish(&[])),
            specs: Ok(specs(&spec_refs)),
            person: Some("Test Person".to_string()),
            version: Some("26.12.3".to_string()),
            ..PanelFacts::default()
        };
        let state = to_json(&build_state(&f));
        let ctx = format!("case {case}: {state}");

        // Needs come before the release.
        let layout: Vec<&str> = arr(&state["layout"], "layout")
            .iter()
            .map(|s| s.as_str().unwrap())
            .collect();
        let at = |name: &str| {
            layout
                .iter()
                .position(|s| *s == name)
                .unwrap_or_else(|| panic!("the layout has {name}: {layout:?}"))
        };
        assert!(
            at("needs") < at("release"),
            "needs before the release: {layout:?}"
        );
        assert!(
            at("header") < at("needs") && at("release") < at("lanes"),
            "the Road's order: {layout:?}"
        );

        // Every need, once.
        let needs = arr(part(&state, "needs"), "needs");
        for a in &asks {
            let id = a["id"].as_str().unwrap();
            assert_eq!(
                needs.iter().filter(|n| n["ask"] == id).count(),
                1,
                "ask {id} appears exactly once. {ctx}"
            );
        }
        for p in &pending {
            let hits = needs
                .iter()
                .filter(|n| n["accepts"]["kind"] == "spec" && n["accepts"]["id"] == p.as_str())
                .count();
            assert_eq!(
                hits, 1,
                "the spec of {p} waits exactly once (an ask that offers it is that need). {ctx}"
            );
        }
        for p in &proposed {
            let hits = needs
                .iter()
                .filter(|n| n["accepts"]["kind"] == "adr" && n["accepts"]["id"] == p.as_str())
                .count();
            assert_eq!(hits, 1, "the proposed {p} waits exactly once. {ctx}");
        }
        for (key, ..) in &sup {
            assert_eq!(
                needs
                    .iter()
                    .filter(|n| n["id"].as_str().is_some_and(|i| i.contains(key.as_str())))
                    .count(),
                1,
                "the supervisor's {key} appears exactly once. {ctx}"
            );
        }
        let expected = asks.len()
            + pending.iter().filter(|p| !asked_spec.contains(p)).count()
            + proposed.iter().filter(|p| !asked_adr.contains(p)).count()
            + sup.len();
        let cards = needs.iter().filter(|n| n["kind"] != "next").count();
        assert_eq!(cards, expected, "no need is invented or repeated. {ctx}");
        let mut ids: Vec<&str> = needs
            .iter()
            .map(|n| n["id"].as_str().expect("a need has an id"))
            .collect();
        ids.sort();
        let before = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), before, "need ids are unique. {ctx}");

        // Every open ADR of the release: one segment of the gauge, one lane.
        let lanes = arr(part(&state, "lanes"), "lanes");
        if release_open {
            let segs = arr(&part(&state, "release")["segments"], "release.segments");
            for a in open.iter().chain(done.iter()) {
                assert_eq!(
                    segs.iter().filter(|s| s["adr"] == a.as_str()).count(),
                    1,
                    "one segment for {a}. {ctx}"
                );
            }
            assert_eq!(
                segs.len(),
                open.len() + done.len(),
                "one segment per ADR of the release, no more. {ctx}"
            );
            for a in &open {
                assert_eq!(
                    lanes.iter().filter(|l| l["adr"] == a.as_str()).count(),
                    1,
                    "one lane for the open {a}. {ctx}"
                );
            }
        }
        let mut lane_ids: Vec<&str> = lanes.iter().map(|l| l["adr"].as_str().unwrap()).collect();
        lane_ids.sort();
        let n_lanes = lane_ids.len();
        lane_ids.dedup();
        assert_eq!(lane_ids.len(), n_lanes, "no ADR has two lanes. {ctx}");
        for l in lanes {
            assert_eq!(
                arr(&l["steps"], "lane.steps").len(),
                5,
                "a lane has its five steps. {ctx}"
            );
        }

        // Every checklist step, once.
        let drawn = all_steps(&state);
        for s in &steps {
            let hits = drawn
                .iter()
                .filter(|d| d["n"] == s["n"] && d["title"] == s["title"])
                .count();
            assert_eq!(
                hits, 1,
                "checklist step {} appears exactly once. {ctx}",
                s["n"]
            );
        }
        assert_eq!(
            drawn.len(),
            steps.len(),
            "no step is invented or repeated. {ctx}"
        );
    }
}
