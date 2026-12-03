//! ADR-2611161830 slices 3 and 4: the long verbs report their phases as
//! steps (§3), the agents they start as subagents (§6), and the terminal
//! event carries the run's usage from the spend ledger (§7).
//!
//! `hexa harden` runs against a fake `claude` that answers every lens with no
//! findings and reports the same usage for each call. `hexa loop stage done`
//! runs a passing gate. Every line is checked against the protocol's own
//! schema.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn validator() -> jsonschema::Validator {
    let raw = include_str!("../../hexa-core/tests/fixtures/ag-ui/schema-draft-1.1.json");
    jsonschema::draft202012::new(&serde_json::from_str::<Value>(raw).unwrap()).unwrap()
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

const PASSING: &str = "echo 'test result: ok. 1 passed; 0 failed; 0 ignored'";

/// One call's answer: no findings, 10 input, 3 output, 5 cache-read and 2
/// cache-write tokens, served by `fake-model`.
const ANSWER: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"{\"findings\":[]}","model":"fake-model","usage":{"input_tokens":10,"output_tokens":3,"cache_read_input_tokens":5,"cache_creation_input_tokens":2}}"#;

struct Fixture {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work");
        let home = tmp.path().join("home");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join(".hexa")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join(".gitignore"), ".hexa/\n").unwrap();
        std::fs::write(dir.join("src/target.rs"), "pub fn add(a: i32, b: i32) -> i32 { a + b }\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        let claude = tmp.path().join("fake-claude");
        std::fs::write(
            &claude,
            format!(
                "#!/bin/sh\ncase \"$1\" in --help) echo '--permission-mode <mode> (choices: \"default\", \"dontAsk\")'; exit 0;; esac\ncat <<'EOF_BODY'\n{ANSWER}\nEOF_BODY\n"
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        Fixture { _tmp: tmp, dir, home }
    }

    fn claude(&self) -> PathBuf {
        self.dir.parent().unwrap().join("fake-claude")
    }

    /// Run hexa with its events written to a file; return the exit code, the
    /// events (each validated) and the person's output.
    fn hexa_events(&self, args: &[&str]) -> (i32, Vec<Value>, String) {
        let file = self.dir.parent().unwrap().join(format!("events-{}.jsonl", args.join("-").replace('/', "_")));
        let _ = std::fs::remove_file(&file);
        let mut full = vec![format!("--events={}", file.display())];
        full.extend(args.iter().map(|a| a.to_string()));
        let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(&full)
            .current_dir(&self.dir)
            .env("HOME", &self.home)
            .env("HEXA_HOME", self.home.join(".hexa"))
            .env("HEXA_PROJECT_ROOT", &self.dir)
            .env("CLAUDE_PROJECT_DIR", &self.dir)
            .env("HEXA_SESSION_ID", "agui-slices")
            .env("HEXA_CLAUDE_BINARY", self.claude())
            .env_remove("HEXA_EVENTS")
            .env_remove("HEXA_TASK")
            .env_remove("HEXA_INTERNAL")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@x")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@x")
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let v = validator();
        let evs: Vec<Value> = text
            .lines()
            .map(|l| {
                let doc: Value = serde_json::from_str(l).unwrap_or_else(|e| panic!("{l:?}: {e}"));
                let errs: Vec<String> = v.iter_errors(&doc).map(|e| e.to_string()).collect();
                assert!(errs.is_empty(), "{l}: {errs:?}");
                doc
            })
            .collect();
        assert!(!evs.is_empty(), "no events: {said}");
        (o.status.code().unwrap_or(-1), evs, said)
    }
}

fn at(evs: &[Value], ty: &str, key: &str, val: &str) -> Option<usize> {
    evs.iter().position(|e| e["type"] == ty && e[key] == val)
}

/// A step opened and closed by its phase, not by the run's end: its
/// `STEP_FINISHED` comes before the step that follows it opens.
fn step_closes_before(evs: &[Value], step: &str, next: &str) {
    let s = at(evs, "STEP_STARTED", "stepName", step).unwrap_or_else(|| panic!("no step {step}: {evs:#?}"));
    let f = at(evs, "STEP_FINISHED", "stepName", step).unwrap_or_else(|| panic!("step {step} never closed: {evs:#?}"));
    let n = at(evs, "STEP_STARTED", "stepName", next).unwrap_or_else(|| panic!("no step {next}: {evs:#?}"));
    assert!(s < f && f < n, "{step} opens at {s}, closes at {f}, before {next} opens at {n}: {evs:#?}");
}

/// harden's phases are steps, each closed by the phase itself, and the
/// first is the hunt.
#[test]
fn harden_reports_its_phases_as_steps() {
    let f = Fixture::new();
    let (_, evs, said) = f.hexa_events(&["harden", "src/target.rs", "--gate", PASSING]);
    assert!(at(&evs, "STEP_STARTED", "stepName", "hunt").is_some(), "{said}\n{evs:#?}");
    step_closes_before(&evs, "hunt", "verify");
    step_closes_before(&evs, "verify", "fix");
}

/// Each lens is a subagent, named for its lens, started and finished inside
/// the hunt step.
#[test]
fn harden_reports_each_lens_as_a_subagent() {
    let f = Fixture::new();
    let (_, evs, said) = f.hexa_events(&["harden", "src/target.rs", "--gate", PASSING]);
    let hunt_end = at(&evs, "STEP_FINISHED", "stepName", "hunt").unwrap_or_else(|| panic!("{said}\n{evs:#?}"));
    let started: Vec<&Value> = evs.iter().filter(|e| e["type"] == "SUBAGENT_STARTED").collect();
    for lens in ["correctness", "concurrency", "durability-safety", "edges"] {
        let s = started
            .iter()
            .find(|e| e["name"].as_str().is_some_and(|n| n.contains(lens)))
            .unwrap_or_else(|| panic!("no subagent for lens {lens}: {evs:#?}"));
        let id = s["subagentRunId"].as_str().unwrap();
        let end = evs
            .iter()
            .position(|e| e["type"] == "SUBAGENT_FINISHED" && e["subagentRunId"] == id)
            .unwrap_or_else(|| panic!("lens {lens} never finished: {evs:#?}"));
        assert!(end < hunt_end, "lens {lens} finishes inside the hunt: {evs:#?}");
    }
}

/// The terminal event carries the run's usage from the spend ledger, in the
/// protocol's accounting: cached tokens are parts of the input total.
#[test]
fn the_terminal_event_carries_the_runs_usage_from_the_ledger() {
    let f = Fixture::new();
    let (_, evs, said) = f.hexa_events(&["harden", "src/target.rs", "--gate", PASSING]);
    let last = evs.last().unwrap();
    assert!(last["type"] == "RUN_FINISHED" || last["type"] == "RUN_ERROR", "{last}");
    let usage = last["usage"].as_array().unwrap_or_else(|| panic!("no usage on {last}\n{said}"));
    let u = usage.iter().find(|u| u["model"] == "fake-model").unwrap_or_else(|| panic!("no fake-model usage: {usage:?}"));
    // Four lenses, each 10 input + 5 cache-read + 2 cache-write, 3 output.
    assert_eq!(u["inputTokens"], 68, "{u}");
    assert_eq!(u["outputTokens"], 12, "{u}");
    assert_eq!(u["cachedInputTokens"], 20, "{u}");
    assert_eq!(u["cacheWriteInputTokens"], 8, "{u}");
    assert_eq!(u["totalTokens"], 80, "{u}");
}

/// A run that spent nothing sends no usage: absent, never zero.
#[test]
fn a_run_that_spent_nothing_sends_no_usage() {
    let f = Fixture::new();
    let (_, evs, _) = f.hexa_events(&["loop", "task", "add", "one step"]);
    let last = evs.last().unwrap();
    assert!(last.get("usage").is_none(), "{last}");
}

/// `loop stage done` runs its gate and its close-out as steps.
#[test]
fn loop_stage_done_reports_its_gate_and_close_out_as_steps() {
    let f = Fixture::new();
    let (code, _, said) = f.hexa_events(&["loop", "gate", PASSING]);
    assert_eq!(code, 0, "{said}");
    let (code, evs, said) = f.hexa_events(&["loop", "stage", "done", "--local"]);
    assert_eq!(code, 0, "{said}");
    step_closes_before(&evs, "gate", "close-out");
    let end = evs.iter().position(|e| e["type"] == "RUN_FINISHED").unwrap();
    let c = at(&evs, "STEP_FINISHED", "stepName", "close-out").unwrap();
    assert!(c < end && evs[c + 1]["stepName"] != "close-out", "{evs:#?}");
}
