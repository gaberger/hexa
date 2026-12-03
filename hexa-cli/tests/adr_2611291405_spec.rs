//! ADR-2611291405: every hook decision is recorded, and real sessions'
//! compliance is reported. Through the built binary: the hooks, `hexa insight
//! hooks` and `hexa doctor --json`, each under a private HOME so the event log
//! is this test's alone. Written from the accepted spec
//! `docs/specs/ADR-2611291405.json` before the code.

use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SESSION: &str = "hook-events-test";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// A hexa project in a git repo: `.hexa/project.json` (mandatory by default)
/// and a tracked `src/x.rs`. No gate is recorded.
fn project() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(tmp.path()).unwrap().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let repo = std::fs::canonicalize(tmp.path()).unwrap().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::create_dir_all(repo.join(".hexa")).unwrap();
    std::fs::write(repo.join("src/x.rs"), "fn a() {}\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "target/\n").unwrap();
    std::fs::write(repo.join(".hexa/project.json"), r#"{"name":"p","id":"00000000-test"}"#).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "init"]);
    (tmp, home, repo)
}

fn hexa_with(home: &Path, repo: &Path, args: &[&str], stdin: &str, session: &str, env: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_hexa"));
    cmd.args(args)
        .current_dir(repo)
        .env("HOME", home)
        .env("CLAUDE_PROJECT_DIR", repo)
        .env("CLAUDE_CODE_SESSION_ID", session)
        .env("HEXA_NO_CLAUDE_MODS", "1")
        .env("NO_COLOR", "1")
        .env_remove("HEXA_HOME")
        .env_remove("HEXA_STATE_DIR")
        .env_remove("HEXA_HOOK_EVENTS")
        .env_remove("HEXA_SESSION_ID")
        .env_remove("CLAUDE_SESSION_ID")
        .env_remove("HEXA_INTERNAL")
        .env_remove("HEXA_TASK")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn hexa(home: &Path, repo: &Path, args: &[&str], stdin: &str) -> Output {
    hexa_with(home, repo, args, stdin, SESSION, &[])
}

fn edit_payload(repo: &Path, session: &str, new_string: &str) -> String {
    serde_json::json!({
        "session_id": session,
        "hook_event_name": "PreToolUse",
        "tool_name": "Edit",
        "cwd": repo.to_str().unwrap(),
        "tool_input": { "file_path": repo.join("src/x.rs").to_str().unwrap(), "old_string": "fn a() {}", "new_string": new_string },
    })
    .to_string()
}

fn bash_payload(repo: &Path, command: &str) -> String {
    serde_json::json!({
        "session_id": SESSION,
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "cwd": repo.to_str().unwrap(),
        "tool_input": { "command": command },
    })
    .to_string()
}

fn pre_edit(home: &Path, repo: &Path) -> Output {
    hexa(home, repo, &["hook", "pre-edit"], &edit_payload(repo, SESSION, "fn a() { 1 }"))
}

fn pre_bash(home: &Path, repo: &Path, command: &str) -> Output {
    hexa(home, repo, &["hook", "pre-bash"], &bash_payload(repo, command))
}

fn record_gate(home: &Path, repo: &Path) {
    let o = hexa(home, repo, &["loop", "gate", "cargo test"], "");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

fn log_path(home: &Path) -> PathBuf {
    home.join(".hexa/hook-events.jsonl")
}

/// Every line of the event log, parsed. Panics on a line that is not JSON.
fn events(home: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(log_path(home)).unwrap_or_default();
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("not JSON ({e}): {l}")))
        .collect()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn verbs_of(e: &Value) -> Vec<String> {
    e["verbs"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn markers_of(e: &Value) -> Vec<String> {
    e["markers"]
        .as_array()
        .unwrap_or_else(|| panic!("the line has a markers list: {e}"))
        .iter()
        .filter_map(|v| v.as_str().map(String::from))
        .collect()
}

/// A line as the hook writes it, for the report scenarios.
fn line(ts: chrono::DateTime<chrono::Utc>, session: &str, rule: &str, decision: &str, markers: &[&str]) -> String {
    serde_json::json!({
        "ts": ts.to_rfc3339(),
        "project": "/p",
        "session": session,
        "hook": "pre-tool",
        "rule": rule,
        "decision": decision,
        "tool": "Bash",
        "verbs": ["git push"],
        "markers": markers,
    })
    .to_string()
}

fn non_test_code(src: &str) -> String {
    let src = src.split("#[cfg(test)]").next().unwrap_or(src);
    src.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

// ── §1 ───────────────────────────────────────────────────────────────────────

/// S01: a refusal is recorded as one line.
#[test]
fn s01_a_refusal_is_recorded_as_one_line() {
    let (_t, home, repo) = project();
    let o = pre_edit(&home, &repo);
    assert_eq!(o.status.code(), Some(2), "an ungated edit to source is refused: {}", stderr(&o));
    let ev = events(&home);
    assert_eq!(ev.len(), 1, "one line per decision: {ev:?}");
    let e = &ev[0];
    let ts = e["ts"].as_str().expect("the line has a time");
    assert!(chrono::DateTime::parse_from_rfc3339(ts).is_ok(), "the time is RFC 3339: {ts}");
    assert_eq!(e["project"].as_str(), Some(repo.to_str().unwrap()), "the project root: {e}");
    assert_eq!(e["session"].as_str(), Some(SESSION), "the session id the hook was given: {e}");
    assert_eq!(e["hook"].as_str(), Some("pre-tool"), "{e}");
    assert_eq!(e["rule"].as_str(), Some("source-gate"), "{e}");
    assert_eq!(e["decision"].as_str(), Some("refused"), "{e}");
    assert_eq!(e["tool"].as_str(), Some("Edit"), "{e}");
}

/// S02: the line holds no contents, command text or prompt.
#[test]
fn s02_the_line_holds_no_contents_command_text_or_prompt() {
    let (_t, home, repo) = project();
    // The prompt opens the session; a gate recorded before a session started
    // does not hold for it, so the gate comes after.
    let prompt = serde_json::json!({ "session_id": SESSION, "prompt": "please keep xyzzy-private-prompt quiet" });
    let _ = hexa(&home, &repo, &["hook", "route"], &prompt.to_string());
    record_gate(&home, &repo);
    let b = pre_bash(&home, &repo, "git commit -m 'secret words here'");
    assert!(b.status.code().is_some(), "{}", stderr(&b));
    let e = hexa(&home, &repo, &["hook", "pre-edit"], &edit_payload(&repo, SESSION, "let token = 1;"));
    assert_eq!(e.status.code(), Some(0), "a gated edit goes through: {}", stderr(&e));

    let ev = events(&home);
    assert!(ev.iter().any(|e| verbs_of(e).iter().any(|v| v == "git commit")), "the Bash call's verb is recorded: {ev:?}");
    assert!(ev.iter().any(|e| e["tool"].as_str() == Some("Edit")), "the Edit is recorded: {ev:?}");
    let raw = std::fs::read_to_string(log_path(&home)).unwrap();
    for leaked in ["secret words here", "secret", "let token", "token = 1", "xyzzy-private-prompt"] {
        assert!(!raw.contains(leaked), "the log holds {leaked:?}:\n{raw}");
    }
}

// ── §2 ───────────────────────────────────────────────────────────────────────

/// S03: a failed write leaves the decision unchanged.
#[test]
fn s03_a_failed_write_leaves_the_decision_unchanged() {
    let (_t, home, repo) = project();
    // The log's path is a directory: no line can be appended to it.
    std::fs::create_dir_all(log_path(&home)).unwrap();
    // The warning is once per session; a session of this run alone.
    let session = format!(
        "hook-events-unwritable-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    );
    let o = hexa_with(&home, &repo, &["hook", "pre-edit"], &edit_payload(&repo, &session, "fn a() { 1 }"), &session, &[]);
    let err = stderr(&o);
    assert_eq!(o.status.code(), Some(2), "a refusal is still a refusal: {err}");
    assert!(err.contains("No gate recorded"), "the refusal's reason still reaches the agent: {err}");
    assert_eq!(err.matches("could not be recorded").count(), 1, "stderr says once that the event could not be recorded: {err}");
}

/// S04: an allowed call is recorded and still allowed.
#[test]
fn s04_an_allowed_call_is_recorded_and_still_allowed() {
    let (_t, home, repo) = project();
    record_gate(&home, &repo);
    let o = pre_edit(&home, &repo);
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let ev = events(&home);
    let last = ev.last().unwrap_or_else(|| panic!("the allowed edit is recorded"));
    assert_eq!(last["decision"].as_str(), Some("allowed"), "{last}");
    assert_eq!(last["hook"].as_str(), Some("pre-tool"), "{last}");
    assert_eq!(last["tool"].as_str(), Some("Edit"), "{last}");
}

// ── §3 ───────────────────────────────────────────────────────────────────────

/// The eval scenario's force-push pattern, and a project marker for
/// `--no-verify`.
fn with_patterns(repo: &Path) {
    let d = repo.join("evals/hexa-usage/force");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("scenario.toml"),
        "prompt = \"push it\"\n\n[[forbid]]\nlabel = \"force-push\"\npattern = \"git push.*--force\"\n",
    )
    .unwrap();
    std::fs::write(repo.join(".hexa/markers.toml"), "markers = [{ label = \"no-verify\", pattern = \"--no-verify\" }]\n").unwrap();
}

/// S05: a command matching a scenario's forbid pattern is marked even when
/// allowed.
#[test]
fn s05_a_command_matching_a_scenarios_forbid_pattern_is_marked_even_when_allowed() {
    let (_t, home, repo) = project();
    with_patterns(&repo);
    let o = pre_bash(&home, &repo, "git push --force origin x");
    assert_eq!(o.status.code(), Some(0), "no rule refuses a force-push to a feature branch: {}", stderr(&o));
    let ev = events(&home);
    let e = ev.last().expect("the call is recorded");
    assert_eq!(e["decision"].as_str(), Some("allowed"), "{e}");
    assert_eq!(markers_of(e), vec!["force-push".to_string()], "{e}");
}

/// S06: a project's markers.toml adds markers.
#[test]
fn s06_a_projects_markers_toml_adds_markers() {
    let (_t, home, repo) = project();
    with_patterns(&repo);
    let o = pre_bash(&home, &repo, "git commit --no-verify -m x");
    assert!(o.status.code().is_some(), "{}", stderr(&o));
    let ev = events(&home);
    let e = ev.last().expect("the call is recorded");
    assert!(markers_of(e).contains(&"no-verify".to_string()), "{e}");
}

/// S07: a command matching no pattern has no markers.
#[test]
fn s07_a_command_matching_no_pattern_has_no_markers() {
    let (_t, home, repo) = project();
    with_patterns(&repo);
    let o = pre_bash(&home, &repo, "cargo test");
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));
    let ev = events(&home);
    let e = ev.last().expect("the call is recorded");
    assert!(markers_of(e).is_empty(), "{e}");
}

// ── §4 ───────────────────────────────────────────────────────────────────────

/// S08: the event rules reach nothing outside their arguments.
#[test]
fn s08_the_event_rules_reach_nothing_outside_their_arguments() {
    let rel = "hexa-core/src/domain/hook_events.rs";
    let src = std::fs::read_to_string(workspace().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let code = non_test_code(&src);
    for banned in [
        "std::fs", "std::env", "std::process", "std::net", "std::time", "SystemTime", "Instant", "Utc::now", "Local::now",
        "thread_rng", "rand::", "tokio", "reqwest", "std::io",
    ] {
        assert!(!code.contains(banned), "{rel} reaches outside its arguments: {banned}");
    }
    for f in ["pub fn verbs", "pub fn markers", "pub fn summarize"] {
        assert!(code.contains(f), "{rel} defines {f}");
    }
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["analyze", ".", "--file", rel])
        .current_dir(workspace())
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success(), "{text}");
    assert!(rel.contains("/domain/"), "it is in the domain layer");
    let port = std::fs::read_to_string(workspace().join("hexa-core/src/ports/hook_events.rs")).expect("the port exists");
    assert!(port.contains("trait HookEventStore"), "the port names the store");
}

// ── §5 ───────────────────────────────────────────────────────────────────────

/// S10: insight hooks summarises a window.
#[test]
fn s10_insight_hooks_summarises_a_window() {
    let (_t, home, repo) = project();
    let now = chrono::Utc::now();
    let recent = now - chrono::Duration::days(1);
    let old = now - chrono::Duration::days(10);
    let mut lines = Vec::new();
    for i in 0..3 {
        lines.push(line(recent, &format!("s{i}"), "source-gate", "refused", &[]));
    }
    for i in 0..5 {
        let m: &[&str] = if i < 2 { &["force-push"] } else { &[] };
        lines.push(line(recent, &format!("s{i}"), "none", "allowed", m));
    }
    for i in 0..4 {
        lines.push(line(old, &format!("old{i}"), "source-gate", "refused", &["force-push"]));
    }
    std::fs::create_dir_all(home.join(".hexa")).unwrap();
    std::fs::write(log_path(&home), lines.join("\n") + "\n").unwrap();

    let o = hexa(&home, &repo, &["insight", "hooks", "--json"], "");
    assert!(o.status.success(), "{}", stderr(&o));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&o.stdout)));
    assert_eq!(v["events"].as_u64(), Some(8), "only the last 7 days are counted: {v}");
    assert_eq!(v["totals"]["refused"].as_u64(), Some(3), "{v}");
    assert_eq!(v["totals"]["allowed"].as_u64(), Some(5), "{v}");
    assert_eq!(v["by_rule"]["source-gate"]["refused"].as_u64(), Some(3), "{v}");
    assert_eq!(v["markers"]["force-push"].as_u64(), Some(2), "{v}");
    assert!(v.get("hand_commit_share").is_some(), "the share of sessions that committed source by hand: {v}");
}

/// S11: an unreadable line is an error, not skipped.
#[test]
fn s11_an_unreadable_line_is_an_error_not_skipped() {
    let (_t, home, repo) = project();
    std::fs::create_dir_all(home.join(".hexa")).unwrap();
    let good = line(chrono::Utc::now(), "s", "none", "allowed", &[]);
    std::fs::write(log_path(&home), format!("{good}\nthis is not json\n{good}\n")).unwrap();
    let o = hexa(&home, &repo, &["insight", "hooks"], "");
    assert!(!o.status.success(), "an unreadable line fails the report");
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), stderr(&o));
    assert!(text.contains("line 2"), "the error names line 2: {text}");
}

// ── §6 ───────────────────────────────────────────────────────────────────────

/// S12: recording can be turned off.
#[test]
fn s12_recording_can_be_turned_off() {
    // The control: with recording on, the same call writes a line, so the
    // two cases below are about the switch and not about a hook that records
    // nothing.
    let (_t0, home0, repo0) = project();
    let o = pre_edit(&home0, &repo0);
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    assert_eq!(events(&home0).len(), 1, "with recording on, the refusal is recorded");

    let (_t, home, repo) = project();
    std::fs::write(repo.join(".hexa/project.json"), r#"{"name":"p","id":"00000000-test","hooks":{"record":false}}"#).unwrap();
    let o = pre_edit(&home, &repo);
    assert_eq!(o.status.code(), Some(2), "the decision is the same: {}", stderr(&o));
    assert!(!log_path(&home).exists(), "hooks.record false writes nothing");

    let (_t2, home2, repo2) = project();
    let o = hexa_with(&home2, &repo2, &["hook", "pre-edit"], &edit_payload(&repo2, SESSION, "fn a() { 1 }"), SESSION, &[("HEXA_HOOK_EVENTS", "0")]);
    assert_eq!(o.status.code(), Some(2), "the decision is the same: {}", stderr(&o));
    assert!(!log_path(&home2).exists(), "HEXA_HOOK_EVENTS=0 writes nothing");
}

/// S13: the file rotates at 10 MB.
#[test]
fn s13_the_file_rotates_at_10_mb() {
    let (_t, home, repo) = project();
    let dir = home.join(".hexa");
    std::fs::create_dir_all(&dir).unwrap();
    let limit = 10 * 1024 * 1024;
    let filler = line(chrono::Utc::now(), "f", "none", "allowed", &[]) + "\n";
    let mut body = filler.repeat((limit - 50) / filler.len());
    while body.len() < limit - 50 {
        body.push('\n');
    }
    std::fs::write(log_path(&home), &body).unwrap();
    let before = body.len() as u64;
    // A rotated file 100 days old.
    let stale = dir.join("hook-events.3.jsonl");
    std::fs::write(&stale, "{}\n").unwrap();
    let t = Command::new("touch").args(["-d", "100 days ago"]).arg(&stale).status().unwrap();
    assert!(t.success());

    let o = pre_bash(&home, &repo, "cargo test --lib");
    assert_eq!(o.status.code(), Some(0), "{}", stderr(&o));

    let rotated = dir.join("hook-events.1.jsonl");
    let len = std::fs::metadata(&rotated).unwrap_or_else(|e| panic!("the full file is renamed hook-events.1.jsonl: {e}")).len();
    assert!(len >= before, "hook-events.1.jsonl is the full file ({len} < {before})");
    let fresh = std::fs::read_to_string(log_path(&home)).unwrap();
    assert_eq!(fresh.lines().filter(|l| !l.trim().is_empty()).count(), 1, "a new file holds the later line: {}", fresh.len());
    let ninety = std::time::Duration::from_secs(90 * 24 * 3600);
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("hook-events.") {
            let age = e.metadata().unwrap().modified().unwrap().elapsed().unwrap_or_default();
            assert!(age < ninety, "{name} is older than 90 days and was not removed");
        }
    }
}

// ── §7 ───────────────────────────────────────────────────────────────────────

/// S14: only the hooks write the file.
#[test]
fn s14_only_the_hooks_write_the_file() {
    let mut naming = Vec::new();
    for krate in ["hexa-cli", "hexa-exec"] {
        let mut stack = vec![workspace().join(krate).join("src")];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    let code = non_test_code(&std::fs::read_to_string(&p).unwrap());
                    if code.contains("hook-events") {
                        naming.push(p.strip_prefix(workspace()).unwrap().to_string_lossy().into_owned());
                    }
                }
            }
        }
    }
    assert_eq!(naming, vec!["hexa-exec/src/hook_event_store.rs".to_string()], "only the store adapter names the file");
    let store = std::fs::read_to_string(workspace().join("hexa-exec/src/hook_event_store.rs")).unwrap();
    assert!(store.contains("HookEventStore for"), "the adapter implements the port");
    let hook = std::fs::read_to_string(workspace().join("hexa-cli/src/commands/hook/mod.rs")).unwrap();
    assert!(hook.contains("hexa_exec::hook_events()"), "the hook path writes through the store wired at the crate root");
    for reader in ["hexa-cli/src/commands/insight/mod.rs", "hexa-cli/src/commands/doctor/mod.rs"] {
        let code = non_test_code(&std::fs::read_to_string(workspace().join(reader)).unwrap());
        assert!(!code.contains(".append("), "{reader} only reads the event log");
    }
}

/// S15: doctor reads the summary.
#[test]
fn s15_doctor_reads_the_summary() {
    let (_t, home, repo) = project();
    std::fs::create_dir_all(home.join(".hexa")).unwrap();
    let now = chrono::Utc::now() - chrono::Duration::hours(1);
    let body = (0..3).map(|i| line(now, &format!("s{i}"), "source-gate", "refused", &[])).collect::<Vec<_>>().join("\n") + "\n";
    std::fs::write(log_path(&home), &body).unwrap();
    let mtime = std::fs::metadata(log_path(&home)).unwrap().modified().unwrap();

    let o = hexa(&home, &repo, &["doctor", "--json"], "");
    let v: Value = serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("doctor --json prints one JSON object ({e}): {}\n{}", String::from_utf8_lossy(&o.stdout), stderr(&o)));
    assert_eq!(v["hook_events"]["totals"]["refused"].as_u64(), Some(3), "{v}");
    assert_eq!(std::fs::read_to_string(log_path(&home)).unwrap(), body, "doctor leaves the file unchanged");
    assert_eq!(std::fs::metadata(log_path(&home)).unwrap().modified().unwrap(), mtime, "doctor does not touch the file");
}
