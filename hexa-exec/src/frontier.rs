//! What every `claude -p` call hexa makes has in common: the budget is
//! asked first, the call runs with `--output-format json`, and the answer's
//! own usage and `total_cost_usd` are recorded before the text is returned.
//! Before this, the frontier path ran for its text alone and its cost was
//! never written anywhere.
//!
//! The model recorded is the one the answer itself names (ADR-2609160300 §4),
//! read out of the JSON envelope by `spend::model_from_frontier_json`. The
//! earlier value, `"claude-code"`, was the name of a code path, not of a
//! model: it could not tell Opus from Haiku, so a spend log full of it could
//! not say what the money was spent on, and no per-model total or price
//! comparison could be recovered from it afterwards. An answer that names no
//! model is recorded as unknown rather than as the path that carried it.

use serde_json::Value;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use crate::ports::{Frontier, FrontierError, Scope, SpendLog};
use hexa_core::ports::run_cost::{outcome_of_subtype, Outcome, RunCaps};

/// The arguments that make `claude -p` report its usage.
const OUTPUT_JSON: [&str; 2] = ["--output-format", "json"];

pub use crate::ports::{HEXA_GIT_EMAIL, HEXA_GIT_NAME};

fn claude_binary() -> String {
    std::env::var("HEXA_CLAUDE_BINARY").unwrap_or_else(|_| "claude".to_string())
}

/// The arguments of one `claude -p` call, as a completion. With a model,
/// `--model` pins the run to the model the operator named.
#[cfg(test)]
fn claude_args(model: Option<&str>, prompt: &str) -> Vec<String> {
    claude_args_capped(model, None, &Scope::Complete, prompt)
}

/// [`claude_args`] with `--max-turns` and `--max-budget-usd` (ADR-2611300700
/// §4) and the call's scope (ADR-2610161730 §1). hexa adds nothing about
/// caching: the CLI manages its own. The prompt follows `-p` at once, ahead
/// of `--tools` and `--allowedTools`, which take every word after them.
fn claude_args_capped(model: Option<&str>, caps: Option<RunCaps>, scope: &Scope, prompt: &str) -> Vec<String> {
    let mut args = vec!["-p".to_string(), prompt.to_string()];
    args.extend(OUTPUT_JSON.iter().map(|a| a.to_string()));
    if let Some(m) = model {
        args.push("--model".to_string());
        args.push(m.to_string());
    }
    if let Some(c) = caps {
        args.extend(c.args());
    }
    args.extend(scope_args(scope));
    args
}

/// The flags that hold a call to `scope`: anything not allowed is denied,
/// never prompted, and nothing is skipped (ADR-2610161730 §1).
fn scope_args(scope: &Scope) -> Vec<String> {
    let mut args = vec!["--permission-mode".to_string(), "dontAsk".to_string(), "--tools".to_string()];
    let read = ["Read", "Grep", "Glob"].map(str::to_string);
    match scope {
        Scope::Complete => args.push(String::new()),
        Scope::Review => {
            args.push(read.join(","));
            args.push("--allowedTools".to_string());
            args.push(read.join(","));
        }
        Scope::Edit { target, extra, evidence } => {
            args.push("Read,Grep,Glob,Edit,Write,Bash".to_string());
            let mut rules: Vec<String> = read.to_vec();
            for p in std::iter::once(target).chain(extra) {
                rules.push(format!("Edit({p})"));
                rules.push(format!("Write({p})"));
            }
            for c in evidence_commands(evidence) {
                rules.push(format!("Bash({c})"));
            }
            args.push("--allowedTools".to_string());
            args.push(rules.join(","));
        }
    }
    args
}

/// The evidence, word for word, and each command of a chain in it: the CLI
/// judges a chained command one part at a time.
fn evidence_commands(evidence: &str) -> Vec<String> {
    let mut out = vec![evidence.trim().to_string()];
    for part in evidence.split("&&").flat_map(|p| p.split("||")).flat_map(|p| p.split(';')) {
        let part = part.trim().to_string();
        if !part.is_empty() && !out.contains(&part) {
            out.push(part);
        }
    }
    out
}

/// The run ticket the repository's hooks read while an edit runs
/// (ADR-2610161730 §2), removed when dropped: after a pass, a failure or a
/// timeout alike. A ticket a crash left names a dead pid.
struct Ticket {
    path: Option<std::path::PathBuf>,
}

impl Ticket {
    fn open(cwd: &Path, run_id: &str, target: &str, extra: &[String]) -> Ticket {
        let git_dir = std::process::Command::new("git")
            .args(["rev-parse", "--absolute-git-dir"])
            .current_dir(cwd)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|d| !d.is_empty());
        let Some(git_dir) = git_dir else { return Ticket { path: None } };
        let dir = Path::new(&git_dir).join("hexa").join("runs");
        let path = dir.join(format!("{run_id}.json"));
        let body = serde_json::json!({
            "target": target,
            "extra": extra,
            "pid": std::process::id(),
            "startedAt": chrono::Utc::now().to_rfc3339(),
        });
        let written = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, body.to_string()));
        if let Err(e) = written {
            tracing::warn!(path = %path.display(), error = %e, "could not write the run ticket");
            return Ticket { path: None };
        }
        Ticket { path: Some(path) }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if let Some(p) = &self.path {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// A fresh id for one delegate call.
fn new_run_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("delegate-{}-{nanos:x}", std::process::id())
}

/// Whether `binary` offers `--permission-mode dontAsk`, asked once per
/// binary. Without it no delegate can run on an allowlist, so none starts.
async fn require_dont_ask(binary: &str) -> Result<(), FrontierError> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let seen = SEEN.get_or_init(|| Mutex::new(HashMap::new()));
    let known = seen.lock().ok().and_then(|m| m.get(binary).copied());
    let offers = match known {
        Some(b) => b,
        None => {
            let help = tokio::process::Command::new(binary)
                .arg("--help")
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true)
                .output();
            let out = match tokio::time::timeout(Duration::from_secs(15), help).await {
                Ok(Ok(o)) => o,
                Ok(Err(e)) => return Err(FrontierError::Spawn(format!("{binary}: {e}"))),
                Err(_) => return Err(FrontierError::Spawn(format!("{binary} --help did not answer in 15s"))),
            };
            let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            let b = text.contains("dontAsk");
            if let Ok(mut m) = seen.lock() {
                m.insert(binary.to_string(), b);
            }
            b
        }
    };
    if offers {
        Ok(())
    } else {
        Err(FrontierError::Spawn(format!(
            "{binary} does not offer `--permission-mode dontAsk` (its --help does not list it). hexa runs every \
             delegate on an allowlist, never with permissions skipped, and needs Claude Code 2.1.302 or later"
        )))
    }
}

/// One `claude -p` call: the budget asked first, the answer's usage recorded
/// under `source`. `model` is passed as `--model` when given.
#[cfg(test)]
async fn run_claude(
    model: Option<&str>,
    caps: Option<RunCaps>,
    prompt: &str,
    cwd: &Path,
    timeout: Duration,
    source: &str,
    spend: &dyn SpendLog,
) -> Result<String, FrontierError> {
    run_claude_with(&claude_binary(), model, caps, &Scope::Complete, prompt, cwd, timeout, source, spend).await
}

/// [`run_claude`] on a named binary.
#[allow(clippy::too_many_arguments)]
async fn run_claude_with(
    binary: &str,
    model: Option<&str>,
    caps: Option<RunCaps>,
    scope: &Scope,
    prompt: &str,
    cwd: &Path,
    timeout: Duration,
    source: &str,
    spend: &dyn SpendLog,
) -> Result<String, FrontierError> {
    // Refuse to spend when the project's daily budget is reached.
    spend.check_budget().map_err(FrontierError::OverBudget)?;
    let mut cmd = tokio::process::Command::new(binary);
    // An edit is visible to the repository's hooks: its run id, its target,
    // and a ticket naming both while it runs (ADR-2610161730 §2).
    let _ticket = match scope {
        Scope::Edit { target, extra, .. } => {
            let run_id = new_run_id();
            cmd.env("HEXA_RUN_ID", &run_id).env("HEXA_TARGET_FILE", target);
            Some(Ticket::open(cwd, &run_id, target, extra))
        }
        _ => None,
    };
    let fut = cmd
        .args(claude_args_capped(model, caps, scope, prompt))
        // hexa's own prompt. The project's hooks run inside this claude and must
        // not treat it as a person's work: `route` once drafted workplans from the
        // harden reviewer prompts. `hexa hook` returns early when this is set.
        .env("HEXA_INTERNAL", "1")
        // Any commit this agent makes is hexa's, by identity: harden folds back
        // only commits made as hexa and stops on anyone else's (ADR-2611160730 §1).
        .env("GIT_AUTHOR_NAME", HEXA_GIT_NAME)
        .env("GIT_AUTHOR_EMAIL", HEXA_GIT_EMAIL)
        .env("GIT_COMMITTER_NAME", HEXA_GIT_NAME)
        .env("GIT_COMMITTER_EMAIL", HEXA_GIT_EMAIL)
        .current_dir(cwd)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        // A call past its deadline is dropped by the timeout below; without
        // this the agent kept running and spending, unrecorded, beside the
        // retry that replaced it. Not a process group of its own: Ctrl-C at
        // the terminal must still reach it.
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(timeout, fut).await {
        // Its usage and cost are recorded either way: they were spent.
        Ok(Ok(o)) => take_answer(&String::from_utf8_lossy(&o.stdout), source, spend),
        Ok(Err(e)) => Err(FrontierError::Spawn(format!("{binary}: {e}"))),
        Err(_) => {
            // A run that ends for any reason leaves its record (ADR-2611300700 §1);
            // what it spent before the deadline is not known, so it is absent.
            spend.record_frontier_run(&Value::Object(Default::default()), source, Outcome::Error);
            Err(FrontierError::Timeout(timeout))
        }
    }
}

/// [`Frontier`] on the operator's logged-in `claude` CLI. Both loops that
/// used it — the do-loop's frontier fallback and the adversarial harness —
/// spawned it themselves, identically; this is that spawn, once. What it
/// spends goes to `spend`.
pub struct ClaudeCli {
    spend: Arc<dyn SpendLog>,
    caps: RunCaps,
    binary: Option<String>,
}

impl ClaudeCli {
    /// Started with the ADR's default caps (ADR-2611300700 §4).
    pub fn new(spend: Arc<dyn SpendLog>) -> Self {
        Self { spend, caps: RunCaps::default(), binary: None }
    }

    /// Run `binary` in place of the `claude` on PATH (or `HEXA_CLAUDE_BINARY`).
    pub fn with_binary(mut self, binary: impl Into<String>) -> Self {
        self.binary = Some(binary.into());
        self
    }

    /// The project's caps, which every run starts with.
    pub fn with_caps(mut self, caps: RunCaps) -> Self {
        self.caps = caps;
        self
    }
}

#[async_trait]
impl Frontier for ClaudeCli {
    async fn run(&self, prompt: &str, cwd: &Path, timeout: Duration, source: &str) -> Result<String, FrontierError> {
        self.run_scoped(prompt, cwd, timeout, source, None, &Scope::Complete).await
    }

    /// A call that names no scope is a completion: no tools at all.
    async fn run_capped(
        &self,
        prompt: &str,
        cwd: &Path,
        timeout: Duration,
        source: &str,
        task_turns: Option<u32>,
    ) -> Result<String, FrontierError> {
        self.run_scoped(prompt, cwd, timeout, source, task_turns, &Scope::Complete).await
    }

    async fn run_scoped(
        &self,
        prompt: &str,
        cwd: &Path,
        timeout: Duration,
        source: &str,
        task_turns: Option<u32>,
        scope: &Scope,
    ) -> Result<String, FrontierError> {
        let caps = self.caps.lowered_by(task_turns, None);
        let binary = self.binary.clone().unwrap_or_else(claude_binary);
        require_dont_ask(&binary).await?;
        run_claude_with(&binary, None, Some(caps), scope, prompt, cwd, timeout, source, self.spend.as_ref()).await
    }

    /// A [`PinnedClaudeCli`] on `model`.
    fn on_model(&self, model: &str) -> Option<Arc<dyn Frontier>> {
        Some(Arc::new(PinnedClaudeCli {
            model: model.to_string(),
            spend: self.spend.clone(),
            caps: self.caps,
            binary: self.binary.clone(),
        }))
    }
}

/// [`ClaudeCli`] pinned to one model: it passes `--model` so the run uses the
/// model the operator named. The spend record still takes the model from the
/// answer's JSON, so it names what actually ran.
pub struct PinnedClaudeCli {
    model: String,
    spend: Arc<dyn SpendLog>,
    caps: RunCaps,
    binary: Option<String>,
}

#[async_trait]
impl Frontier for PinnedClaudeCli {
    async fn run(&self, prompt: &str, cwd: &Path, timeout: Duration, source: &str) -> Result<String, FrontierError> {
        self.run_scoped(prompt, cwd, timeout, source, None, &Scope::Complete).await
    }

    async fn run_capped(
        &self,
        prompt: &str,
        cwd: &Path,
        timeout: Duration,
        source: &str,
        task_turns: Option<u32>,
    ) -> Result<String, FrontierError> {
        self.run_scoped(prompt, cwd, timeout, source, task_turns, &Scope::Complete).await
    }

    async fn run_scoped(
        &self,
        prompt: &str,
        cwd: &Path,
        timeout: Duration,
        source: &str,
        task_turns: Option<u32>,
        scope: &Scope,
    ) -> Result<String, FrontierError> {
        let caps = self.caps.lowered_by(task_turns, None);
        let binary = self.binary.clone().unwrap_or_else(claude_binary);
        require_dont_ask(&binary).await?;
        run_claude_with(&binary, Some(&self.model), Some(caps), scope, prompt, cwd, timeout, source, self.spend.as_ref())
            .await
    }

    fn on_model(&self, model: &str) -> Option<Arc<dyn Frontier>> {
        Some(Arc::new(PinnedClaudeCli {
            model: model.to_string(),
            spend: self.spend.clone(),
            caps: self.caps,
            binary: self.binary.clone(),
        }))
    }
}

/// The text of a `claude -p --output-format json` answer, with its usage
/// recorded under `source` as one run (ADR-2611300700 §1). Plain text is
/// returned as is: an older CLI, or a run that printed something else, still
/// yields its output. An answer that stopped at a cap is that cap's error
/// (§4), recorded first: it was spent.
fn take_answer(stdout: &str, source: &str, spend: &dyn SpendLog) -> Result<String, FrontierError> {
    let Ok(v) = serde_json::from_str::<Value>(stdout.trim()) else {
        // Not a JSON answer: the run still happened, with nothing reported.
        spend.record_frontier_run(&Value::Object(Default::default()), source, Outcome::Success);
        return Ok(stdout.to_string());
    };
    let is_error = v.get("is_error").and_then(Value::as_bool).unwrap_or(false);
    let outcome = match v.get("subtype").and_then(Value::as_str) {
        Some(subtype) => outcome_of_subtype(subtype, is_error),
        None if is_error => Outcome::Error,
        None => Outcome::Success,
    };
    spend.record_frontier_run(&v, source, outcome);
    let turns = v.get("num_turns").and_then(Value::as_u64).map_or(String::new(), |t| format!(" after {t} turns"));
    match outcome {
        Outcome::TurnCap => Err(FrontierError::TurnCap(format!("claude stopped at its turn cap{turns}"))),
        Outcome::RunBudget => Err(FrontierError::RunBudget(format!("claude stopped at its dollar cap{turns}"))),
        Outcome::Success | Outcome::Error => {
            Ok(v.get("result").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| stdout.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spends nothing and records nothing.
    struct NoSpend;
    impl SpendLog for NoSpend {
        fn check_budget(&self) -> Result<(), String> {
            Ok(())
        }
        fn record_frontier(&self, _: &Value, _: u64, _: u64, _: Option<f64>, _: &str) {}
    }

    /// Remembers the outcome of each run it is told of.
    #[derive(Default)]
    struct Runs(std::sync::Mutex<Vec<Outcome>>);
    impl SpendLog for Runs {
        fn check_budget(&self) -> Result<(), String> {
            Ok(())
        }
        fn record_frontier(&self, _: &Value, _: u64, _: u64, _: Option<f64>, _: &str) {}
        fn record_frontier_run(&self, _: &Value, _: &str, outcome: Outcome) {
            self.0.lock().unwrap().push(outcome);
        }
    }

    /// ADR-2611300700 §1: a run leaves its record whatever it printed.
    #[test]
    fn an_answer_that_is_not_json_still_leaves_a_run() {
        let runs = Runs::default();
        assert_eq!(take_answer("plain text", "test", &runs).unwrap(), "plain text");
        assert_eq!(*runs.0.lock().unwrap(), vec![Outcome::Success]);
    }

    /// ADR-2611160730 §1: a commit made by a claude hexa started carries
    /// hexa's identity, so harden can tell it from a person's commit and fold
    /// it back instead of stopping (a real agent ignores "do not commit").
    #[tokio::test]
    async fn a_claude_hexa_starts_commits_as_hexa() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("claude");
        std::fs::write(
            &fake,
            "#!/bin/sh\necho \"$GIT_AUTHOR_NAME|$GIT_AUTHOR_EMAIL|$GIT_COMMITTER_NAME|$GIT_COMMITTER_EMAIL\" > ident.txt\necho '{\"result\":\"ok\"}'\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::env::set_var("HEXA_CLAUDE_BINARY", &fake);
        let r = run_claude(None, None, "p", dir.path(), Duration::from_secs(20), "test", &NoSpend).await;
        std::env::remove_var("HEXA_CLAUDE_BINARY");
        assert!(r.is_ok(), "{r:?}");
        let ident = std::fs::read_to_string(dir.path().join("ident.txt")).unwrap();
        assert_eq!(ident.trim(), format!("{HEXA_GIT_NAME}|{HEXA_GIT_EMAIL}|{HEXA_GIT_NAME}|{HEXA_GIT_EMAIL}"));
        assert_eq!((HEXA_GIT_NAME, HEXA_GIT_EMAIL), ("hexa-factory", "factory@hexa.local"), "the identity harden folds back");
    }

    /// A `claude` that runs past its timeout is stopped, not left running.
    /// harden retries a timed-out call (DEFAULT_RETRIES), and every lens and
    /// verifier has a 600 s deadline: an abandoned agent kept spending, with
    /// nothing recorded, beside the retry that replaced it.
    #[tokio::test]
    async fn a_claude_past_its_timeout_is_killed_not_abandoned() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("claude-slow");
        std::fs::write(&fake, "#!/bin/sh\necho $$ > pid.txt\nexec sleep 30\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        // A fork in a parallel test can briefly hold the script open for
        // writing (ETXTBSY, "Text file busy"): that is the test's race, not
        // the spawn under test, so try again.
        let runs = Runs::default();
        let mut r = Err(FrontierError::Spawn(String::new()));
        for _ in 0..20 {
            r = run_claude_with(&fake.display().to_string(), None, None, &Scope::Complete, "p", dir.path(), Duration::from_millis(1500), "test", &runs).await;
            if !matches!(&r, Err(FrontierError::Spawn(e)) if e.contains("os error 26")) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(matches!(r, Err(FrontierError::Timeout(_))), "{r:?}");
        // The run that timed out is recorded, its spend unknown (ADR-2611300700 §1).
        assert_eq!(runs.0.lock().unwrap().last(), Some(&Outcome::Error));
        let pid = std::fs::read_to_string(dir.path().join("pid.txt")).unwrap().trim().to_string();
        assert!(!pid.is_empty());
        // gone, or a zombie waiting to be reaped: either way it runs no more
        let running = || {
            let o = std::process::Command::new("ps").args(["-o", "stat=", "-p", &pid]).output().unwrap();
            let st = String::from_utf8_lossy(&o.stdout).trim().to_string();
            !st.is_empty() && !st.starts_with('Z')
        };
        for _ in 0..40 {
            if !running() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::process::Command::new("kill").args(["-9", &pid]).status();
        panic!("the timed-out claude (pid {pid}) is still running");
    }

    #[test]
    fn the_answer_text_comes_out_of_the_json_envelope() {
        let out = r#"{"type":"result","is_error":false,"result":"the review","total_cost_usd":0.0123,"usage":{"input_tokens":1200,"output_tokens":300}}"#;
        assert_eq!(take_answer(out, "test", &NoSpend).unwrap(), "the review");
    }

    #[test]
    fn plain_text_passes_through() {
        assert_eq!(take_answer("not json\n", "test", &NoSpend).unwrap(), "not json\n");
    }

    #[test]
    fn no_model_passes_no_model_flag_and_the_prompt_follows_print() {
        let args = claude_args(None, "p");
        assert!(!args.iter().any(|a| a == "--model"));
        assert_eq!(args[..2], ["-p".to_string(), "p".to_string()]);
    }

    #[test]
    fn a_chained_evidence_is_allowed_whole_and_by_its_parts() {
        assert_eq!(
            evidence_commands("cargo fmt --check && cargo test; echo done"),
            vec!["cargo fmt --check && cargo test; echo done", "cargo fmt --check", "cargo test", "echo done"]
        );
        assert_eq!(evidence_commands("cargo test"), vec!["cargo test"]);
    }

    #[test]
    fn a_model_is_passed_after_the_model_flag() {
        let args = claude_args(Some("claude-opus-5-5"), "p");
        let i = args.iter().position(|a| a == "--model").expect("--model");
        assert_eq!(args[i + 1], "claude-opus-5-5");
    }

    #[test]
    fn the_cli_can_be_pinned_to_a_model() {
        assert!(ClaudeCli::new(Arc::new(NoSpend)).on_model("m").is_some());
    }
}
