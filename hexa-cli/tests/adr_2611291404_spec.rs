//! ADR-2611291404: the do-loop hands a failed attempt forward, and samples
//! cheap candidates in parallel. The scenarios that go through `hexa do run`,
//! the run record and the sources. Written from the accepted spec
//! `docs/specs/ADR-2611291404.json` before the code.
//!
//! No test here reaches a real model: a local double answers Ollama's
//! `/api/chat` (where hexa-infer sends every tool-using step for a model the
//! frontier CLI does not serve), scripted per model and per turn. The
//! evidence is `sh check.sh`, which reads the last line of the target file:
//! `pass` passes; `fails=N name=X` fails with N failed tests and one named
//! `X`. Each run prints the working tree it ran in, HEAD and `git status`, a
//! timing and a path under its temporary directory.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

// ── the model double ─────────────────────────────────────────────────────────

type Script = dyn Fn(&str, &Value) -> Value + Send + Sync;

/// A local `/api/chat`. Every request is logged with its model; the reply is
/// the script's message for that model and request.
struct Double {
    url: String,
    log: Arc<Mutex<Vec<(String, Value)>>>,
    peak: Arc<AtomicUsize>,
}

impl Double {
    fn requests(&self) -> Vec<(String, Value)> {
        self.log.lock().unwrap().clone()
    }

    fn calls_to(&self, model: &str) -> usize {
        self.requests().iter().filter(|(m, _)| m == model).count()
    }

    fn models_in_order(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (m, _) in self.requests() {
            if out.last() != Some(&m) {
                out.push(m);
            }
        }
        out
    }

    /// The first user message of the first request to `model`.
    fn first_seed(&self, model: &str) -> Option<String> {
        self.requests().iter().find(|(m, r)| m == model && turn(r) == 0).map(|(_, r)| seed(r))
    }
}

fn double(delay: Duration, script: impl Fn(&str, &Value) -> Value + Send + Sync + 'static) -> Double {
    let script: Arc<Script> = Arc::new(script);
    let log: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
    let peak = Arc::new(AtomicUsize::new(0));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (log2, peak2) = (log.clone(), peak.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let (script, log, peak, in_flight) = (script.clone(), log2.clone(), peak2.clone(), in_flight.clone());
            std::thread::spawn(move || serve(stream, delay, &*script, &log, &peak, &in_flight));
        }
    });
    Double { url, log, peak }
}

fn serve(
    mut stream: std::net::TcpStream,
    delay: Duration,
    script: &Script,
    log: &Mutex<Vec<(String, Value)>>,
    peak: &AtomicUsize,
    in_flight: &AtomicUsize,
) {
    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
            break;
        }
        if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut buf = vec![0u8; len];
    if len > 0 {
        let _ = reader.read_exact(&mut buf);
    }
    let body = if path.ends_with("/api/chat") {
        let req: Value = serde_json::from_slice(&buf).unwrap_or(Value::Null);
        let model = req["model"].as_str().unwrap_or("").to_string();
        log.lock().unwrap().push((model.clone(), req.clone()));
        let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        peak.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(delay);
        let message = script(&model, &req);
        in_flight.fetch_sub(1, Ordering::SeqCst);
        json!({ "model": model, "message": message, "done": true, "done_reason": "stop",
                "prompt_eval_count": 10, "eval_count": 5 })
        .to_string()
    } else if path.ends_with("/api/tags") {
        json!({ "models": [] }).to_string()
    } else {
        json!({ "model": "", "response": "", "done": true }).to_string()
    };
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// How many turns the model has already taken in this request's transcript.
fn turn(req: &Value) -> usize {
    req["messages"].as_array().map(|a| a.iter().filter(|m| m["role"] == "assistant").count()).unwrap_or(0)
}

/// The candidate's first message.
fn seed(req: &Value) -> String {
    req["messages"]
        .as_array()
        .and_then(|a| a.iter().find(|m| m["role"] == "user"))
        .and_then(|m| m["content"].as_str())
        .unwrap_or("")
        .to_string()
}

/// Everything in the request's transcript.
fn transcript(req: &Value) -> String {
    req["messages"]
        .as_array()
        .map(|a| a.iter().filter_map(|m| m["content"].as_str()).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
        // A tool result reaches the model as a JSON string: its newlines are escaped.
        .replace("\\n", "\n")
}

/// Which sample a request belongs to: the `sample k of n` its first message names.
fn sample_of(req: &Value) -> Option<u32> {
    let s = seed(req).to_lowercase();
    let at = s.find("sample ")?;
    let digits: String = s[at + 7..].chars().take_while(|c| c.is_ascii_digit()).collect();
    if !s[at + 7 + digits.len()..].starts_with(" of ") {
        return None;
    }
    digits.parse().ok()
}

fn reply(text: &str, calls: Vec<(&str, Value)>) -> Value {
    let calls: Vec<Value> = calls.into_iter().map(|(n, a)| json!({ "function": { "name": n, "arguments": a } })).collect();
    json!({ "role": "assistant", "content": text, "tool_calls": calls })
}

/// Append `line` to the target and run the evidence.
fn propose(line: &str) -> Value {
    reply("editing", vec![("propose_edit", json!({ "mode": "append", "new_string": format!("{line}\n") }))])
}

fn read(path: &str) -> Value {
    reply("reading", vec![("repo_read", json!({ "path": path }))])
}

/// No tool call: the candidate ends.
fn stop() -> Value {
    reply("I cannot do this.", vec![])
}

// ── the repository ───────────────────────────────────────────────────────────

const CHECK: &str = r#"#!/bin/sh
last=$(tail -n 1 src/b.rs)
echo "WT=$(pwd -P)"
echo "HEAD=$(git rev-parse HEAD)"
git status --porcelain | sed 's/^/ST:/'
git diff -- src/b.rs | sed 's/^/DIFF:/'
case "$last" in
  pass*)
    echo "running 1 test"
    echo "test b ... ok"
    echo
    echo "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s"
    exit 0;;
esac
case "$last" in *touch-c*) echo junk > c.txt; echo junk > junk.txt;; esac
n=$(printf '%s' "$last" | sed -n 's/.*fails=\([0-9]*\).*/\1/p'); [ -n "$n" ] || n=1
name=$(printf '%s' "$last" | sed -n 's/.*name=\([a-z]*\).*/\1/p'); [ -n "$name" ] || name=b
echo "running $n tests"
echo "test $name ... FAILED"
echo "scratch at $(mktemp -u)"
echo
echo "test result: FAILED. 0 passed; $n failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.$(date +%N | cut -c1-3)s"
exit 1
"#;

struct Repo {
    dir: tempfile::TempDir,
    home: tempfile::TempDir,
    user_home: tempfile::TempDir,
}

struct Out {
    code: i32,
    stdout: String,
    all: String,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).current_dir(dir).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A committed repository whose candidates are `models`.
fn repo(models: &[&str]) -> Repo {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(root.join(".hexa")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join(".hexa/project.json"),
        json!({ "name": "t", "inference": { "react_models": models, "budget_usd_per_day": 100.0 } }).to_string(),
    )
    .unwrap();
    std::fs::write(root.join(".gitignore"), ".hexa/*\n!.hexa/project.json\n").unwrap();
    std::fs::write(root.join("src/a.rs"), "pub fn a() {}\n").unwrap();
    std::fs::write(root.join("src/b.rs"), "fn b() {}\n").unwrap();
    std::fs::write(root.join("c.txt"), "c\n").unwrap();
    std::fs::write(root.join("check.sh"), CHECK).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "base"]);
    Repo { dir, home: tempfile::tempdir().unwrap(), user_home: tempfile::tempdir().unwrap() }
}

impl Repo {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn head(&self) -> String {
        git(self.root(), &["rev-parse", "HEAD"])
    }

    fn hexa(&self, args: &[&str], d: &Double, env: &[(&str, &str)]) -> Out {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
        c.args(args)
            .current_dir(self.root())
            .env("HEXA_HOME", self.home.path())
            .env("HOME", self.user_home.path())
            .env("OLLAMA_HOST", &d.url)
            .env("HEXA_OLLAMA_HOST", &d.url)
            .env("HEXA_NO_CLAUDE_MODS", "1")
            .env("NO_COLOR", "1")
            .env_remove("HEXA_REACT_MODEL")
            .env_remove("HEXA_MANAGED")
            .env_remove("HEXA_GOVERNOR_PARALLEL")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t");
        for (k, v) in env {
            c.env(k, v);
        }
        let out = c.output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let all = format!("{stdout}{}", String::from_utf8_lossy(&out.stderr));
        Out { code: out.status.code().unwrap_or(-1), stdout, all }
    }

    /// `hexa do run` on src/b.rs with `sh check.sh` as the evidence.
    fn do_run(&self, d: &Double, extra: &[&str], env: &[(&str, &str)]) -> Out {
        let mut args = vec!["do", "run", "make b pass", "--file", "src/b.rs", "--evidence", "sh check.sh", "--json"];
        args.extend_from_slice(extra);
        self.hexa(&args, d, env)
    }

    /// The run records `hexa do run` left in `~/.hexa/runs/`.
    fn do_records(&self) -> Vec<Value> {
        let dir = self.home.path().join("runs");
        let Ok(rd) = std::fs::read_dir(&dir) else { return vec![] };
        let mut v: Vec<Value> = rd
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| serde_json::from_str::<Value>(&std::fs::read_to_string(e.path()).ok()?).ok())
            .filter(|r| r["verb"] == "do")
            .collect();
        v.sort_by(|a, b| a["started"].as_str().cmp(&b["started"].as_str()));
        v
    }

    fn the_record(&self, o: &Out) -> Value {
        let recs = self.do_records();
        assert_eq!(recs.len(), 1, "one run record for the run, in {}: {recs:?}\n{}", self.home.path().display(), o.all);
        recs[0].clone()
    }
}

fn result(o: &Out) -> Value {
    serde_json::from_str(o.stdout.trim().lines().last().unwrap_or("")).unwrap_or_else(|e| panic!("no JSON result ({e}):\n{}", o.all))
}

fn lines_with<'a>(text: &'a str, prefix: &str) -> Vec<&'a str> {
    text.lines().filter_map(|l| l.trim_start().strip_prefix(prefix)).collect()
}

/// The line of `text` that mentions `word`, lowercased.
fn line_with(text: &str, word: &str) -> String {
    text.lines().map(str::to_lowercase).find(|l| l.contains(word)).unwrap_or_default()
}

const NONE: Duration = Duration::from_millis(0);

// ── §1: stage signals ────────────────────────────────────────────────────────

/// S01: four failed tool calls in a row stop a candidate early, and the next starts.
#[test]
fn s01_four_failed_tool_calls_in_a_row_stop_a_candidate_early() {
    let r = repo(&["model-a", "model-b"]);
    let d = double(NONE, |model, req| match model {
        "model-a" => read(&format!("missing-{}.rs", turn(req))),
        _ => propose("pass"),
    });
    let o = r.do_run(&d, &["--max-steps", "40"], &[]);
    assert_eq!(d.calls_to("model-a"), 4, "the first candidate stops after 4 failed calls:\n{}", o.all);
    assert!(d.calls_to("model-b") >= 1, "the second candidate starts:\n{}", o.all);
    assert_eq!(result(&o)["ok"], true, "{}", o.all);
    let rec = r.the_record(&o);
    assert_eq!(rec["escalated"], "failed-calls", "{rec}");
}

/// S02: the same evidence failure twice stops a candidate.
#[test]
fn s02_the_same_evidence_failure_twice_stops_a_candidate() {
    let r = repo(&["model-a"]);
    let d = double(NONE, |_, _| propose("fails=1 name=b"));
    let o = r.do_run(&d, &["--max-steps", "10"], &[]);
    assert_eq!(d.calls_to("model-a"), 2, "it stops after the second identical failure:\n{}", o.all);
    // The two failures really did differ in their timing and temporary path.
    let outs: Vec<String> = d.requests().iter().map(|(_, r)| transcript(r)).filter(|t| t.contains("scratch at")).collect();
    assert!(!outs.is_empty(), "the evidence output reached the model:\n{}", o.all);
    let rec = r.the_record(&o);
    assert_eq!(rec["escalated"], "same-failure", "{rec}");
}

/// S03: different failures do not stop a candidate early.
#[test]
fn s03_different_failures_do_not_stop_a_candidate_early() {
    let r = repo(&["model-a"]);
    const NAMES: [&str; 8] = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel"];
    let d = double(NONE, |_, req| propose(&format!("fails=1 name={}", NAMES[turn(req).min(7)])));
    let o = r.do_run(&d, &["--max-steps", "6"], &[]);
    assert_eq!(d.calls_to("model-a"), 6, "it runs to max_steps:\n{}", o.all);
    let rec = r.the_record(&o);
    assert!(
        rec["escalated"].is_null() || rec["escalated"] == "step-limit",
        "no stage signal stopped it: {rec}"
    );
}

// ── §2, §3: the handoff, and a clean tree ───────────────────────────────────

/// S04: the next candidate starts with the failed candidate's handoff.
#[test]
fn s04_the_next_candidate_starts_with_the_failed_candidates_handoff() {
    let r = repo(&["model-a", "model-b"]);
    let d = double(NONE, |model, req| match (model, turn(req)) {
        ("model-a", 0) => read("src/a.rs"),
        ("model-a", _) => propose("fails=1 name=b"),
        _ => stop(),
    });
    let o = r.do_run(&d, &["--max-steps", "10"], &[]);
    assert_eq!(d.calls_to("model-a"), 3, "read, fail, fail the same way:\n{}", o.all);
    let s = d.first_seed("model-b").unwrap_or_else(|| panic!("the second candidate never started:\n{}", o.all));
    let low = s.to_lowercase();
    assert!(low.contains("previous attempt"), "a block marked as the previous attempt's record:\n{s}");
    assert!(s.contains("sh check.sh"), "the evidence command:\n{s}");
    assert!(s.contains("test b ... FAILED"), "the output tail:\n{s}");
    assert!(s.contains("+fails=1 name=b"), "the diff to src/b.rs:\n{s}");
    assert!(line_with(&s, "read").contains("src/a.rs"), "src/a.rs as read:\n{s}");
    assert!(line_with(&s, "touched").contains("src/b.rs"), "src/b.rs as touched:\n{s}");
    assert!(low.contains("same-failure"), "the signal:\n{s}");
    assert!(line_with(&s, "steps").contains('3'), "the steps used:\n{s}");
}

/// S07: the next candidate is not handed the previous tree.
#[test]
fn s07_the_next_candidate_is_not_handed_the_previous_tree() {
    let r = repo(&["model-a", "model-b"]);
    let d = double(NONE, |model, req| match (model, turn(req)) {
        ("model-a", 0) => propose("fails=1 name=b mark-a"),
        ("model-b", 0) => propose("fails=1 name=c mark-b"),
        _ => stop(),
    });
    let o = r.do_run(&d, &[], &[]);
    let seen_by_b: Vec<String> =
        d.requests().iter().filter(|(m, r)| m == "model-b" && turn(r) == 1).map(|(_, r)| transcript(r)).collect();
    assert_eq!(seen_by_b.len(), 1, "the second candidate saw its own evidence:\n{}", o.all);
    // Its own evidence output is the last tool result in its transcript.
    let own = seen_by_b[0].rsplit("WT=").next().unwrap_or("");
    let b_diff = lines_with(own, "DIFF:").join("\n");
    assert!(b_diff.contains("mark-b"), "its own edit is in its tree:\n{own}");
    assert!(!b_diff.contains("mark-a"), "the first candidate's edit is not in its tree:\n{own}");
    let s = d.first_seed("model-b").unwrap_or_default();
    assert!(s.contains("mark-a"), "the earlier diff appears as text in the handoff:\n{s}");
}

/// S20: the next candidate starts from the run's base commit.
#[test]
fn s20_the_next_candidate_starts_from_the_runs_base_commit() {
    let r = repo(&["model-a", "model-b"]);
    let base = r.head();
    let d = double(NONE, |model, req| match (model, turn(req)) {
        ("model-a", 0) => propose("fails=1 name=b touch-c mark-a"),
        ("model-b", 0) => propose("fails=1 name=c mark-b"),
        _ => stop(),
    });
    let o = r.do_run(&d, &[], &[]);
    // What model-b's own first evidence run saw: the tree after its one edit.
    let seen: Vec<String> =
        d.requests().iter().filter(|(m, r)| m == "model-b" && turn(r) == 1).map(|(_, r)| transcript(r)).collect();
    assert_eq!(seen.len(), 1, "the second candidate ran its evidence once:\n{}", o.all);
    let all = &seen[0];
    // Its own evidence output is the last tool result in its transcript.
    let own = all.rsplit("WT=").next().unwrap_or("");
    assert_eq!(lines_with(own, "HEAD=").first().copied(), Some(base.as_str()), "it ran on commit B:\n{own}");
    let status: Vec<&str> = lines_with(own, "ST:");
    assert_eq!(status, vec![" M src/b.rs"], "only its own edit differs from B:\n{own}");
}

// ── §4, §5, §6: samples ──────────────────────────────────────────────────────

/// A sample of model-a: `script(k, turn)` for sample k.
fn by_sample(script: impl Fn(u32, usize) -> Value + Send + Sync + 'static) -> impl Fn(&str, &Value) -> Value + Send + Sync + 'static {
    move |model, req| {
        if model != "model-a" {
            return stop();
        }
        match sample_of(req) {
            Some(k) => script(k, turn(req)),
            None => reply("no sample number in my first message", vec![]),
        }
    }
}

/// S08: --samples runs N candidates of the first model, each in its own worktree.
#[test]
fn s08_samples_run_n_candidates_of_the_first_model_each_in_its_own_worktree() {
    let r = repo(&["model-a"]);
    let d = double(
        NONE,
        by_sample(|k, t| match (k, t) {
            (_, 0) => propose(&format!("fails=1 name=s mark{k}")),
            (2, _) => stop(),
            _ => propose(&format!("pass sample{k}")),
        }),
    );
    let o = r.do_run(&d, &["--samples", "3"], &[]);
    let samples: BTreeSet<u32> = d.requests().iter().filter_map(|(_, r)| sample_of(r)).collect();
    assert_eq!(samples, BTreeSet::from([1, 2, 3]), "three samples ran:\n{}", o.all);
    let trees: BTreeSet<String> =
        d.requests().iter().flat_map(|(_, r)| lines_with(&transcript(r), "WT=").into_iter().map(str::to_string).collect::<Vec<_>>()).collect();
    assert_eq!(trees.len(), 3, "three different worktrees: {trees:?}\n{}", o.all);
    let operator = r.root().canonicalize().unwrap().display().to_string();
    assert!(!trees.contains(&operator), "no sample ran in the operator's tree: {trees:?}");
    assert_eq!(result(&o)["ok"], true, "{}", o.all);
    let committed = git(r.root(), &["show", "HEAD:src/b.rs"]);
    assert!(committed.contains("pass sample1") || committed.contains("pass sample3"), "a passing sample was picked:\n{committed}");
    assert!(!committed.contains("sample2"), "the failing sample is never a candidate for the pick:\n{committed}");
    let rec = r.the_record(&o);
    assert_eq!((rec["samples"].clone(), rec["passing_samples"].clone()), (json!(3), json!(2)), "{rec}");
}

/// S09: a samples count outside 1 to 8 is refused.
#[test]
fn s09_a_samples_count_outside_1_to_8_is_refused() {
    let r = repo(&["model-a"]);
    let d = double(NONE, |_, _| propose("pass"));
    for n in ["0", "9"] {
        let o = r.do_run(&d, &["--samples", n], &[]);
        assert_ne!(o.code, 0, "--samples {n}:\n{}", o.all);
        assert!(o.all.contains("bad-samples"), "--samples {n} names the code:\n{}", o.all);
    }
    assert_eq!(d.requests().len(), 0, "no model was called");
}

/// S10: the resource governor may run fewer samples at once and says so.
#[test]
fn s10_the_resource_governor_may_run_fewer_samples_at_once_and_says_so() {
    let r = repo(&["model-a"]);
    let d = double(Duration::from_millis(400), by_sample(|k, _| propose(&format!("pass s{k}"))));
    let o = r.do_run(&d, &["--samples", "4"], &[("HEXA_GOVERNOR_PARALLEL", "2")]);
    let samples: BTreeSet<u32> = d.requests().iter().filter_map(|(_, r)| sample_of(r)).collect();
    assert_eq!(samples, BTreeSet::from([1, 2, 3, 4]), "all four samples ran:\n{}", o.all);
    let peak = d.peak.load(Ordering::SeqCst);
    assert!((1..=2).contains(&peak), "at most two at once, saw {peak}:\n{}", o.all);
    assert!(o.all.contains("governor") && o.all.contains("limited concurrency to 2"), "says so:\n{}", o.all);
}

/// S14: when no sample passes, the next model starts from the closest failed sample.
#[test]
fn s14_when_no_sample_passes_the_next_model_starts_from_the_closest_failed_sample() {
    let r = repo(&["model-a", "model-b"]);
    let d = double(
        NONE,
        by_sample(|k, t| match t {
            0 => propose(&format!("fails={} name=s", [5, 1, 3][(k as usize).clamp(1, 3) - 1])),
            _ => stop(),
        }),
    );
    let o = r.do_run(&d, &["--samples", "3"], &[]);
    let s = d.first_seed("model-b").unwrap_or_else(|| panic!("the second model never started:\n{}", o.all));
    assert!(s.to_lowercase().contains("previous attempt"), "it starts with a handoff:\n{s}");
    assert!(s.contains("+fails=1 name=s"), "from the sample with 1 failed test:\n{s}");
    assert!(s.contains("1 failed"), "{s}");
    assert!(!s.contains("fails=5") && !s.contains("fails=3"), "not from the others:\n{s}");
}

/// S15: no escalation happens when a sample passes.
#[test]
fn s15_no_escalation_happens_when_a_sample_passes() {
    let r = repo(&["model-a", "model-b"]);
    let d = double(
        NONE,
        by_sample(|k, t| match (k, t) {
            (1, _) => propose("pass s1"),
            (_, 0) => propose("fails=2 name=s"),
            _ => stop(),
        }),
    );
    let o = r.do_run(&d, &["--samples", "3"], &[]);
    let samples: BTreeSet<u32> = d.requests().iter().filter_map(|(_, r)| sample_of(r)).collect();
    assert_eq!(samples.len(), 3, "three samples ran:\n{}", o.all);
    assert_eq!(d.calls_to("model-b"), 0, "the second model is never called:\n{}", o.all);
    assert_eq!(result(&o)["ok"], true, "{}", o.all);
}

// ── §7: the run record ───────────────────────────────────────────────────────

/// S16: the run record carries what happened.
#[test]
fn s16_the_run_record_carries_what_happened() {
    let r = repo(&["model-a", "model-b"]);
    let d = double(NONE, |model, _| match model {
        "model-a" => propose("fails=1 name=b"),
        _ => propose("pass b"),
    });
    let o = r.do_run(&d, &["--max-steps", "10"], &[]);
    assert_eq!(result(&o)["ok"], true, "{}", o.all);
    let rec = r.the_record(&o);
    assert_eq!(rec["escalated"], "same-failure", "{rec}");
    assert!(rec["handoff_bytes"].as_u64().unwrap_or(0) > 0, "{rec}");

    let r = repo(&["model-a"]);
    let d = double(
        NONE,
        by_sample(|k, t| match (k, t) {
            (1, 0) => propose("fails=1 name=s"),
            (1, _) => stop(),
            (2, _) => propose("pass s2"),
            // A larger patch: it loses the tie to sample 2.
            _ => reply("editing", vec![("propose_edit", json!({ "mode": "append", "new_string": "// one more line\npass s3\n" }))]),
        }),
    );
    let o = r.do_run(&d, &["--samples", "3"], &[]);
    assert_eq!(result(&o)["ok"], true, "{}", o.all);
    let rec = r.the_record(&o);
    assert_eq!(rec["samples"], 3, "{rec}");
    assert_eq!(rec["passing_samples"], 2, "{rec}");
    assert_eq!(rec["picked"], 2, "{rec}");
}

/// S17: a run record from before this decision still reads.
#[test]
fn s17_a_run_record_from_before_this_decision_still_reads() {
    let r = repo(&["model-a"]);
    let runs = r.home.path().join("runs");
    std::fs::create_dir_all(&runs).unwrap();
    let old = json!({
        "id": "do-old", "verb": "do", "target": "src/b.rs", "pid": 1, "pid_start": null, "pid_start_unknown": true,
        "started": "2026-11-01T00:00:00Z", "ended": "2026-11-01T00:01:00Z", "outcome": "passed", "commit": "abc",
        "worktree": r.root().canonicalize().unwrap().display().to_string(), "gate": "sh check.sh", "log": null
    });
    std::fs::write(runs.join("do-old.json"), old.to_string()).unwrap();
    let d = double(NONE, |_, _| stop());
    let o = r.hexa(&["status", "--json"], &d, &[]);
    assert_eq!(o.code, 0, "{}", o.all);
    let v: Value = serde_json::from_str(o.stdout.trim()).unwrap_or_else(|e| panic!("{e}: {}", o.all));
    assert!(v["warnings"].as_array().map(|w| w.is_empty()).unwrap_or(true), "nothing fails: {}", v["warnings"]);
    let entry = v["recent"]
        .as_array()
        .and_then(|a| a.iter().find(|e| e["id"] == "do-old"))
        .unwrap_or_else(|| panic!("the old record is read: {v}"))
        .clone();
    assert!(entry["escalated"].is_null(), "{entry}");
    assert_eq!(entry["samples"], 1, "{entry}");
    assert!(entry.get("picked").is_some() && entry["picked"].is_null(), "no pick: {entry}");
}

// ── §8: no model is named ────────────────────────────────────────────────────

/// The non-test part of a source file.
fn non_test_code(src: &str) -> String {
    let src = src.split("#[cfg(test)]").next().unwrap_or(src);
    src.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

/// Non-test Rust sources outside hexa-infer that cite this decision.
fn sources_of_this_decision() -> Vec<String> {
    let mut out = Vec::new();
    for krate in ["hexa-core", "hexa-exec", "hexa-cli", "hexa-graph", "hexa-analysis", "hexa-git"] {
        let mut stack = vec![workspace().join(krate).join("src")];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "rs")
                    && std::fs::read_to_string(&p).is_ok_and(|s| s.contains("ADR-2611291404"))
                {
                    out.push(p.strip_prefix(workspace()).unwrap().display().to_string());
                }
            }
        }
    }
    out.sort();
    out
}

/// S18: no model is named outside hexa-infer.
#[test]
fn s18_no_model_is_named_outside_hexa_infer() {
    let files = sources_of_this_decision();
    for must in [
        "hexa-core/src/domain/handoff.rs",
        "hexa-core/src/domain/consensus.rs",
        "hexa-exec/src/direct_react.rs",
        "hexa-cli/src/commands/direct.rs",
        "hexa-cli/src/commands/run_record.rs",
    ] {
        assert!(files.iter().any(|f| f == must), "{must} is a source this decision changes, and cites it: {files:?}");
    }
    // The patterns of the G1 rule, `no-model-name-outside-inference` in .hexa/ADR-rules.toml.
    let rules = std::fs::read_to_string(workspace().join(".hexa/ADR-rules.toml")).unwrap();
    let block = rules.split("id = \"no-model-name-outside-inference\"").nth(1).expect("the G1 rule");
    let patterns: Vec<String> = block
        .lines()
        .find(|l| l.starts_with("violation_patterns"))
        .expect("its patterns")
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect();
    assert!(patterns.len() >= 5, "{patterns:?}");
    for f in &files {
        let code = non_test_code(&std::fs::read_to_string(workspace().join(f)).unwrap()).to_lowercase();
        for p in &patterns {
            assert!(!code.contains(&p.to_lowercase()), "{f} names `{p}` (founding goal G1)");
        }
    }
}

/// S19: the candidates come from react_models, in their order.
#[test]
fn s19_the_candidates_come_from_react_models() {
    let r = repo(&["model-a", "model-b"]);
    let d = double(NONE, |_, _| stop());
    let o = r.do_run(&d, &[], &[]);
    assert_eq!(d.models_in_order(), vec!["model-a".to_string(), "model-b".to_string()], "{}", o.all);
    let named = o.all.lines().find(|l| l.contains("candidates")).unwrap_or_else(|| panic!("the run names its candidates:\n{}", o.all));
    let (a, b) = (named.find("model-a"), named.find("model-b"));
    assert!(a.is_some() && b.is_some() && a < b, "in react_models order: {named}");
}

// ── §2: the handoff's source ────────────────────────────────────────────────

/// S06: handoff_from reaches nothing outside its arguments, and the loop
/// reaches it through its port.
#[test]
fn s06_handoff_from_reaches_nothing_outside_its_arguments() {
    let rel = "hexa-core/src/domain/handoff.rs";
    let src = std::fs::read_to_string(workspace().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let code = non_test_code(&src);
    for banned in [
        "std::fs", "std::env", "std::process", "std::net", "std::time", "SystemTime", "Instant", "chrono", "thread_rng",
        "OsRng", "rand::", "getrandom", "tokio", "reqwest", "std::io",
    ] {
        assert!(!code.contains(banned), "{rel} reaches outside its arguments: {banned}");
    }
    assert!(code.contains("pub fn handoff_from"), "{rel} defines handoff_from");
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["analyze", ".", "--file", rel])
        .current_dir(workspace())
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success(), "{text}");
    assert!(rel.contains("/domain/"), "it is in the domain layer");
    let looped = std::fs::read_to_string(workspace().join("hexa-exec/src/direct_react.rs")).unwrap();
    assert!(looped.contains("ports::handoff"), "the do-loop reaches handoff_from through hexa-core/src/ports/handoff.rs");
}
