//! ADR-2611300700: agent runs are cache-aware and turn-capped.
//!
//! One test per scenario of docs/specs/ADR-2611300700.json, written from the
//! accepted scenarios before the code, not derived from it. The model is
//! faked in every test: a loopback stub stands in for the provider and a
//! shell script stands in for `claude -p`. Nothing here spends.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

use hexa_core::domain::messages::{ContentBlock, Message, Role};
use hexa_core::domain::tools::{ToolDefinition, ToolInputSchema};
use hexa_core::ports::inference::{IInferencePort, InferenceRequest, Priority};
use hexa_core::ports::run_cost::{
    budget_alert, cache_ratio, cost, effective_cap, flags, outcome_of_subtype, prune_due,
    CacheCheck, Flag, Outcome, Rates, RunCaps, RunRecord, RunUsage, UpstreamPin,
};
use hexa_exec::compress::{clamp_observation, gist, CompressOpts, Transcript};
use hexa_infer::adapters::secondary::{AnthropicAdapter, OpenAiCompatAdapter};
use serde_json::{json, Value};

// ----------------------------------------------------------------- stub ----

type Handler = Arc<dyn Fn(usize, &str) -> (u16, String) + Send + Sync>;

/// A loopback HTTP server: the nth request (1-based) is answered by the
/// handler; every request body is kept.
struct Stub {
    port: u16,
    bodies: Arc<Mutex<Vec<String>>>,
}

impl Stub {
    fn start(handler: Handler) -> Stub {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let b = bodies.clone();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                serve(c, &b, &handler);
            }
        });
        Stub { port, bodies }
    }
    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
    fn bodies(&self) -> Vec<Value> {
        self.bodies
            .lock()
            .unwrap()
            .iter()
            .map(|b| serde_json::from_str(b).unwrap_or(Value::Null))
            .collect()
    }
}

fn serve(c: TcpStream, bodies: &Arc<Mutex<Vec<String>>>, handler: &Handler) {
    let mut r = BufReader::new(c.try_clone().unwrap());
    let mut first = String::new();
    if r.read_line(&mut first).is_err() {
        return;
    }
    let mut len = 0usize;
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" {
            break;
        }
        if let Some((k, v)) = l.trim_end().split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut b = vec![0u8; len];
    let _ = r.read_exact(&mut b);
    let body = String::from_utf8_lossy(&b).to_string();
    let n = {
        let mut g = bodies.lock().unwrap();
        g.push(body.clone());
        g.len()
    };
    let (status, reply) = handler(n, &body);
    let mut c = c;
    let _ = write!(
        c,
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
        reply.len()
    );
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f)
}

/// Every `cache_control` in a JSON value, by JSON pointer.
fn markers(v: &Value) -> Vec<String> {
    fn walk(v: &Value, at: String, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    if k == "cache_control" {
                        out.push(at.clone());
                    }
                    walk(x, format!("{at}/{k}"), out);
                }
            }
            Value::Array(a) => {
                for (i, x) in a.iter().enumerate() {
                    walk(x, format!("{at}/{i}"), out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(v, String::new(), &mut out);
    out
}

fn request(cache: bool, messages: Vec<Message>, tools: Vec<ToolDefinition>) -> InferenceRequest {
    InferenceRequest {
        model: "m-test".into(),
        system_prompt: "you are a test".into(),
        messages,
        tools,
        max_tokens: 64,
        temperature: 0.0,
        thinking_budget: None,
        cache_control: cache,
        priority: Priority::default(),
        grammar: None,
    }
}

fn tool(name: &str) -> ToolDefinition {
    ToolDefinition {
        name: name.into(),
        description: format!("{name} tool"),
        input_schema: ToolInputSchema {
            schema_type: "object".into(),
            properties: json!({}),
            required: vec![],
        },
    }
}

fn user(text: &str) -> Message {
    Message {
        role: Role::User,
        content: vec![ContentBlock::Text { text: text.into() }],
    }
}

fn assistant(text: &str) -> Message {
    Message {
        role: Role::Assistant,
        content: vec![ContentBlock::Text { text: text.into() }],
    }
}

// ------------------------------------------------------- the spend log ----

fn rows(log: &Path) -> Vec<Value> {
    hexa_infer::spend::entries_in(log)
}

fn run_rows(log: &Path) -> Vec<Value> {
    rows(log)
        .into_iter()
        .filter(|r| r["kind"] == "run")
        .collect()
}

fn today() -> String {
    chrono::Utc::now().to_rfc3339()
}

// ------------------------------------------------- a fake claude -p ----

const FAKE_CLAUDE: &str = r#"#!/bin/sh
d="$FAKE_DIR"
n=$(cat "$d/count" 2>/dev/null || echo 0)
n=$((n+1))
echo "$n" > "$d/count"
for a in "$@"; do printf '%s\n' "$a" >> "$d/args"; done
printf -- '---\n' >> "$d/args"
if [ -n "$FAKE_EDIT" ]; then echo "$FAKE_EDIT" >> a.txt; fi
cat "$d/answer.json"
"#;

struct Delegate {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    fake: PathBuf,
    hexa_home: PathBuf,
}

impl Delegate {
    fn log(&self) -> PathBuf {
        self.hexa_home.join("inference-log.jsonl")
    }
    fn args(&self) -> String {
        std::fs::read_to_string(self.fake.join("args")).unwrap_or_default()
    }
    fn starts(&self) -> u32 {
        std::fs::read_to_string(self.fake.join("count"))
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0)
    }
}

fn git(repo: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

/// A git repository, a fake `claude` that answers `answer`, and a spend log
/// of its own. `project` is written as `.hexa/project.json` when given.
fn delegate(answer: &Value, project: Option<&Value>) -> Delegate {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let fake = dir.path().join("fake");
    let hexa_home = dir.path().join("hexa-home");
    for d in [&repo, &fake, &hexa_home, &dir.path().join("home")] {
        std::fs::create_dir_all(d).unwrap();
    }
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "start\n").unwrap();
    if let Some(p) = project {
        std::fs::create_dir_all(repo.join(".hexa")).unwrap();
        std::fs::write(repo.join(".hexa/project.json"), p.to_string()).unwrap();
        git(&repo, &["add", ".hexa/project.json"]);
    }
    git(&repo, &["add", "a.txt"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "start",
        ],
    );
    let script = fake.join("claude");
    std::fs::write(&script, FAKE_CLAUDE).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(fake.join("answer.json"), answer.to_string()).unwrap();
    Delegate {
        repo,
        fake,
        hexa_home,
        _dir: dir,
    }
}

/// `hexa do run --json` delegated to the fake claude. `hexa_home` overrides
/// where the spend log goes.
fn do_run(
    d: &Delegate,
    instruction: &str,
    edit: bool,
    hexa_home: Option<&Path>,
) -> (Output, Value) {
    let home = d.repo.parent().unwrap().join("home");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_hexa"));
    cmd.args([
        "do",
        "run",
        instruction,
        "--file",
        "a.txt",
        "--evidence",
        "grep -q edited a.txt",
        "--uncounted",
        "--model",
        "claude-code",
        "--json",
    ])
    .current_dir(&d.repo)
    .env("HOME", &home)
    .env("HEXA_HOME", hexa_home.unwrap_or(&d.hexa_home))
    .env("HEXA_PROJECT_ROOT", &d.repo)
    .env("HEXA_CLAUDE_BINARY", d.fake.join("claude"))
    .env("FAKE_DIR", &d.fake)
    .env("GIT_AUTHOR_NAME", "t")
    .env("GIT_AUTHOR_EMAIL", "t@t")
    .env("GIT_COMMITTER_NAME", "t")
    .env("GIT_COMMITTER_EMAIL", "t@t")
    .env_remove("HEXA_MANAGED")
    .stdin(Stdio::null());
    if edit {
        cmd.env("FAKE_EDIT", "edited");
    }
    let o = cmd.output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    let last = out
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('{'))
        .unwrap_or("null");
    let v = serde_json::from_str(last).unwrap_or(Value::Null);
    (o, v)
}

fn answer(subtype: &str, is_error: bool, turns: Option<u32>, cost_usd: f64, usage: Value) -> Value {
    let mut a = json!({
        "type": "result", "subtype": subtype, "is_error": is_error, "result": "done",
        "total_cost_usd": cost_usd, "usage": usage, "modelUsage": {"m-test": {}},
    });
    if let Some(t) = turns {
        a["num_turns"] = json!(t);
    }
    a
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string() + &String::from_utf8_lossy(&o.stdout)
}

// ------------------------------------------------- a managed react run ----

const TOKEN: &str = "tok-adr-2611300700";
const MARK: &str = "react-was-here";

unsafe extern "C" {
    fn dup2(old: i32, new: i32) -> i32;
}

fn token_pipe() -> OwnedFd {
    let (r, mut w) = std::io::pipe().unwrap();
    w.write_all(TOKEN.as_bytes()).unwrap();
    drop(w);
    OwnedFd::from(r)
}

/// An Anthropic reply: a tool call, or the terminal edit.
fn react_reply(n: usize, finish_at: Option<usize>) -> String {
    let content = if Some(n) == finish_at {
        json!([{"type": "tool_use", "id": format!("tu_{n}"), "name": "propose_edit",
                "input": {"mode": "append", "new_string": MARK}}])
    } else {
        json!([{"type": "tool_use", "id": format!("tu_{n}"), "name": "repo_read",
                "input": {"path": format!("missing-{n}.txt")}}])
    };
    json!({
        "id": format!("msg_{n}"), "type": "message", "role": "assistant", "model": "m-react",
        "content": content, "stop_reason": "tool_use", "stop_sequence": null,
        "usage": {"input_tokens": 100, "output_tokens": 10, "cache_read_input_tokens": 1000 * n as u64,
                  "cache_creation_input_tokens": 100},
    })
    .to_string()
}

struct ReactRun {
    _dir: tempfile::TempDir,
    state: PathBuf,
    stub: Stub,
    out: Output,
}

impl ReactRun {
    fn log(&self) -> PathBuf {
        self.state.join("inference-log.jsonl")
    }
    fn result(&self) -> Value {
        let out = String::from_utf8_lossy(&self.out.stdout);
        let last = out
            .lines()
            .rev()
            .find(|l| l.trim_start().starts_with('{'))
            .unwrap_or("null");
        serde_json::from_str(last).unwrap_or(Value::Null)
    }
}

/// `hexa do run --json` on the ReAct loop in managed mode, against a stub
/// that calls a tool each step and, at `finish_at`, proposes the passing edit.
fn react_run(finish_at: Option<usize>) -> ReactRun {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("p/repo");
    let state = dir.path().join("state");
    let home = dir.path().join("home");
    for d in [&repo, &state, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("notes.txt"), "start\n").unwrap();
    git(&repo, &["add", "notes.txt"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "start",
        ],
    );
    let stub = Stub::start(Arc::new(move |n, _| (200, react_reply(n, finish_at))));
    let tiers = r#"{"t1":{"model":"m-react","api":"anthropic"},"t2":{"model":"m-react","api":"anthropic"},"t2.5":{"model":"m-react","api":"anthropic"},"t3":{"model":"m-react","api":"anthropic"},"react":{"model":"m-react","api":"anthropic"}}"#;
    let fd = token_pipe();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_hexa"));
    cmd.args([
        "do",
        "run",
        "Append the marker line",
        "--file",
        "notes.txt",
        "--json",
        "--uncounted",
        "--evidence",
    ])
    .arg(format!("grep -q {MARK} notes.txt"))
    .current_dir(&repo)
    .env_clear()
    .env("PATH", std::env::var("PATH").unwrap())
    .env("HOME", &home)
    .env("GIT_AUTHOR_NAME", "hexa")
    .env("GIT_AUTHOR_EMAIL", "hexa@test")
    .env("GIT_COMMITTER_NAME", "hexa")
    .env("GIT_COMMITTER_EMAIL", "hexa@test")
    .env("HEXA_MANAGED", "1")
    .env("HEXA_MANAGED_URL", stub.url())
    .env("HEXA_MANAGED_TOKEN_FD", "3")
    .env("HEXA_MANAGED_TIERS", tiers)
    .env("HEXA_STATE_DIR", &state)
    .stdin(Stdio::null());
    let raw = fd.as_raw_fd();
    // SAFETY: dup2 is async-signal-safe; it puts the token pipe at fd 3 in the child.
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(move || {
            if dup2(raw, 3) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let out = cmd.output().unwrap();
    ReactRun {
        _dir: dir,
        state,
        stub,
        out,
    }
}

// ------------------------------------------------- `hexa spend` itself ----

/// `hexa spend <args>` over a log holding `log_rows`, in a project whose
/// `inference` section is `inference`. stdout is a pipe, never a terminal.
fn spend(log_rows: &[Value], inference: Value, args: &[&str]) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let hexa_home = dir.path().join("hexa-home");
    let project = dir.path().join("project");
    std::fs::create_dir_all(&hexa_home).unwrap();
    std::fs::create_dir_all(project.join(".hexa")).unwrap();
    std::fs::write(
        project.join(".hexa/project.json"),
        json!({ "inference": inference }).to_string(),
    )
    .unwrap();
    let text: String = log_rows.iter().map(|r| format!("{r}\n")).collect();
    std::fs::write(hexa_home.join("inference-log.jsonl"), text).unwrap();
    Command::new(env!("CARGO_BIN_EXE_hexa"))
        .arg("spend")
        .args(args)
        .current_dir(&project)
        .env("HOME", dir.path())
        .env("HEXA_HOME", &hexa_home)
        .env("HEXA_PROJECT_ROOT", &project)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn one_json(o: &Output) -> Value {
    let out = String::from_utf8_lossy(&o.stdout);
    serde_json::from_str(out.trim())
        .unwrap_or_else(|e| panic!("not one JSON object ({e}):\n{out}\n{}", stderr(o)))
}

fn run_row(run_id: &str, source: &str, cost_usd: Option<f64>, ts: &str, extra: Value) -> Value {
    let mut r = json!({
        "kind": "run", "run_id": run_id, "source": source, "model": "m-test", "turns": 10,
        "input_tokens": 1000, "output_tokens": 100, "cache_read_tokens": 20000, "cache_write_tokens": 1000,
        "outcome": "success", "flags": [], "ts": ts,
    });
    if let Some(c) = cost_usd {
        r["cost_usd"] = json!(c);
    }
    if let Value::Object(m) = extra {
        for (k, v) in m {
            r[k] = v;
        }
    }
    r
}

fn yesterday() -> String {
    (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339()
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(rust_files(&p));
        } else {
            out.push(p);
        }
    }
    out
}

// --------------------------------------------------- a small generator ----

/// A deterministic stream of numbers, so a property test is repeatable.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn usage(&mut self) -> RunUsage {
        RunUsage {
            turns: if self.below(4) == 0 {
                None
            } else {
                Some(self.below(60) as u32)
            },
            input_tokens: self.below(3_000_000),
            output_tokens: self.below(300_000),
            cache_read_tokens: if self.below(3) == 0 {
                0
            } else {
                self.below(5_000_000)
            },
            cache_write_tokens: if self.below(3) == 0 {
                0
            } else {
                self.below(5_000_000)
            },
            reported_cost_usd: if self.below(2) == 0 {
                None
            } else {
                Some(self.below(10_000) as f64 / 100.0)
            },
        }
    }
}

// ================================================================= §1 ====

#[test]
fn s01_a_cache_write_reaches_usage_and_the_call_row() {
    let stub = Stub::start(Arc::new(|_, _| {
        (200, json!({
            "id": "msg_1", "type": "message", "role": "assistant", "model": "m-test",
            "content": [{"type": "text", "text": "ok"}], "stop_reason": "end_turn", "stop_sequence": null,
            "usage": {"input_tokens": 900, "output_tokens": 120, "cache_read_input_tokens": 4000,
                      "cache_creation_input_tokens": 1200},
        })
        .to_string())
    }));
    let adapter = AnthropicAdapter::new("k".into(), "m-test".into()).with_base_url(stub.url());
    let response = block_on(adapter.complete(request(true, vec![user("hi")], vec![]))).unwrap();
    let usage = hexa_infer::ports::Usage::of(&response);
    assert_eq!(usage.cache_write_tokens, 1200);
    assert_eq!(usage.cache_read_tokens, 4000);

    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("inference-log.jsonl");
    hexa_infer::spend::record_call_in(&log, "m-test", &usage, Some("R"), "react");
    let r = &rows(&log)[0];
    assert_eq!(r["cache_write_tokens"], 1200, "{r}");
    assert_eq!(r["run_id"], "R", "{r}");
    assert_eq!(r["input_tokens"], 900);
}

#[test]
fn s02_a_delegate_run_appends_one_run_row() {
    let usage = json!({"input_tokens": 3000, "output_tokens": 800, "cache_read_input_tokens": 50000,
                       "cache_creation_input_tokens": 6000});
    let d = delegate(&answer("success", false, Some(7), 0.42, usage), None);
    let (o, _) = do_run(&d, "Mark the file", true, None);
    let runs = run_rows(&d.log());
    assert_eq!(runs.len(), 1, "{}\n{runs:?}", stderr(&o));
    let r = &runs[0];
    assert!(r["run_id"].as_str().is_some_and(|s| !s.is_empty()), "{r}");
    assert!(r["source"].as_str().is_some_and(|s| !s.is_empty()), "{r}");
    assert_eq!(r["model"], "m-test");
    assert_eq!(r["turns"], 7);
    assert_eq!(r["input_tokens"], 3000);
    assert_eq!(r["output_tokens"], 800);
    assert_eq!(r["cache_read_tokens"], 50000);
    assert_eq!(r["cache_write_tokens"], 6000);
    assert_eq!(r["cost_usd"], 0.42);
    assert_eq!(r["outcome"], "success");
    assert_eq!(r["flags"], json!([]));
}

#[test]
fn s03_a_react_run_that_finishes_records_its_model_calls() {
    let run = react_run(Some(4));
    let v = run.result();
    assert_eq!(v["ok"], true, "{v}\n{}", stderr(&run.out));
    assert_eq!(run.stub.bodies().len(), 4);
    let runs = run_rows(&run.log());
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["turns"], 4);
    assert_eq!(runs[0]["outcome"], "success");
}

#[test]
fn s04_an_answer_without_num_turns_has_no_turns() {
    let a = answer(
        "success",
        false,
        None,
        0.10,
        json!({"input_tokens": 10, "output_tokens": 2}),
    );
    let u = hexa_infer::spend::run_usage_of_answer(&a);
    assert_eq!(u.turns, None);
    assert_eq!(u.input_tokens, 10);
    assert_eq!(u.reported_cost_usd, Some(0.10));

    let d = delegate(&a, None);
    let (o, _) = do_run(&d, "Mark the file", true, None);
    let runs = run_rows(&d.log());
    assert_eq!(runs.len(), 1, "{}", stderr(&o));
    assert!(
        runs[0].get("turns").is_none_or(Value::is_null),
        "turns must be absent, not 0: {}",
        runs[0]
    );
}

#[test]
fn s05_a_failed_append_does_not_fail_the_run() {
    let a = answer(
        "success",
        false,
        Some(2),
        0.05,
        json!({"input_tokens": 10, "output_tokens": 2}),
    );
    let d = delegate(&a, None);
    // HEXA_HOME is a file, so nothing can be written under it.
    let blocked = d.repo.parent().unwrap().join("not-a-dir");
    std::fs::write(&blocked, "x").unwrap();
    let (o, v) = do_run(&d, "Mark the file", true, Some(&blocked));
    assert_eq!(o.status.code(), Some(0), "{v}\n{}", stderr(&o));
    assert_eq!(v["ok"], true, "{v}");

    // Beside it, where the log can be written, the run is recorded.
    let d2 = delegate(&a, None);
    let (o2, _) = do_run(&d2, "Mark the file", true, None);
    assert_eq!(run_rows(&d2.log()).len(), 1, "{}", stderr(&o2));
}

#[test]
fn s06_every_run_appends_exactly_one_run_row_and_its_calls_share_the_id() {
    let outcomes = ["success", "turn-cap", "run-budget", "error"];
    // Delegated runs ending each way.
    for (subtype, is_error) in [
        ("success", false),
        ("error_max_turns", true),
        ("error_max_budget_usd", true),
        ("error_during_execution", true),
    ] {
        let d = delegate(
            &answer(
                subtype,
                is_error,
                Some(3),
                0.2,
                json!({"input_tokens": 5, "output_tokens": 1}),
            ),
            None,
        );
        let (o, _) = do_run(&d, "Mark the file", true, None);
        let runs = run_rows(&d.log());
        assert_eq!(runs.len(), 1, "{subtype}: {}", stderr(&o));
        let id = runs[0]["run_id"].as_str().unwrap().to_string();
        assert!(
            outcomes.contains(&runs[0]["outcome"].as_str().unwrap_or("")),
            "{}",
            runs[0]
        );
        for c in rows(&d.log()).iter().filter(|r| r["kind"] != "run") {
            assert_eq!(c["run_id"], json!(id), "a call row of the run: {c}");
        }
    }
    // A ReAct run.
    let run = react_run(Some(2));
    let runs = run_rows(&run.log());
    assert_eq!(runs.len(), 1, "{}", stderr(&run.out));
    let id = runs[0]["run_id"].clone();
    let calls: Vec<Value> = rows(&run.log())
        .into_iter()
        .filter(|r| r["kind"] != "run")
        .collect();
    assert_eq!(calls.len(), 2, "{calls:?}");
    for c in &calls {
        assert_eq!(c["run_id"], id, "{c}");
    }
}

// ================================================================= §2 ====

fn rates() -> Rates {
    Rates {
        input: 3.0,
        output: 15.0,
        cache_write: 3.75,
        cache_read: 0.30,
    }
}

#[test]
fn s07_a_reported_cost_wins_over_the_rate_table() {
    let u = RunUsage {
        reported_cost_usd: Some(1.23),
        input_tokens: 3_330_000,
        ..Default::default()
    };
    assert_eq!(cost(&u, Some(&rates())), Some(1.23));
}

#[test]
fn s08_an_unreported_cost_is_priced_from_the_rate_table() {
    let u = RunUsage {
        turns: Some(10),
        input_tokens: 1_000_000,
        output_tokens: 100_000,
        cache_write_tokens: 200_000,
        cache_read_tokens: 2_000_000,
        reported_cost_usd: None,
    };
    let c = cost(&u, Some(&rates())).unwrap();
    assert!((c - 5.85).abs() < 1e-9, "{c}");
}

#[test]
fn s09_an_unpriced_run_is_counted_as_unpriced_not_as_zero() {
    let u = RunUsage {
        input_tokens: 5000,
        output_tokens: 500,
        ..Default::default()
    };
    assert_eq!(cost(&u, None), None);

    // An endpoint with no rate table gives no rates; one with a table does.
    let dir = tempfile::tempdir().unwrap();
    let reg = dir.path().join("inference-servers.json");
    std::fs::write(&reg, json!({"endpoints": [
        {"id": "a", "url": "http://x", "provider": "openai_compat", "model": "m-free", "status": "ok"},
        {"id": "b", "url": "http://y", "provider": "openai_compat", "model": "m-paid", "status": "ok",
         "rates": {"input": 3.0, "output": 15.0, "cache_write": 3.75, "cache_read": 0.3}},
    ]}).to_string()).unwrap();
    assert_eq!(hexa_infer::registry::rates_in(&reg, "m-free"), None);
    assert_eq!(
        hexa_infer::registry::rates_in(&reg, "m-paid"),
        Some(rates())
    );

    let record = RunRecord {
        run_id: "u1".into(),
        source: "hexa-do".into(),
        model: "m-free".into(),
        usage: u,
        cost_usd: None,
        outcome: Outcome::Success,
        flags: vec![],
        upstream_switches: None,
    };
    let row = record.row(&today());
    assert_eq!(row["kind"], "run");
    assert!(row.get("cost_usd").is_none(), "{row}");

    let o = spend(
        &[
            row,
            run_row("p1", "hexa-do", Some(2.0), &today(), json!({})),
        ],
        json!({}),
        &["--runs", "--json"],
    );
    let v = one_json(&o);
    let s = &v["by_source"]["hexa-do"];
    assert_eq!(s["unpriced"], 1, "{v}");
    assert_eq!(s["priced"], 1, "{v}");
    assert_eq!(s["total_usd"], 2.0, "{v}");
}

#[test]
fn s10_no_crate_ships_a_rate_table_and_no_model_name_leaves_hexa_infer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let price = regex::Regex::new(
        r"(?s)Rates\s*\{[^}]*\b(input|output|cache_write|cache_read)\s*:\s*0*[1-9]|cost_per_mtok_(input|output)\s*:\s*0*[1-9]",
    )
    .unwrap();
    let model =
        regex::Regex::new(r#""(claude-(opus|sonnet|haiku|fable)[^"]*|gpt-[0-9][^"]*)""#).unwrap();
    let mut offenders = Vec::new();
    for krate in [
        "hexa-core",
        "hexa-infer",
        "hexa-exec",
        "hexa-cli",
        "hexa-graph",
        "hexa-analysis",
        "hexa-git",
    ] {
        for p in rust_files(&root.join(krate).join("src")) {
            let p = p.as_path();
            if p.extension().and_then(|x| x.to_str()) != Some("rs") {
                continue;
            }
            let text = std::fs::read_to_string(p).unwrap_or_default();
            // Unit tests may name prices and models.
            let shipped = text.split("#[cfg(test)]").next().unwrap_or("");
            if price.is_match(shipped) {
                offenders.push(format!("price constant in {}", p.display()));
            }
            if krate != "hexa-infer" && model.is_match(shipped) {
                offenders.push(format!("model name in {}", p.display()));
            }
        }
    }
    assert!(offenders.is_empty(), "{offenders:#?}");
    // The operator's rate table is the one source of prices.
    let dir = tempfile::tempdir().unwrap();
    let reg = dir.path().join("inference-servers.json");
    std::fs::write(&reg, json!({"endpoints": [{"id": "b", "url": "http://y", "provider": "openai_compat",
        "model": "m-paid", "status": "ok", "rates": {"input": 1.0, "output": 2.0, "cache_write": 1.25, "cache_read": 0.1}}]})
    .to_string())
    .unwrap();
    assert_eq!(
        hexa_infer::registry::rates_in(&reg, "m-paid"),
        Some(Rates {
            input: 1.0,
            output: 2.0,
            cache_write: 1.25,
            cache_read: 0.1
        })
    );
}

#[test]
fn s11_cost_is_the_reported_cost_or_the_rate_table_and_never_negative() {
    let mut g = Lcg(0x2611300700);
    for _ in 0..2000 {
        let u = g.usage();
        let r = if g.below(3) == 0 {
            None
        } else {
            Some(Rates {
                input: g.below(2000) as f64 / 100.0,
                output: g.below(8000) as f64 / 100.0,
                cache_write: g.below(2500) as f64 / 100.0,
                cache_read: g.below(300) as f64 / 100.0,
            })
        };
        let got = cost(&u, r.as_ref());
        match (u.reported_cost_usd, r) {
            (Some(c), _) => assert_eq!(got, Some(c), "{u:?}"),
            (None, None) => assert_eq!(got, None, "{u:?}"),
            (None, Some(r)) => {
                let want = (u.input_tokens as f64 * r.input
                    + u.output_tokens as f64 * r.output
                    + u.cache_write_tokens as f64 * r.cache_write
                    + u.cache_read_tokens as f64 * r.cache_read)
                    / 1e6;
                let c = got.unwrap();
                assert!(
                    (c - want).abs() < 1e-6 * want.max(1.0),
                    "{u:?} {r:?}: {c} vs {want}"
                );
                assert!(c >= 0.0);
            }
        }
    }
}

// ================================================================= §3 ====

#[test]
fn s12_a_long_run_writing_more_than_it_reads_is_cache_broken() {
    let u = RunUsage {
        turns: Some(130),
        cache_read_tokens: 2_230_000,
        cache_write_tokens: 3_250_000,
        ..Default::default()
    };
    let r = cache_ratio(&u).unwrap();
    assert!(
        (r - 2_230_000.0 / 3_250_000.0).abs() < 1e-9 && (r - 0.686).abs() < 0.001,
        "{r}"
    );
    let check = CacheCheck {
        min_turns: 5,
        alert_ratio: 2.0,
    };
    assert_eq!(flags(&u, Outcome::Success, &check), vec![Flag::CacheBroken]);
    assert_eq!(Flag::CacheBroken.as_str(), "cache-broken");
}

#[test]
fn s13_a_capped_outcome_is_its_own_flag() {
    let u = RunUsage {
        turns: Some(50),
        cache_read_tokens: 2_000_000,
        cache_write_tokens: 100_000,
        ..Default::default()
    };
    let check = CacheCheck {
        min_turns: 5,
        alert_ratio: 2.0,
    };
    assert_eq!(flags(&u, Outcome::TurnCap, &check), vec![Flag::TurnCap]);
    assert_eq!(flags(&u, Outcome::RunBudget, &check), vec![Flag::RunBudget]);
    assert_eq!(
        (Flag::TurnCap.as_str(), Flag::RunBudget.as_str()),
        ("turn-cap", "run-budget")
    );
}

#[test]
fn s14_spend_check_names_the_flagged_run_and_the_budget_alert() {
    assert!(budget_alert(8.0, Some(10.0), 0.8));
    let flagged = run_row(
        "run-broken-1",
        "hexa-do",
        Some(8.0),
        &today(),
        json!({"turns": 30, "cache_read_tokens": 100, "cache_write_tokens": 1000, "flags": ["cache-broken"]}),
    );
    let o = spend(
        &[flagged],
        json!({"budget_usd_per_day": 10, "budget_alert_fraction": 0.8}),
        &["--check"],
    );
    assert_ne!(o.status.code(), Some(0), "{}", stderr(&o));
    let v = one_json(&o);
    assert!(v.to_string().contains("run-broken-1"), "{v}");
    assert_eq!(v["budget"]["alert"], true, "{v}");
}

#[test]
fn s15_spend_runs_lists_each_run_and_sums_by_source() {
    let mut log = vec![
        run_row("d1", "hexa-do", Some(1.0), &today(), json!({})),
        run_row("d2", "hexa-do", Some(2.0), &today(), json!({})),
        run_row("d3", "hexa-do", Some(6.0), &today(), json!({})),
        run_row("e1", "hexa-eval", Some(0.5), &today(), json!({})),
    ];
    log.push(run_row(
        "old",
        "hexa-do",
        Some(100.0),
        &yesterday(),
        json!({}),
    ));
    let o = spend(&log, json!({}), &["--runs", "--json"]);
    let v = one_json(&o);
    let ids: Vec<&str> = v["runs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["run_id"].as_str())
        .collect();
    assert_eq!(ids.len(), 4, "{v}");
    assert!(!ids.contains(&"old"), "a run from before today: {v}");
    for r in v["runs"].as_array().unwrap() {
        for k in [
            "source",
            "model",
            "turns",
            "input_tokens",
            "output_tokens",
            "cache_ratio",
            "cost_usd",
            "flags",
        ] {
            assert!(r.get(k).is_some(), "{k} missing from {r}");
        }
    }
    let s = &v["by_source"]["hexa-do"];
    assert_eq!(
        (
            s["total_usd"].as_f64(),
            s["median_usd"].as_f64(),
            s["largest_usd"].as_f64()
        ),
        (Some(9.0), Some(2.0), Some(6.0)),
        "{v}"
    );

    let since = (chrono::Utc::now() - chrono::Duration::days(2))
        .format("%Y-%m-%d")
        .to_string();
    let v2 = one_json(&spend(
        &log,
        json!({}),
        &["--runs", "--json", "--since", &since],
    ));
    assert_eq!(v2["runs"].as_array().unwrap().len(), 5, "{v2}");
}

#[test]
fn s16_no_cache_or_a_short_run_or_a_ratio_at_the_line_is_not_cache_broken() {
    let check = CacheCheck {
        min_turns: 5,
        alert_ratio: 2.0,
    };
    let local = RunUsage {
        turns: Some(30),
        ..Default::default()
    };
    let short = RunUsage {
        turns: Some(4),
        cache_read_tokens: 500,
        cache_write_tokens: 1000,
        ..Default::default()
    };
    let at_line = RunUsage {
        turns: Some(10),
        cache_read_tokens: 2000,
        cache_write_tokens: 1000,
        ..Default::default()
    };
    assert_eq!(cache_ratio(&local), None);
    for u in [&local, &short, &at_line] {
        assert!(
            !flags(u, Outcome::Success, &check).contains(&Flag::CacheBroken),
            "{u:?}"
        );
    }
    assert_eq!(cache_ratio(&at_line), Some(2.0));
}

#[test]
fn s17_no_budget_and_no_flagged_run_is_no_alert() {
    assert!(!budget_alert(500.0, None, 0.8));
    let o = spend(
        &[run_row("fine", "hexa-do", Some(500.0), &today(), json!({}))],
        json!({}),
        &["--check"],
    );
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let v = one_json(&o);
    assert_ne!(v["budget"]["alert"], true, "{v}");
    assert!(v["flagged"].as_array().is_some_and(Vec::is_empty), "{v}");
}

#[test]
fn s18_flags_follow_the_rule_exactly() {
    let mut g = Lcg(18);
    for _ in 0..3000 {
        let u = g.usage();
        let o = [
            Outcome::Success,
            Outcome::TurnCap,
            Outcome::RunBudget,
            Outcome::Error,
        ][g.below(4) as usize];
        let c = CacheCheck {
            min_turns: g.below(20) as u32,
            alert_ratio: g.below(50) as f64 / 10.0,
        };
        let f = flags(&u, o, &c);
        let broken = u.turns.is_some_and(|t| t >= c.min_turns)
            && u.cache_write_tokens > 0
            && (u.cache_read_tokens as f64 / u.cache_write_tokens as f64) < c.alert_ratio;
        assert_eq!(f.contains(&Flag::CacheBroken), broken, "{u:?} {c:?}");
        assert_eq!(f.contains(&Flag::TurnCap), o == Outcome::TurnCap);
        assert_eq!(f.contains(&Flag::RunBudget), o == Outcome::RunBudget);
        let mut d = f.clone();
        d.dedup();
        assert_eq!(d.len(), f.len(), "a flag twice: {f:?}");
        assert_eq!(cache_ratio(&u).is_none(), u.cache_write_tokens == 0);
    }
}

// ================================================================= §4 ====

#[test]
fn s19_a_delegate_is_started_with_the_default_caps() {
    let d = delegate(&answer("success", false, Some(1), 0.01, json!({})), None);
    let (o, _) = do_run(&d, "Mark the file", true, None);
    let args = d.args();
    assert!(args.contains("--max-turns\n50\n"), "{args}\n{}", stderr(&o));
    assert!(args.contains("--max-budget-usd\n5.00\n"), "{args}");
    assert_eq!(
        RunCaps::default(),
        RunCaps {
            max_turns: 50,
            max_run_usd: 5.0
        }
    );
}

#[test]
fn s20_a_subtype_names_the_outcome() {
    assert_eq!(outcome_of_subtype("success", false), Outcome::Success);
    assert_eq!(
        outcome_of_subtype("error_max_turns", true),
        Outcome::TurnCap
    );
    assert_eq!(
        outcome_of_subtype("error_max_budget_usd", true),
        Outcome::RunBudget
    );
    assert_eq!(
        outcome_of_subtype("error_during_execution", true),
        Outcome::Error
    );
    assert_eq!(
        [
            Outcome::Success,
            Outcome::TurnCap,
            Outcome::RunBudget,
            Outcome::Error
        ]
        .map(Outcome::as_str),
        ["success", "turn-cap", "run-budget", "error"]
    );
}

#[test]
fn s21_a_turn_capped_delegate_is_code_turn_cap_and_not_retried() {
    let d = delegate(
        &answer(
            "error_max_turns",
            true,
            Some(50),
            1.5,
            json!({"input_tokens": 5}),
        ),
        None,
    );
    let (o, v) = do_run(&d, "Mark the file", false, None);
    assert_eq!(v["code"], "turn-cap", "{v}\n{}", stderr(&o));
    assert_eq!(v["retryable"], false, "{v}");
    assert_eq!(v["ok"], false);
    assert_eq!(d.starts(), 1, "claude was started again");
    assert_eq!(run_rows(&d.log())[0]["outcome"], "turn-cap");
}

#[test]
fn s22_a_react_run_out_of_steps_is_turn_cap() {
    let run = react_run(None);
    assert_eq!(run.stub.bodies().len(), 12, "{}", stderr(&run.out));
    let runs = run_rows(&run.log());
    assert_eq!(runs.len(), 1, "{}", stderr(&run.out));
    assert_eq!(runs[0]["outcome"], "turn-cap");
    assert_eq!(runs[0]["turns"], 12);
    assert_eq!(run.result()["code"], "turn-cap", "{}", run.result());
}

#[test]
fn s23_a_task_cannot_raise_the_projects_caps() {
    assert_eq!(effective_cap(50, Some(80)), 50);
    let project = RunCaps {
        max_turns: 50,
        max_run_usd: 5.0,
    };
    assert_eq!(project.lowered_by(Some(80), Some(20.0)), project);
    assert_eq!(
        project.args(),
        vec!["--max-turns", "50", "--max-budget-usd", "5.00"]
    );

    let d = delegate(
        &answer("success", false, Some(1), 0.01, json!({})),
        Some(&json!({"inference": {"max_turns": 50, "max_run_usd": 5.0}})),
    );
    let home = d.repo.parent().unwrap().join("home");
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args([
            "do",
            "run",
            "Mark the file",
            "--file",
            "a.txt",
            "--evidence",
            "grep -q edited a.txt",
            "--uncounted",
        ])
        .args(["--model", "claude-code", "--json", "--max-steps", "80"])
        .current_dir(&d.repo)
        .env("HOME", &home)
        .env("HEXA_HOME", &d.hexa_home)
        .env("HEXA_PROJECT_ROOT", &d.repo)
        .env("HEXA_CLAUDE_BINARY", d.fake.join("claude"))
        .env("FAKE_DIR", &d.fake)
        .env("FAKE_EDIT", "edited")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .unwrap();
    let args = d.args();
    assert!(args.contains("--max-turns\n50\n"), "{args}\n{}", stderr(&o));
    assert!(args.contains("--max-budget-usd\n5.00\n"), "{args}");
}

#[test]
fn s24_a_budget_capped_delegate_is_not_started_again() {
    let d = delegate(
        &answer(
            "error_max_budget_usd",
            true,
            Some(9),
            5.0,
            json!({"input_tokens": 5}),
        ),
        None,
    );
    let (o, v) = do_run(&d, "Mark the file", false, None);
    assert_eq!(d.starts(), 1, "{}", stderr(&o));
    assert_eq!(v["code"], "run-budget", "{v}");
    assert_eq!(v["retryable"], false, "{v}");
}

#[test]
fn s25_the_effective_cap_is_never_above_the_project() {
    let mut g = Lcg(25);
    for _ in 0..5000 {
        let p = g.below(500) as u32;
        let t = if g.below(3) == 0 {
            None
        } else {
            Some(g.below(1000) as u32)
        };
        let c = effective_cap(p, t);
        assert!(c <= p);
        assert_eq!(c, t.map_or(p, |x| x.min(p)), "p={p} t={t:?}");
    }
}

// ================================================================= §5 ====

fn adapter() -> AnthropicAdapter {
    AnthropicAdapter::new("k".into(), "m-test".into())
}

#[test]
fn s26_caching_marks_the_system_the_last_tool_and_the_newest_message() {
    let req = request(
        true,
        vec![user("one"), assistant("two"), user("three")],
        vec![tool("a"), tool("b")],
    );
    let body = adapter().build_request_body(&req, false);
    let mut m = markers(&body);
    m.sort();
    assert_eq!(
        m,
        vec!["/messages/2/content/0", "/system/0", "/tools/1"],
        "{body}"
    );
}

#[test]
fn s27_every_step_of_a_react_loop_asks_for_caching() {
    let run = react_run(Some(3));
    let bodies = run.stub.bodies();
    assert_eq!(bodies.len(), 3, "{}", stderr(&run.out));
    for b in &bodies {
        assert!(!markers(b).is_empty(), "a step without cache_control: {b}");
        assert!(
            markers(b).iter().any(|p| p.starts_with("/messages/")),
            "the newest message is not marked: {b}"
        );
    }
}

#[test]
fn s28_markers_left_in_earlier_messages_are_removed() {
    let mut body = json!({
        "system": [{"type": "text", "text": "s"}],
        "tools": [{"name": "a"}, {"name": "b"}],
        "messages": [
            {"role": "user", "content": [{"type": "text", "text": "one", "cache_control": {"type": "ephemeral"}}]},
            {"role": "assistant", "content": [{"type": "text", "text": "two", "cache_control": {"type": "ephemeral"}}]},
            {"role": "user", "content": [{"type": "text", "text": "three"}]},
        ],
    });
    AnthropicAdapter::place_cache_markers(&mut body, true);
    let m = markers(&body);
    let in_messages: Vec<&String> = m.iter().filter(|p| p.starts_with("/messages/")).collect();
    assert_eq!(in_messages, vec!["/messages/2/content/0"], "{body}");
    assert!(m.len() <= 4, "{m:?}");
}

#[test]
fn s29_no_caching_means_no_marker_anywhere() {
    let req = request(
        false,
        vec![user("one"), assistant("two"), user("three")],
        vec![tool("a")],
    );
    assert!(markers(&adapter().build_request_body(&req, false)).is_empty());
    let mut body = json!({"messages": [{"role": "user", "content": [{"type": "text", "text": "x",
        "cache_control": {"type": "ephemeral"}}]}]});
    AnthropicAdapter::place_cache_markers(&mut body, false);
    assert!(markers(&body).is_empty(), "{body}");
    // And with caching on, the newest message is marked.
    let on = request(true, vec![user("one")], vec![]);
    assert!(markers(&adapter().build_request_body(&on, false))
        .contains(&"/messages/0/content/0".to_string()));
}

#[test]
fn s30_exactly_one_marker_lies_in_messages_on_the_newest_block() {
    let mut g = Lcg(30);
    for _ in 0..300 {
        let n = 1 + g.below(8) as usize;
        let mut messages = Vec::new();
        for i in 0..n {
            let blocks = 1 + g.below(3) as usize;
            let content: Vec<Value> = (0..blocks)
                .map(|j| {
                    let mut b = json!({"type": "text", "text": format!("m{i}b{j}")});
                    if g.below(3) == 0 {
                        b["cache_control"] = json!({"type": "ephemeral"});
                    }
                    b
                })
                .collect();
            messages.push(
                json!({"role": if i % 2 == 0 { "user" } else { "assistant" }, "content": content}),
            );
        }
        let mut body = json!({"system": [{"type": "text", "text": "s"}], "tools": [{"name": "t"}], "messages": messages});
        let strip = |v: &Value| {
            let mut v = v.clone();
            for m in v["messages"].as_array_mut().unwrap() {
                for b in m["content"].as_array_mut().unwrap() {
                    b.as_object_mut().unwrap().remove("cache_control");
                }
            }
            v["messages"].clone()
        };
        let before = strip(&body);
        AnthropicAdapter::place_cache_markers(&mut body, true);
        let m = markers(&body);
        let last = body["messages"][n - 1]["content"].as_array().unwrap().len() - 1;
        let in_messages: Vec<String> = m
            .iter()
            .filter(|p| p.starts_with("/messages/"))
            .cloned()
            .collect();
        assert_eq!(
            in_messages,
            vec![format!("/messages/{}/content/{last}", n - 1)],
            "{body}"
        );
        assert!(m.len() <= 4, "{m:?}");
        assert_eq!(strip(&body), before, "the content changed");
    }
}

// ================================================================= §6 ====

fn opts(keep_recent: usize, prune_batch: usize) -> CompressOpts {
    CompressOpts {
        obs_head: 200,
        obs_tail: 200,
        keep_recent,
        prune_batch,
    }
}

fn observation(i: usize) -> Value {
    json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": format!("t{i}"),
        "content": format!("observation {i} ").repeat(80)}]})
}

fn step(i: usize) -> Value {
    json!({"role": "assistant", "content": [{"type": "text", "text": format!("step {i}")}]})
}

fn transcript(observations: usize, o: CompressOpts) -> Transcript {
    let mut t = Transcript::new(json!({"role": "user", "content": "the task"}), o);
    for i in 0..observations {
        t.push(step(i));
        t.push(observation(i));
    }
    t
}

fn is_gist(m: &Value) -> bool {
    m["content"][0]["content"]
        .as_str()
        .is_some_and(|c| c.contains("earlier observation elided"))
}

fn observations(ms: &[Value]) -> Vec<&Value> {
    ms.iter()
        .filter(|m| m["content"][0]["type"] == "tool_result")
        .collect()
}

async fn no_summary(v: Vec<Value>) -> Vec<Value> {
    v
}

#[test]
fn s31_a_batch_is_due_at_keep_recent_plus_the_batch() {
    assert!(prune_due(20, 4, 16));
    assert!(!prune_due(19, 4, 16));
}

#[test]
fn s32_a_batch_point_collapses_all_but_the_newest() {
    let mut t = transcript(20, opts(4, 16));
    let sent = block_on(t.prepare(usize::MAX, no_summary)).messages;
    let obs = observations(&sent);
    assert_eq!(obs.len(), 20);
    assert!(
        obs[..16].iter().all(|m| is_gist(m)),
        "the 16 oldest are gists"
    );
    assert!(
        obs[16..].iter().all(|m| !is_gist(m)),
        "the newest 4 are whole"
    );
    // The next observation does not collapse the 17th: no batch is due yet.
    t.push(step(20));
    t.push(observation(20));
    let next = block_on(t.prepare(usize::MAX, no_summary)).messages;
    assert!(
        !is_gist(observations(&next)[16]),
        "collapsed between batches"
    );
}

#[test]
fn s33_between_batches_the_sent_transcript_only_grows() {
    let mut t = transcript(6, opts(4, 16));
    let at_n = block_on(t.prepare(usize::MAX, no_summary)).messages;
    t.push(step(6));
    t.push(observation(6));
    let at_n1 = block_on(t.prepare(usize::MAX, no_summary)).messages;
    assert!(
        observations(&at_n1).iter().all(|m| !is_gist(m)),
        "a gist before a batch was due"
    );
    assert!(at_n1.len() > at_n.len());
    for (a, b) in at_n.iter().zip(&at_n1) {
        assert_eq!(a.to_string(), b.to_string(), "an earlier message changed");
    }
}

#[test]
fn s34_the_overflow_summary_is_made_once_per_batch_point() {
    let calls = Arc::new(Mutex::new(0usize));
    let mut t = transcript(20, opts(4, 16));
    let summarize = |calls: Arc<Mutex<usize>>| {
        move |v: Vec<Value>| async move {
            *calls.lock().unwrap() += 1;
            let mut out = vec![
                v[0].clone(),
                json!({"role": "user", "content": "SUMMARY of the elided region"}),
            ];
            out.extend(v[v.len() - 8..].iter().cloned());
            out
        }
    };
    let first = block_on(t.prepare(1, summarize(calls.clone()))).messages;
    assert_eq!(*calls.lock().unwrap(), 1);
    let summary = first
        .iter()
        .find(|m| m["content"] == "SUMMARY of the elided region")
        .cloned()
        .expect("summary kept");
    for i in 21..24 {
        t.push(step(i));
        t.push(observation(i));
        let sent = block_on(t.prepare(1, summarize(calls.clone()))).messages;
        assert!(
            sent.iter().any(|m| m.to_string() == summary.to_string()),
            "the summary changed or left"
        );
    }
    assert_eq!(
        *calls.lock().unwrap(),
        1,
        "summarized again with no new batch point"
    );
}

#[test]
fn s35_clamp_and_gist_are_idempotent_and_steps_are_prefixes() {
    let o = opts(4, 16);
    for len in [0usize, 10, 431, 432, 433, 5000, 100_000] {
        let x = json!({"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t",
            "content": "é".repeat(len / 2) + &"z".repeat(len - len / 2)}]});
        let once = clamp_observation(&x, &o);
        assert_eq!(clamp_observation(&once, &o), once, "len {len}");
        let g = gist(&once);
        assert_eq!(gist(&g), g, "len {len}");
    }
    let mut t = transcript(3, o);
    let mut prev = block_on(t.prepare(usize::MAX, no_summary)).messages;
    let mut collapsed: Vec<Value> = Vec::new();
    for i in 3..40 {
        t.push(step(i));
        t.push(observation(i));
        let now = block_on(t.prepare(usize::MAX, no_summary)).messages;
        if !prune_due(
            observations(&prev).iter().filter(|m| !is_gist(m)).count() + 1,
            4,
            16,
        ) {
            for (a, b) in prev.iter().zip(&now) {
                assert_eq!(
                    a.to_string(),
                    b.to_string(),
                    "step {i} rewrote an earlier message"
                );
            }
        }
        for c in &collapsed {
            assert!(
                now.iter().any(|m| m.to_string() == c.to_string()),
                "a collapsed message changed"
            );
        }
        collapsed = now.iter().filter(|m| is_gist(m)).cloned().collect();
        prev = now;
    }
}

#[test]
fn s36_prune_due_is_exactly_the_rule() {
    for w in 0..60 {
        for k in 0..20 {
            for b in 1..30 {
                assert_eq!(prune_due(w, k, b), w > k && w - k >= b, "w={w} k={k} b={b}");
            }
        }
    }
}

// ================================================================= §7 ====

fn chat_reply(provider: &str) -> String {
    json!({"id": "c", "model": "m-r", "provider": provider,
           "choices": [{"message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}],
           "usage": {"prompt_tokens": 3, "completion_tokens": 1}})
    .to_string()
}

/// Send `n` requests of one run through a routing endpoint, pinning as the
/// run does. Returns the request bodies and the pin.
fn routed_run(n: usize, stub: &Stub) -> UpstreamPin {
    let mut pin = UpstreamPin::new();
    let mut sent = 0;
    while sent < n {
        sent += 1;
        let a = OpenAiCompatAdapter::new(String::new(), stub.url(), "m-r".into())
            .with_router(true)
            .with_upstream(pin.pinned().map(str::to_string));
        match block_on(a.complete(request(false, vec![user("hi")], vec![]))) {
            Ok(r) => pin.on_served(r.telemetry.get("upstream").map(String::as_str)),
            Err(_) => {
                if pin.on_failure() {
                    continue;
                }
            }
        }
    }
    pin
}

fn names_one(b: &Value, upstream: &str) -> bool {
    b["provider"]["order"] == json!([upstream]) && b["provider"]["allow_fallbacks"] == false
}

fn today_routing(b: &Value) -> bool {
    b["provider"]["allow_fallbacks"] == true && b["route"] == "fallback"
}

#[test]
fn s37_after_the_first_response_a_run_asks_for_that_upstream_alone() {
    let stub = Stub::start(Arc::new(|_, _| (200, chat_reply("X"))));
    let pin = routed_run(3, &stub);
    let b = stub.bodies();
    assert!(today_routing(&b[0]), "{}", b[0]);
    assert!(names_one(&b[1], "X") && names_one(&b[2], "X"), "{b:?}");
    assert_eq!(pin.switches(), 0);
}

#[test]
fn s38_a_failing_pinned_upstream_moves_once_to_todays_routing() {
    let stub = Stub::start(Arc::new(|n, _| {
        if n == 2 {
            (500, "{}".into())
        } else {
            (200, chat_reply("X"))
        }
    }));
    let pin = routed_run(3, &stub);
    let b = stub.bodies();
    assert!(names_one(&b[1], "X"), "{}", b[1]);
    assert!(
        today_routing(&b[2]),
        "the request after the failure: {}",
        b[2]
    );
    assert_eq!(pin.switches(), 1);
    let record = RunRecord {
        run_id: "r".into(),
        source: "hexa-do".into(),
        model: "m-r".into(),
        usage: RunUsage::default(),
        cost_usd: None,
        outcome: Outcome::Success,
        flags: vec![],
        upstream_switches: Some(pin.switches()),
    };
    assert_eq!(record.row(&today())["upstream_switches"], 1);
}

#[test]
fn s39_requests_outside_a_run_keep_todays_routing() {
    let stub = Stub::start(Arc::new(|_, _| (200, chat_reply("X"))));
    for _ in 0..2 {
        let a = OpenAiCompatAdapter::new(String::new(), stub.url(), "m-r".into()).with_router(true);
        block_on(a.complete(request(false, vec![user("hi")], vec![]))).unwrap();
    }
    let b = stub.bodies();
    assert!(
        today_routing(&b[1]) && b[1]["provider"]["order"] != json!(["X"]),
        "{}",
        b[1]
    );
    // Within a run, the second request is pinned.
    let stub2 = Stub::start(Arc::new(|_, _| (200, chat_reply("X"))));
    routed_run(2, &stub2);
    assert!(names_one(&stub2.bodies()[1], "X"));
}

#[test]
fn s40_a_run_moves_at_most_once() {
    let stub = Stub::start(Arc::new(|n, _| {
        if n >= 2 {
            (500, "{}".into())
        } else {
            (200, chat_reply("X"))
        }
    }));
    let pin = routed_run(6, &stub);
    assert_eq!(pin.switches(), 1);
    assert!(names_one(&stub.bodies()[1], "X"));
}

#[test]
fn s41_every_request_after_the_first_names_the_first_upstream() {
    for n in 2..7 {
        let stub = Stub::start(Arc::new(|_, _| (200, chat_reply("Y"))));
        routed_run(n, &stub);
        let b = stub.bodies();
        assert_eq!(b.len(), n);
        assert!(b[1..].iter().all(|x| names_one(x, "Y")), "{b:?}");
    }
}

// ================================================================= §8 ====

const RESULT_WITH_CACHE: &str = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":9,"total_cost_usd":0.31,"usage":{"input_tokens":40,"output_tokens":20,"cache_read_input_tokens":30000,"cache_creation_input_tokens":5000}}"#;

#[test]
fn s42_an_eval_scenario_records_its_cache_and_a_run_row() {
    let t = hexa_core::ports::usage_eval::parse_transcript(RESULT_WITH_CACHE).unwrap();
    let r = t.result.unwrap();
    assert_eq!(r.cache_read_tokens, Some(30000));
    assert_eq!(r.cache_write_tokens, Some(5000));
    let record = hexa_core::ports::usage_eval::eval_run_record(&r, "e-1", "m-test");
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("inference-log.jsonl");
    hexa_infer::spend::record_run_in(&log, &record);
    let runs = run_rows(&log);
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["source"], "hexa-eval");
    assert_eq!(runs[0]["turns"], 9);
    assert_eq!(runs[0]["cost_usd"], 0.31);
    assert_eq!(runs[0]["cache_read_tokens"], 30000);
}

#[test]
fn s43_a_result_without_cache_fields_has_none() {
    let line = r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2,"total_cost_usd":0.01,"usage":{"input_tokens":4,"output_tokens":2}}"#;
    let r = hexa_core::ports::usage_eval::parse_transcript(line)
        .unwrap()
        .result
        .unwrap();
    assert_eq!((r.cache_read_tokens, r.cache_write_tokens), (None, None));
    let with = hexa_core::ports::usage_eval::parse_transcript(RESULT_WITH_CACHE)
        .unwrap()
        .result
        .unwrap();
    assert_eq!(with.cache_write_tokens, Some(5000));
}

#[test]
fn s44_hexa_adds_no_cache_option_to_a_delegated_prompt() {
    let long = format!(
        "Mark the file. {}",
        "Keep every line exactly as it is. ".repeat(400)
    );
    let d = delegate(&answer("success", false, Some(1), 0.01, json!({})), None);
    let (o, _) = do_run(&d, &long, true, None);
    let args = d.args();
    assert!(
        args.contains(&long),
        "the prompt was pruned or changed\n{}",
        stderr(&o)
    );
    assert!(
        !args.contains("cache_control") && !args.to_lowercase().contains("--cache"),
        "{args}"
    );
    assert!(
        args.contains("--max-turns"),
        "the delegate is not capped: {args}"
    );
}

#[test]
fn s45_the_daily_budget_counts_an_eval_run_once() {
    let ts = today();
    let log = vec![
        json!({"model": "m-test", "input_tokens": 10, "output_tokens": 1, "cost_usd": 2.0, "source": "react",
               "run_id": "do-1", "ts": ts}),
        run_row("do-1", "hexa-do", Some(2.0), &ts, json!({})),
        run_row("ev-1", "hexa-eval", Some(0.5), &ts, json!({})),
    ];
    let spent =
        hexa_infer::spend_report::spent_since(&log, &hexa_infer::spend_report::start_of_today());
    assert!((spent - 2.5).abs() < 1e-9, "{spent}");
    assert!(hexa_infer::spend_report::budget_verdict(&log, Some(2.6)).is_ok());
    assert!(hexa_infer::spend_report::budget_verdict(&log, Some(2.5)).is_err());
}
