//! The delegate runs on an allowlist scoped to its run, not with permissions
//! skipped (ADR-2610161730). A scripted `claude` in a scratch repository
//! records what each call was given: its argv, its environment and the run
//! ticket the repository's hooks read.

#[path = "support/harden_fake.rs"]
mod fake;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use hexa_exec::adversarial::{run_build, MIN_SPEC_CHARS};
use hexa_exec::frontier::ClaudeCli;
use hexa_exec::ports::{Frontier, FrontierError, Scope, SpendLog};
use serde_json::Value;

struct NoSpend;

impl SpendLog for NoSpend {
    fn check_budget(&self) -> Result<(), String> {
        Ok(())
    }
    fn record_frontier(&self, _: &Value, _: u64, _: u64, _: Option<f64>, _: &str) {}
}

const HELP_NOW: &str = "--permission-mode <mode>  (choices: \"acceptEdits\", \"bypassPermissions\", \"default\", \"dontAsk\", \"plan\")";
const HELP_OLD: &str = "--permission-mode <mode>  (choices: \"acceptEdits\", \"bypassPermissions\", \"default\", \"plan\")";

const ANSWER: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"done","usage":{"input_tokens":1,"output_tokens":1}}"#;

/// A scripted `claude`: `--help` prints `help`; any other call logs its
/// argv (one `[arg]` per line), the run variables and the tickets present,
/// then does `then` (a shell fragment) and answers.
struct Script {
    _tmp: tempfile::TempDir,
    bin: PathBuf,
    log: PathBuf,
}

impl Script {
    fn new(help: &str, then: &str) -> Script {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("claude");
        let log = tmp.path().join("calls.log");
        let script = format!(
            "#!/bin/sh\n\
             if [ \"$1\" = \"--help\" ]; then echo HELP >> '{log}'; echo '{help}'; exit 0; fi\n\
             {{ echo CALL; for a in \"$@\"; do printf '[%s]\\n' \"$a\"; done\n\
               echo \"RUN_ID=[$HEXA_RUN_ID]\"; echo \"TARGET_FILE=[$HEXA_TARGET_FILE]\"; echo \"INTERNAL=[$HEXA_INTERNAL]\"\n\
               d=\"$(git rev-parse --git-dir)/hexa/runs\"; echo TICKETS; ls \"$d\" 2>/dev/null; cat \"$d\"/*.json 2>/dev/null; echo; echo END; }} >> '{log}'\n\
             {then}\n\
             echo '{ANSWER}'\n",
            log = log.display()
        );
        // Written by a child, so no thread here holds the script open for
        // writing when another forks: exec would then fail with "text file
        // busy".
        use std::io::Write;
        let mut w = std::process::Command::new("sh")
            .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
            .arg(&bin)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        w.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
        assert!(w.wait().unwrap().success(), "the fake claude is written");
        Script { _tmp: tmp, bin, log }
    }

    fn cli(&self) -> ClaudeCli {
        ClaudeCli::new(Arc::new(NoSpend)).with_binary(self.bin.display().to_string())
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// The argv of the one call made.
    fn argv(&self) -> Vec<String> {
        let log = self.log();
        let call = log.split("CALL\n").nth(1).expect("one call was made");
        call.lines()
            .take_while(|l| !l.starts_with("RUN_ID="))
            .map(|l| l.trim_start_matches('[').trim_end_matches(']').to_string())
            .collect()
    }

    fn line(&self, key: &str) -> String {
        let log = self.log();
        let l = log.lines().find(|l| l.starts_with(key)).unwrap_or_default().to_string();
        l.get(key.len()..).unwrap_or_default().trim_start_matches('[').trim_end_matches(']').to_string()
    }

    fn tickets(&self) -> String {
        let log = self.log();
        log.split("TICKETS\n").nth(1).and_then(|t| t.split("END").next()).unwrap_or_default().to_string()
    }
}

fn value_after(argv: &[String], flag: &str) -> Option<String> {
    argv.iter().position(|a| a == flag).and_then(|i| argv.get(i + 1)).cloned()
}

fn edit_scope() -> Scope {
    Scope::Edit {
        target: "src/target.txt".into(),
        extra: vec!["tests/target_test.rs".into()],
        evidence: "cargo test -p x".into(),
    }
}

async fn call(s: &Script, dir: &Path, scope: &Scope, timeout: Duration) -> Result<String, FrontierError> {
    s.cli().run_scoped("the prompt", dir, timeout, "test", None, scope).await
}

fn tickets_left(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir.join(".git/hexa/runs"))
        .map(|r| r.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default()
}

/// The parts every scope shares: dontAsk, never skip, and the prompt ahead
/// of the variadic flags so neither can swallow it.
fn assert_common(argv: &[String]) {
    assert!(!argv.iter().any(|a| a == "--dangerously-skip-permissions"), "{argv:?}");
    assert_eq!(value_after(argv, "--permission-mode").as_deref(), Some("dontAsk"), "{argv:?}");
    let prompt = argv.iter().position(|a| a == "the prompt").expect("the prompt is passed");
    let tools = argv.iter().position(|a| a == "--tools").expect("--tools is passed");
    assert!(prompt < tools, "the prompt comes before the variadic --tools: {argv:?}");
    if let Some(allowed) = argv.iter().position(|a| a == "--allowedTools") {
        assert!(prompt < allowed, "{argv:?}");
    }
}

// ── §1 every call names its tools; none skips permissions ───────────────────

#[tokio::test]
async fn a_completion_has_no_tools_and_skips_nothing() {
    let (_t, dir) = fake::repo();
    let s = Script::new(HELP_NOW, "");
    call(&s, &dir, &Scope::Complete, Duration::from_secs(30)).await.unwrap();
    let argv = s.argv();
    assert_common(&argv);
    assert_eq!(value_after(&argv, "--tools").as_deref(), Some(""), "{argv:?}");
    assert!(!argv.iter().any(|a| a == "--allowedTools"), "{argv:?}");
}

#[tokio::test]
async fn a_review_can_only_read() {
    let (_t, dir) = fake::repo();
    let s = Script::new(HELP_NOW, "");
    call(&s, &dir, &Scope::Review, Duration::from_secs(30)).await.unwrap();
    let argv = s.argv();
    assert_common(&argv);
    assert_eq!(value_after(&argv, "--tools").as_deref(), Some("Read,Grep,Glob"));
    assert_eq!(value_after(&argv, "--allowedTools").as_deref(), Some("Read,Grep,Glob"));
}

#[tokio::test]
async fn an_edit_may_write_only_its_target_and_run_only_its_evidence() {
    let (_t, dir) = fake::repo();
    let s = Script::new(HELP_NOW, "");
    call(&s, &dir, &edit_scope(), Duration::from_secs(30)).await.unwrap();
    let argv = s.argv();
    assert_common(&argv);
    assert_eq!(value_after(&argv, "--tools").as_deref(), Some("Read,Grep,Glob,Edit,Write,Bash"));
    let allowed = value_after(&argv, "--allowedTools").expect("an allowlist");
    for rule in [
        "Read",
        "Grep",
        "Glob",
        "Edit(src/target.txt)",
        "Write(src/target.txt)",
        "Edit(tests/target_test.rs)",
        "Write(tests/target_test.rs)",
        "Bash(cargo test -p x)",
    ] {
        assert!(allowed.split(',').any(|r| r == rule), "{rule} in {allowed}");
    }
    assert!(!allowed.split(',').any(|r| r == "Edit" || r == "Write" || r == "Bash"), "no bare write or shell: {allowed}");
}

// ── §2 the run is visible to the repository's hooks ─────────────────────────

#[tokio::test]
async fn an_edit_call_carries_its_ticket_and_run_variables_and_leaves_no_ticket() {
    let (_t, dir) = fake::repo();
    let s = Script::new(HELP_NOW, "");
    call(&s, &dir, &edit_scope(), Duration::from_secs(30)).await.unwrap();

    let run_id = s.line("RUN_ID=");
    assert!(!run_id.is_empty(), "HEXA_RUN_ID reaches the child: {}", s.log());
    assert_eq!(s.line("TARGET_FILE="), "src/target.txt");
    assert_eq!(s.line("INTERNAL="), "1");

    let tickets = s.tickets();
    assert!(tickets.contains(&format!("{run_id}.json")), "the ticket is named for the run: {tickets}");
    let body = tickets.lines().find(|l| l.trim_start().starts_with('{')).expect("a ticket body");
    let v: Value = serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {body}"));
    assert_eq!(v["target"], "src/target.txt", "{v}");
    assert_eq!(v["extra"], serde_json::json!(["tests/target_test.rs"]), "{v}");
    assert_eq!(v["pid"], std::process::id(), "{v}");
    assert!(v["startedAt"].is_string(), "{v}");

    assert!(tickets_left(&dir).is_empty(), "the ticket is removed after a pass: {:?}", tickets_left(&dir));
}

#[tokio::test]
async fn the_ticket_is_removed_after_a_failure() {
    let (_t, dir) = fake::repo();
    let s = Script::new(HELP_NOW, "exit 1");
    let _ = call(&s, &dir, &edit_scope(), Duration::from_secs(30)).await;
    assert!(s.tickets().contains(".json"), "the ticket existed during the call: {}", s.log());
    assert!(tickets_left(&dir).is_empty(), "{:?}", tickets_left(&dir));
}

#[tokio::test]
async fn the_ticket_is_removed_after_a_timeout() {
    let (_t, dir) = fake::repo();
    let s = Script::new(HELP_NOW, "sleep 5");
    let r = call(&s, &dir, &edit_scope(), Duration::from_secs(1)).await;
    assert!(matches!(r, Err(FrontierError::Timeout(_))), "{r:?}");
    assert!(s.tickets().contains(".json"), "{}", s.log());
    assert!(tickets_left(&dir).is_empty(), "{:?}", tickets_left(&dir));
}

#[tokio::test]
async fn a_read_only_call_has_no_ticket_and_no_target() {
    let (_t, dir) = fake::repo();
    let s = Script::new(HELP_NOW, "");
    call(&s, &dir, &Scope::Review, Duration::from_secs(30)).await.unwrap();
    assert!(s.log().contains("CALL"), "the call was made: {}", s.log());
    assert_eq!(s.line("TARGET_FILE="), "");
    assert!(!s.tickets().contains(".json"), "{}", s.log());
}

// ── the CLI must offer dontAsk ──────────────────────────────────────────────

/// An older CLI refuses the allowlist itself, before it runs anything, the
/// way Claude Code's argument parser refuses an unknown choice. hexa reads
/// that refusal from the call and says which version it needs. It asks no
/// `--help` first: a probe would be one more process per call, and a double
/// that answers every call alike would count it as a delegate started (the
/// sealed ADR-2611300700 tests count exactly one).
#[tokio::test]
async fn a_cli_without_dont_ask_is_refused_with_the_version_it_needs() {
    let (_t, dir) = fake::repo();
    let s = Script::new(
        HELP_OLD,
        "echo \"error: option '--permission-mode <mode>' argument 'dontAsk' is invalid. Allowed choices are acceptEdits, bypassPermissions, default, plan.\" >&2; exit 1",
    );
    let err = call(&s, &dir, &Scope::Review, Duration::from_secs(30)).await.expect_err("refused");
    let msg = err.to_string();
    assert!(msg.contains("dontAsk"), "{msg}");
    assert!(msg.contains("2.1.302"), "{msg}");
}

/// No `--help` is asked before a call: the delegate is started once.
#[tokio::test]
async fn a_call_starts_the_cli_once_and_asks_no_help_first() {
    let (_t, dir) = fake::repo();
    let s = Script::new(HELP_NOW, "");
    call(&s, &dir, &Scope::Review, Duration::from_secs(30)).await.expect("answers");
    assert_eq!(s.log().matches("CALL").count(), 1, "{}", s.log());
    assert!(!s.log().contains("HELP"), "{}", s.log());
}

// ── the callers name their scopes ───────────────────────────────────────────

/// Records the scope of every call; the build agent writes one file.
struct Recorder {
    scopes: Mutex<Vec<(String, Scope)>>,
}

#[async_trait]
impl Frontier for Recorder {
    async fn run(&self, _: &str, _: &Path, _: Duration, _: &str) -> Result<String, FrontierError> {
        panic!("every call names its scope");
    }

    async fn run_scoped(
        &self,
        prompt: &str,
        cwd: &Path,
        _: Duration,
        _: &str,
        _: Option<u32>,
        scope: &Scope,
    ) -> Result<String, FrontierError> {
        let kind = prompt.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
        self.scopes.lock().unwrap().push((kind, scope.clone()));
        if prompt.starts_with("Implement the following spec") {
            std::fs::create_dir_all(cwd.join("src/lib")).unwrap();
            std::fs::write(cwd.join("src/lib/built.txt"), "built\n").unwrap();
            return Ok("built".into());
        }
        if prompt.starts_with("You are the lead architect") {
            return Ok("The spec. ".repeat(MIN_SPEC_CHARS / 10 + 1));
        }
        Ok("a design".into())
    }
}

#[tokio::test]
async fn build_reads_while_it_designs_and_edits_only_its_target() {
    let (_t, dir) = fake::repo();
    let gate = "echo 'test result: ok. 1 passed; 0 failed;'";
    let r = Arc::new(Recorder { scopes: Mutex::new(Vec::new()) });
    let report = run_build(r.clone(), "a challenge", "src/lib", gate, 2, &dir, 30, 0).await;
    assert!(report.build_ok, "{:?}", report.notes);
    let scopes = r.scopes.lock().unwrap().clone();
    let edits: Vec<_> = scopes.iter().filter(|(_, s)| matches!(s, Scope::Edit { .. })).collect();
    assert_eq!(edits.len(), 1, "only the build agent edits: {scopes:?}");
    assert!(edits[0].0.starts_with("Implement the following"), "{scopes:?}");
    assert_eq!(
        edits[0].1,
        Scope::Edit { target: "src/lib/**".into(), extra: vec![], evidence: gate.into() },
        "{scopes:?}"
    );
    assert!(
        scopes.iter().filter(|(k, _)| !k.starts_with("Implement the following")).all(|(_, s)| *s == Scope::Review),
        "designs, critiques and the synthesis read and write nothing: {scopes:?}"
    );
}
