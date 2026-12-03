//! ReAct tool-use loop for the single-agent executor (ADR-2606071XXX).
//!
//! The default `hexa do` path. Where `direct_exec` makes ONE edit per attempt,
//! this lets the agent *explore* before editing — grep callers, read neighbours,
//! `cargo_check` — then commit through the same evidence gate. It reuses the
//! proven `simple_agent` tool-call parsing (native function-calling with a
//! text-mode JSON fallback) + the curated, already-guarded `ToolRegistry`, and
//! keeps the transcript bounded via `compress` (ADR-2606071XXX, cf. RLM
//! arXiv:2512.24601). The terminal action `propose_edit` runs the task's evidence
//! command and only commits on exit 0 — the same guarantee as the single-shot path.
//!
//! Safeguards: curated read/verify tool allowlist (no arbitrary shell, no
//! persona/side-effecting tools), per-tool guards inherited from the registry
//! (path allowlist, critical-path block, subprocess timeouts, output caps),
//! `max_steps` + duplicate-call detection + a no-progress guard, and the evidence
//! gate as the ultimate authority on what commits.

use std::time::Duration;

use serde_json::{json, Value};

use crate::compress::{cap_str, CompressOpts, Transcript};
use crate::direct_exec::{self, DirectResult, DirectTask, Edit};
use crate::simple_agent::{
    assistant_turn_content, extract_tool_uses, normalize_tool_input, strip_metadata_fields,
};
use crate::direct_exec::ExecDeps;
use crate::tool_registry::ToolRegistry;
// The handoff and the pick are pure, in the domain; the loop reaches them
// through their ports (ADR-2611291404 §2, §5).
use hexa_core::ports::consensus::{pick_consensus, CandidatePatch};
use hexa_core::ports::handoff::{fingerprint, handoff_from, Attempt, HandoffCaps, Signal};

const DEFAULT_MAX_STEPS: u32 = 12;
const MAX_TOKENS: u32 = 4096;
/// When the compressed transcript still exceeds this, summarize the older region
/// with one cheap-model call (the LLM half of the hybrid compression). The one
/// budget both compression layers share (ADR-2611050000, amendment).
const MAX_CTX_TOKENS: usize = crate::compress::LOOP_BUDGET_TOKENS;
const NO_PROGRESS_LIMIT: u32 = 3;
/// Failed tool calls in a row that stop a candidate early (ADR-2611291404 §1),
/// unless `.hexa/project.json → inference.escalate.failed_calls` says otherwise.
const DEFAULT_FAILED_CALLS: u32 = 4;
/// The most samples one run may start (ADR-2611291404 §4).
pub const MAX_SAMPLES: u32 = 8;
/// A sample's temperature: samples at zero would mostly repeat one another.
const SAMPLE_TEMPERATURE: f64 = 0.7;

/// What one candidate did, gathered as it ran, for the handoff to the next
/// one and for the pick among samples (ADR-2611291404 §1, §2, §5).
#[derive(Debug, Default)]
struct Trace {
    attempt: Attempt,
    /// In a sample, the target's content and the diff of the edit that
    /// passed its evidence: kept for the pick, not committed.
    passed: Option<(String, String)>,
}

/// What the run's candidates did, for its run record (ADR-2611291404 §7).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cascade {
    /// The signal that last stopped a candidate early, by its name.
    pub escalated: Option<String>,
    /// The size of the last handoff given to a next candidate.
    pub handoff_bytes: Option<u64>,
    /// Samples run of the first model; 1 without `--samples`.
    pub samples: u32,
    /// How many samples passed their evidence, when more than one ran.
    pub passing_samples: Option<u32>,
    /// The sample whose patch was picked and committed.
    pub picked: Option<u32>,
}

/// K for the failed-calls signal: `inference.escalate.failed_calls`, else 4.
fn failed_calls_limit() -> u32 {
    std::fs::read_to_string(direct_exec::repo_root().join(".hexa").join("project.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.pointer("/inference/escalate/failed_calls").and_then(Value::as_u64))
        .filter(|&k| k > 0)
        .map(|k| u32::try_from(k).unwrap_or(u32::MAX))
        .unwrap_or(DEFAULT_FAILED_CALLS)
}

/// A unified diff of one file's edit: the lines between the common head and
/// the common tail, removed then added. The edits the loop makes are one
/// replacement or one append, so one hunk says all of it.
fn line_diff(path: &str, before: &str, after: &str) -> String {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (gone, came) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    if gone.is_empty() && came.is_empty() {
        return String::new();
    }
    let mut d = format!(
        "--- a/{path}\n+++ b/{path}\n@@ -{},{} +{},{} @@\n",
        head + 1,
        gone.len(),
        head + 1,
        came.len()
    );
    for l in gone {
        d.push_str(&format!("-{l}\n"));
    }
    for l in came {
        d.push_str(&format!("+{l}\n"));
    }
    d
}

/// Read/verify tools the loop may call. No arbitrary shell; no persona or
/// side-effecting tools (adr_draft/workplan_emit/delegate/escalate/web_search).
/// The terminal edit is `propose_edit`, handled specially below.
const ALLOWED_TOOLS: &[&str] =
    &["repo_read", "repo_read_symbol", "repo_grep", "cargo_check", "typescript_check", "dep_audit", "secret_scan"];

/// Resolve the model for the loop. The ReAct loop needs a strong tool-caller
/// (local code models are unreliable at multi-step function-calling), so it has
/// its OWN setting, distinct from the single-shot default. Precedence:
/// explicit `--model` → `HEXA_REACT_MODEL` env → `.hexa/project.json`
/// `inference.react_model` → the single-shot default.
pub(crate) fn resolve_react_model(task: &DirectTask) -> Option<String> {
    if let Some(m) = &task.model {
        if !m.is_empty() {
            return Some(m.clone());
        }
    }
    if let Ok(m) = std::env::var("HEXA_REACT_MODEL") {
        if !m.is_empty() {
            return Some(m);
        }
    }
    if let Some(m) = react_model_from_config() {
        return Some(m);
    }
    direct_exec::resolve_model(task)
}

fn react_model_from_config() -> Option<String> {
    let path = direct_exec::repo_root().join(".hexa").join("project.json");
    let raw = std::fs::read_to_string(path).ok()?;
    let v: serde_json::Value = serde_json::from_str(&raw).ok()?;
    v.get("inference")?
        .get("react_model")?
        .as_str()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

/// Run the ReAct loop end-to-end. Returns the result, the number of steps
/// (tool calls) taken, the model used, for the run feed, and what the
/// candidate did, for a next one (ADR-2611291404 §2). With `reset`, a failed
/// candidate in the operator's tree puts back what it changed beyond its
/// file, so the next candidate starts from the run's base (§3).
async fn react_execute(deps: &ExecDeps, task: DirectTask, reset: bool) -> (DirectResult, u32, String, Trace) {
    if let Some(e) = direct_exec::managed_timeout() {
        return (DirectResult::err(e), 0, resolve_react_model(&task).unwrap_or_default(), Trace::default());
    }
    // Serialize against every other run on this repository, in any process.
    let _tree_lock = match direct_exec::lock_tree(&direct_exec::repo_root()).await {
        Ok(l) => l,
        Err(e) => return (DirectResult::err(e), 0, resolve_react_model(&task).unwrap_or_default(), Trace::default()),
    };
    // ADR-2606071323: confine the run to its own worktree unless the operator
    // opted out (`isolate:false`). Never silently fall back to the operator tree.
    let isolate = direct_exec::want_isolation(&task);
    let slug = crate::direct_workspace::next_run_slug();
    let workspace = match crate::direct_workspace::RunWorkspace::acquire(&slug, isolate, deps.worktrees.clone(), direct_exec::repo_root()) {
        Ok(w) => w,
        Err(e) => {
            return (
                DirectResult::err(format!("workspace: {e}")),
                0,
                resolve_react_model(&task).unwrap_or_default(),
                Trace::default(),
            )
        }
    };
    if let Err(e) = workspace.assert_off_operator_tree() {
        workspace.finish(false);
        return (DirectResult::err(e), 0, resolve_react_model(&task).unwrap_or_default(), Trace::default());
    }
    let repo_root = workspace.workdir().to_path_buf();
    let factory = workspace.is_isolated();
    let before = direct_exec::managed_snapshot(&repo_root, &task);
    let start_dirty = direct_exec::dirty_paths(&repo_root).await;
    let mut trace = Trace::default();
    let (result, steps, model) = react_attempts(deps, &task, &repo_root, factory, &mut trace).await;
    direct_exec::managed_restore(before, &result);
    if reset && !result.ok && !factory {
        reset_between_candidates(&repo_root, &task, &start_dirty).await;
    }
    workspace.finish(result.ok);
    (result, steps, model, trace)
}

/// Put back, in the operator's tree, what a failed candidate changed beyond
/// its file since it started: its evidence may write files, and the next
/// candidate must start from the run's base commit (ADR-2611291404 §3). Each
/// file is copied under the state directory first, and named, because the
/// operator's own edits made meanwhile cannot be told apart.
async fn reset_between_candidates(repo_root: &std::path::Path, task: &DirectTask, start_dirty: &[String]) {
    let changed = direct_exec::unlisted_changes(repo_root, start_dirty, &task.file, &task.also).await;
    if changed.is_empty() {
        return;
    }
    let keep = crate::state_dir().join("restored").join(crate::direct_workspace::next_run_slug());
    for p in &changed {
        let from = repo_root.join(p);
        if from.is_file() {
            let to = keep.join(p);
            if let Some(dir) = to.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::copy(&from, &to);
        }
    }
    let kept = direct_exec::restore_unlisted(repo_root, &changed).await;
    eprintln!(
        "⬡ reset {} file(s) the failed candidate changed, before the next one starts (copies in {}): {}",
        changed.len() - kept.len(),
        keep.display(),
        changed.join(", ")
    );
}

/// What one ReAct run used, summed over its model calls (ADR-2611300700 §1).
struct RunTally {
    run_id: String,
    calls: u32,
    usage: hexa_core::ports::run_cost::RunUsage,
    /// The one upstream the run's steps go to (§7).
    pin: hexa_core::ports::run_cost::UpstreamPin,
    /// The run was ever pinned, so its row says how often it moved.
    pinned: bool,
    /// The run asked a model at least once, even if no call came back.
    asked: bool,
}

impl RunTally {
    fn add(&mut self, body: &Value) {
        let n = |k: &str| body.pointer(&format!("/usage/{k}")).and_then(Value::as_u64).unwrap_or(0);
        self.calls += 1;
        self.usage.input_tokens += n("input_tokens");
        self.usage.output_tokens += n("output_tokens");
        self.usage.cache_read_tokens += n("cache_read_tokens");
        self.usage.cache_write_tokens += n("cache_write_tokens");
        self.pin.on_served(body.pointer("/telemetry/upstream").and_then(Value::as_str));
        self.pinned |= self.pin.pinned().is_some();
    }
}

/// The ReAct loop, recorded as one run: its calls carry the run's id, and one
/// `"kind":"run"` row says how it ended (ADR-2611300700 §1, §4).
async fn react_attempts(
    deps: &ExecDeps,
    task: &DirectTask,
    repo_root: &std::path::Path,
    factory: bool,
    trace: &mut Trace,
) -> (DirectResult, u32, String) {
    let mut tally = RunTally {
        run_id: hexa_infer::new_run_id(),
        calls: 0,
        usage: Default::default(),
        pin: Default::default(),
        pinned: false,
        asked: false,
    };
    let out = react_loop(deps, task, repo_root, factory, &mut tally, trace).await;
    record_react_run(&tally, &out.0, &out.2);
    out
}

/// One run row for a ReAct run that called a model at least once.
fn record_react_run(tally: &RunTally, result: &DirectResult, model: &str) {
    use hexa_core::ports::run_cost::{cost, flags, Outcome, RunRecord};
    // A run that never reached a model spent nothing and leaves no row; one
    // whose first call failed still ended, and says so (§1).
    if !tally.asked {
        return;
    }
    let outcome = match (result.ok, result.code()) {
        (true, _) => Outcome::Success,
        (false, Some("turn-cap")) => Outcome::TurnCap,
        _ => Outcome::Error,
    };
    let mut usage = tally.usage.clone();
    usage.turns = Some(tally.calls);
    let settings = hexa_infer::run_settings();
    hexa_infer::record_run(&RunRecord {
        run_id: tally.run_id.clone(),
        source: "react".into(),
        model: model.to_string(),
        cost_usd: cost(&usage, hexa_infer::run_rates(model).as_ref()),
        flags: flags(&usage, outcome, &settings.cache),
        usage,
        outcome,
        upstream_switches: tally.pinned.then(|| tally.pin.switches()),
    });
}

/// The ReAct loop body, run inside the resolved workspace (ADR-2606071323).
async fn react_loop(
    deps: &ExecDeps,
    task: &DirectTask,
    repo_root: &std::path::Path,
    factory: bool,
    tally: &mut RunTally,
    trace: &mut Trace,
) -> (DirectResult, u32, String) {
    trace.attempt.evidence = task.evidence.clone();
    let Some(model) = resolve_react_model(task) else {
        return (
            DirectResult::err(direct_exec::NO_MODEL_CONFIGURED.to_string()),
            0,
            String::new(),
        );
    };
    if let Err(e) = direct_exec::refuse_credentials(&task.file, &task.also) {
        return (DirectResult::err(e), 0, model);
    }
    let max_steps = task.max_steps.unwrap_or(DEFAULT_MAX_STEPS).clamp(1, 40);
    let abs_path = repo_root.join(&task.file);
    // Snapshot pre-run dirty files so the commit includes the supporting files the
    // evidence depends on (do-loop commit-gap fix).
    let start_dirty = direct_exec::dirty_paths(repo_root).await;
    if let Err(e) = direct_exec::refuse_dirty_riders(repo_root, task, &start_dirty) {
        return (DirectResult::err(e), 0, model);
    }

    let mut result = DirectResult {
        ok: false,
        attempts: 0,
        edit_applied: false,
        committed: None,
        evidence_passed: false,
        evidence_output: String::new(),
        error: None,

        restored_unlisted: Vec::new(),
        left_modified: Vec::new(),
    };

    let context_block = direct_exec::gather_context(&*deps.memory, task).await;
    let registry = deps.tools.clone();
    let tools_schema = curated_schema(&registry);
    let system_prompt = system_prompt_for(repo_root, &tools_schema);
    let seed = build_seed(task, &context_block, &abs_path);
    // Clamped on entry and collapsed only at batch points, so each step's
    // request starts with the last one's and the cache holds (ADR-2611300700 §6).
    let mut messages = Transcript::new(json!({ "role": "user", "content": seed }), CompressOpts::default());


    let mut prior_successes: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut steps = 0u32;
    let mut no_progress = 0u32;
    // The stage signals (ADR-2611291404 §1): failed calls in a row, and the
    // fingerprints of the evidence failures seen so far.
    // Failed calls end a candidate early only when another follows it: the
    // signal exists to move on, and a lone candidate that runs out of steps
    // is turn-capped instead (ADR-2611300700 §4). An identical failure ends
    // any candidate.
    let failed_limit = if task.has_next { failed_calls_limit() } else { u32::MAX };
    let mut failed_in_a_row = 0u32;
    let mut failures_seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let temp_root = std::env::temp_dir().display().to_string();
    let commit = task.sample.is_none();
    let mut stopped: Option<Signal> = None;

    'steps: for _ in 0..max_steps {
        // No model call past the managed deadline (ADR-2610281500 §8).
        if let Some(e) = direct_exec::managed_timeout() {
            result.error = Some(e);
            break;
        }
        // Compress the transcript before each call; LLM-summarize on overflow,
        // at most once. The `compression` envelope tells hexa-infer this
        // request is already compressed, so it does not compress it again.
        let step = messages.prepare(MAX_CTX_TOKENS, |sent| summarize_overflow(&model, sent)).await;

        let mut req = json!({
            "model": model,
            "max_tokens": MAX_TOKENS,
            "system": system_prompt,
            "tools": tools_schema,
            "messages": step.messages,
            hexa_infer::ports::COMPRESSION_KEY: step.envelope(),
            // One run: each call is recorded under its id (ADR-2611300700 §1),
            // and the cache marker moves with the transcript (§5).
            "run_id": tally.run_id,
            "source": "react",
            "cache_control": true,
            "upstream": tally.pin.pinned(),
        });
        if task.sample.is_some() {
            req["temperature"] = json!(SAMPLE_TEMPERATURE);
        }
        // A library call. This was a POST to 127.0.0.1:$HEXA_NEXUS_PORT, which is why the ReAct
        // loop could not run without a daemon up. The request and the reply keep the daemon
        // route's exact JSON shape, so `extract_tool_uses` below is untouched.
        tally.asked = true;
        let mut reply = hexa_infer::complete_raw(&req).await;
        // A pinned upstream that fails moves the run, once, to today's routing (§7).
        if reply.is_err() && tally.pin.on_failure() {
            req["upstream"] = Value::Null;
            reply = hexa_infer::complete_raw(&req).await;
        }
        let body: Value = match reply {
            Ok(v) => {
                tally.add(&v);
                v
            }
            Err(e) => {
                result.error = Some(format!("inference: {}", e));
                break;
            }
        };

        let (assistant_text, tool_uses) = extract_tool_uses(&body);

        if tool_uses.is_empty() {
            // Model emitted no action — it's either done or stuck. Without a
            // committed edit that's a failure (nothing shipped).
            if !result.ok && result.error.is_none() {
                result.error = Some(format!(
                    "loop ended with no edit: {}",
                    assistant_text.chars().take(240).collect::<String>()
                ));
            }
            break;
        }

        messages.push(json!({
            "role": "assistant",
            "content": assistant_turn_content(&assistant_text, &tool_uses),
        }));

        let mut tool_results: Vec<Value> = Vec::new();
        let mut made_progress = false;

        for tu in &tool_uses {
            steps += 1;
            trace.attempt.steps = steps;

            // Terminal action: apply the edit + evidence gate (+ commit on pass).
            if tu.name == "propose_edit" {
                made_progress = true;
                // No evidence past the managed deadline (§8).
                if let Some(e) = direct_exec::managed_timeout() {
                    result.error = Some(e);
                    result.attempts = steps;
                    return (result, steps, model);
                }
                tracing::info!(step = steps, args = %serde_json::to_string(&tu.input).unwrap_or_default().chars().take(300).collect::<String>(), "react: propose_edit");
                match apply_and_verify(&abs_path, repo_root, task, &tu.input, factory, &start_dirty, commit).await {
                    EditOutcome::Committed(hash) => {
                        tracing::info!(step = steps, %hash, "react: propose_edit COMMITTED");
                        result.edit_applied = true;
                        result.evidence_passed = true;
                        result.committed = Some(hash);
                        result.ok = true;
                        result.attempts = steps;
                        return (result, steps, model);
                    }
                    EditOutcome::Passed { content, diff } => {
                        // A sample keeps its passing edit for the pick (ADR-2611291404 §5).
                        tracing::info!(step = steps, "react: propose_edit passed (sample, kept for the pick)");
                        result.edit_applied = true;
                        result.evidence_passed = true;
                        result.ok = true;
                        result.attempts = steps;
                        touched(trace, &task.file);
                        trace.attempt.diff = diff.clone();
                        trace.passed = Some((content, diff));
                        return (result, steps, model);
                    }
                    EditOutcome::EvidenceFailed { detail: msg, output, diff } => {
                        tracing::warn!(step = steps, detail = %msg.chars().take(200).collect::<String>(), "react: propose_edit evidence FAILED (reverted)");
                        result.edit_applied = true;
                        result.evidence_output = msg.chars().take(4000).collect();
                        tool_results.push(tool_result_block(&tu.id, false, &json!({ "evidence": "failed", "detail": msg })));
                        touched(trace, &task.file);
                        trace.attempt.diff = diff;
                        // The call ran; only its evidence failed.
                        failed_in_a_row = 0;
                        if !failures_seen.insert(fingerprint(&output, &temp_root)) {
                            trace.attempt.output = output;
                            stopped = Some(Signal::SameFailure);
                            break 'steps;
                        }
                        trace.attempt.output = output;
                    }
                    EditOutcome::ApplyFailed(msg) => {
                        tracing::warn!(step = steps, detail = %msg, "react: propose_edit apply FAILED");
                        tool_results.push(tool_result_block(&tu.id, false, &json!({ "apply": "failed", "detail": msg })));
                        failed_in_a_row += 1;
                        if failed_in_a_row >= failed_limit {
                            stopped = Some(Signal::FailedCalls);
                            break 'steps;
                        }
                    }
                    EditOutcome::CommitFailed(msg) => {
                        // Terminal, and honest about which half worked. Retrying
                        // cannot help: the edit is right and git is the problem.
                        tracing::warn!(step = steps, detail = %msg, "react: evidence PASSED, commit failed");
                        result.edit_applied = true;
                        result.evidence_passed = true;
                        result.committed = None;
                        result.ok = false;
                        result.attempts = steps;
                        result.error = Some(msg);
                        return (result, steps, model);
                    }
                }
                continue;
            }

            // Safeguard: only the curated read/verify tools are dispatchable.
            if !ALLOWED_TOOLS.contains(&tu.name.as_str()) {
                tool_results.push(tool_result_block(
                    &tu.id,
                    false,
                    &json!({ "error": format!("tool '{}' is not permitted in the edit loop; allowed: {:?} + propose_edit", tu.name, ALLOWED_TOOLS) }),
                ));
                failed_in_a_row += 1;
                if failed_in_a_row >= failed_limit {
                    stopped = Some(Signal::FailedCalls);
                    break 'steps;
                }
                continue;
            }

            let normalized = normalize_tool_input(&tu.name, tu.input.clone());
            let sig = format!(
                "{}:{}",
                tu.name,
                serde_json::to_string(&strip_metadata_fields(&normalized)).unwrap_or_default()
            );
            if prior_successes.contains(&sig) {
                tool_results.push(tool_result_block(&tu.id, true, &json!({ "skipped": "duplicate of a prior successful call — use the earlier result" })));
                continue;
            }

            made_progress = true;
            let res = registry.execute(&tu.name, normalized.clone()).await;
            tracing::info!(step = steps, tool = %tu.name, ok = res.ok, args = %serde_json::to_string(&normalized).unwrap_or_default().chars().take(160).collect::<String>(), "react: tool");
            if res.ok {
                prior_successes.insert(sig);
                failed_in_a_row = 0;
                if tu.name == "repo_read" {
                    if let Some(path) = normalized.get("path").and_then(Value::as_str) {
                        if !trace.attempt.read.iter().any(|p| p == path) {
                            trace.attempt.read.push(path.to_string());
                        }
                    }
                }
            } else {
                failed_in_a_row += 1;
            }
            let payload = json!({
                "ok": res.ok,
                "output": res.output,
                "error": res.error,
                "truncated": res.truncated,
            });
            tool_results.push(tool_result_block(&tu.id, res.ok, &payload));
            if failed_in_a_row >= failed_limit {
                stopped = Some(Signal::FailedCalls);
                break 'steps;
            }
        }

        // No-progress guard: terminate if the model just churns duplicates.
        if made_progress {
            no_progress = 0;
        } else {
            no_progress += 1;
            if no_progress >= NO_PROGRESS_LIMIT {
                result.error = Some("no progress (repeated/duplicate tool calls)".into());
                stopped = Some(Signal::NoProgress);
                break;
            }
        }

        if !tool_results.is_empty() {
            messages.push(json!({ "role": "user", "content": tool_results }));
        }
    }

    if let Some(signal @ (Signal::FailedCalls | Signal::SameFailure)) = stopped {
        // Stopped before its step limit: the next candidate starts (§1).
        result.error = Some(format!(
            "stopped early ({}) after {} step(s), before its limit of {}",
            signal.as_str(),
            steps,
            max_steps
        ));
    }
    if !result.ok && result.error.is_none() {
        // Out of steps is the loop's turn cap (ADR-2611300700 §4).
        stopped = Some(Signal::StepLimit);
        result.error = Some(format!(
            "{}exhausted {} steps without a passing evidence-gated edit",
            direct_exec::TURN_CAP_PREFIX,
            max_steps
        ));
    }
    trace.attempt.signal = stopped;
    trace.attempt.steps = steps;
    result.attempts = steps;
    (result, steps, model)
}

/// Record that the candidate changed `file`, once.
fn touched(trace: &mut Trace, file: &str) {
    if !trace.attempt.touched.iter().any(|p| p == file) {
        trace.attempt.touched.push(file.to_string());
    }
}

enum EditOutcome {
    Committed(String),
    /// A sample's edit passed and is kept, uncommitted, for the pick
    /// (ADR-2611291404 §5): the file's new content and its diff.
    Passed { content: String, diff: String },
    /// The evidence failed: the message for the model, the raw output and the
    /// reverted diff, for the next candidate's handoff (§2).
    EvidenceFailed { detail: String, output: String, diff: String },
    ApplyFailed(String),
    /// The gate passed and `git commit` did not.
    ///
    /// Its own variant because the old code returned `ApplyFailed("commit: …")`
    /// — so a correct, gate-passing change was reported as a failed *apply*,
    /// the CLI printed "did not pass evidence" when evidence had passed, and
    /// the fix was reverted and thrown away. In a fresh clone with no
    /// `git config user.email` that is every run, and the only clue was a
    /// one-line git error buried above a passing test summary.
    CommitFailed(String),
}


/// Apply a proposed edit, run the evidence command, commit on pass. On an APPLY
/// or EVIDENCE failure the edit is REVERTED so each `propose_edit` is atomic
/// (the next one matches against the original file, not a half-applied one).
/// A COMMIT failure is different and is not reverted — see [`EditOutcome::CommitFailed`].
async fn apply_and_verify(
    abs_path: &std::path::Path,
    repo_root: &std::path::Path,
    task: &DirectTask,
    input: &Value,
    factory: bool,
    start_dirty: &[String],
    commit: bool,
) -> EditOutcome {
    let edit = match parse_propose_edit(input) {
        Ok(e) => e,
        Err(e) => return EditOutcome::ApplyFailed(e),
    };
    let content = match std::fs::read_to_string(abs_path) {
        Ok(c) => c,
        Err(e) => return EditOutcome::ApplyFailed(format!("read {}: {}", task.file, e)),
    };
    if let Err(e) = direct_exec::apply_edit(abs_path, &content, &edit) {
        return EditOutcome::ApplyFailed(e);
    }
    let after = std::fs::read_to_string(abs_path).unwrap_or_default();
    let diff = line_diff(&task.file, &content, &after);
    let (passed, output) = direct_exec::run_evidence(&task.evidence, repo_root).await;
    let verdict = direct_exec::evidence_verdict(passed, &output, task.uncounted);
    if verdict.passes() && !commit {
        return EditOutcome::Passed { content: after, diff };
    }
    if verdict.passes() {
        match direct_exec::commit_with_also(
            repo_root,
            &task.file,
            &direct_exec::commit_instruction(task),
            factory,
            start_dirty,
            &task.also,
        )
        .await
        {
            Ok(hash) => EditOutcome::Committed(hash),
            Err(e) => {
                // Do NOT revert. The change passed the gate; it is correct work,
                // and deleting it because git could not record it destroys the
                // only valuable thing the run produced. Leave it in the working
                // tree and unstage, so the operator finds a clean diff rather
                // than a staged fix sitting behind a reverted file.
                let _ = direct_exec::child_std("git")
                    .args(["reset", "-q", "--"])
                    .arg(&task.file)
                    .args(existing_also(repo_root, &task.also))
                    .current_dir(repo_root)
                    .output();
                EditOutcome::CommitFailed(direct_exec::commit_failure_hint(&e))
            }
        }
    } else {
        let _ = std::fs::write(abs_path, &content); // revert the failed edit
        let shown: String = output.chars().take(1800).collect();
        let detail = format!(
            "{} The edit was reverted; read the error, then propose a corrected edit.",
            direct_exec::evidence_failure(&task.evidence, &verdict, &shown)
        );
        EditOutcome::EvidenceFailed { detail, output, diff }
    }
}

fn parse_propose_edit(input: &Value) -> Result<Edit, String> {
    let new_string = input
        .get("new_string")
        .or_else(|| input.get("content"))
        .or_else(|| input.get("code"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let old_string = input
        .get("old_string")
        .or_else(|| input.get("old"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let mode_in = input.get("mode").and_then(|v| v.as_str()).unwrap_or("");
    let mode = if mode_in == "append" || mode_in == "replace" {
        mode_in.to_string()
    } else if !old_string.trim().is_empty() {
        "replace".to_string()
    } else {
        "append".to_string()
    };
    if new_string.trim().is_empty() {
        return Err("propose_edit needs a non-empty new_string".into());
    }
    if mode == "replace" && old_string.trim().is_empty() {
        return Err("propose_edit mode=replace needs old_string (the exact existing snippet)".into());
    }
    Ok(Edit { mode, old_string, new_string })
}

fn tool_result_block(id: &str, ok: bool, payload: &Value) -> Value {
    json!({
        "type": "tool_result",
        "tool_use_id": id,
        "content": serde_json::to_string(payload).unwrap_or_default(),
        "is_error": !ok,
    })
}

/// The curated tool schema: the read/verify allowlist + the terminal propose_edit.
pub fn curated_schema(registry: &ToolRegistry) -> Value {
    let mut arr: Vec<Value> = Vec::new();
    for name in ALLOWED_TOOLS {
        if let Some(t) = registry.get(name) {
            arr.push(json!({
                "name": t.name(),
                "description": t.description(),
                "input_schema": t.input_schema(),
            }));
        }
    }
    arr.push(json!({
        "name": "propose_edit",
        "description": "Apply your edit to the target file and run the evidence command. On evidence pass it COMMITS and the task is done; on fail the edit is reverted and you get the error to correct. This is the ONLY way to finish — stop calling read tools and call this when ready.",
        "input_schema": {
            "type": "object",
            "properties": {
                "mode": { "type": "string", "enum": ["append", "replace"], "description": "append code to the file end, or replace an exact existing snippet" },
                "old_string": { "type": "string", "description": "mode=replace only: the exact existing snippet, copied verbatim (must occur exactly once)" },
                "new_string": { "type": "string", "description": "the code to append, or the replacement snippet" }
            },
            "required": ["mode", "new_string"]
        }
    }));
    Value::Array(arr)
}

/// Where a person records the bench result for `repo_read_symbol`
/// (ADR-2611291406 §5), relative to the project root.
pub const SYMBOL_READ_BENCH: &str = "docs/benchmarks/ADR-2611291406.json";

/// The do-loop's system prompt for the project at `repo_root`
/// (ADR-2611291406 §5).
///
/// It tells the model to use `repo_read_symbol` first only when a person has
/// recorded, at [`SYMBOL_READ_BENCH`], a `hexa bench agentic --repeat`
/// comparison whose verdict is `better`: fewer tokens per solved task, the
/// pass rate not worse, outside the noise floor. Without one, both read
/// tools are offered alike.
pub fn system_prompt_for(repo_root: &std::path::Path, tools_schema: &Value) -> String {
    let mut s = build_system_prompt(tools_schema);
    if symbol_read_measured_better(repo_root) {
        s.push_str(
            "Reading code: use repo_read_symbol first to read a function or type by name; fall back \
             to repo_read when it returns `fallback` or you need the whole file.\n\n",
        );
    }
    s
}

/// Whether the recorded bench verdict for `repo_read_symbol` is `better`.
fn symbol_read_measured_better(repo_root: &std::path::Path) -> bool {
    std::fs::read_to_string(repo_root.join(SYMBOL_READ_BENCH))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .is_some_and(|v| v.get("verdict").and_then(|x| x.as_str()) == Some("better"))
}

fn build_system_prompt(tools_schema: &Value) -> String {
    let mut s = String::from(
        "You are a focused hexa coding agent editing ONE file to satisfy a task, verified by an \
         evidence command. Work in a ReAct loop: explore with the read/verify tools, then apply \
         your change with propose_edit.\n\n\
         RESPONSE FORMAT — two protocols accepted:\n\
         1) NATIVE TOOL-USE (preferred): emit tool calls via your client's function-calling.\n\
         2) TEXT-MODE FALLBACK (local models without native tool-use): emit a fenced block \
         ```json\n{ \"tool\": \"<name>\", \"args\": { ... } }\n``` per call.\n\n\
         Rules:\n\
         - Use EXACTLY the key names from each tool's input_schema.\n\
         - Explore only as much as you need (grep consumers, read neighbours, cargo_check) — every \
         observation costs context.\n\
         - FINISH by calling propose_edit. It runs the evidence command and commits on pass; on \
         fail the edit is reverted and you correct it. Do not stop without a successful propose_edit.\n\
         - Make the SMALLEST change that satisfies the task; keep surrounding code byte-for-byte identical.\n\n\
         === Tools (use input_schema exactly) ===\n\n",
    );
    if let Some(arr) = tools_schema.as_array() {
        for t in arr {
            let name = t.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let desc = t.get("description").and_then(|v| v.as_str()).unwrap_or("");
            let schema = t.get("input_schema").map(|v| v.to_string()).unwrap_or_default();
            s.push_str(&format!("- {} — {}\n  input_schema: {}\n\n", name, desc, schema));
        }
    }
    s
}

fn build_seed(task: &DirectTask, context: &str, abs_path: &std::path::Path) -> String {
    let mut s = String::new();
    if let Some((k, n)) = task.sample {
        // First, so the sample knows it is one of several (ADR-2611291404 §5).
        s.push_str(&format!(
            "This is sample {k} of {n}: other samples work on the same task in their own trees, \
             and the passing edits are compared. Make your own best edit.\n\n"
        ));
    }
    s.push_str(&format!("TASK: {}\n\nTARGET FILE: {}\n\n", task.instruction, task.file));
    if !context.is_empty() {
        s.push_str("PROJECT CONTEXT (read-only grounding — how the file connects + lessons learned):\n");
        s.push_str(context);
        s.push_str("\n\n");
    }
    // Seed the current file (windowed) so the agent doesn't have to spend a step
    // reading it; it can still repo_read others.
    if let Ok(content) = std::fs::read_to_string(abs_path) {
        let window = direct_exec::ground_window(&content, &task.instruction);
        s.push_str(&format!(
            "CURRENT CONTENT of {} (left-margin numbers are references; do NOT copy them into edits):\n----------\n{}\n----------\n\n",
            task.file, window
        ));
    } else {
        s.push_str(&format!("(The target file {} does not exist yet — propose_edit mode=append will create it.)\n\n", task.file));
    }
    if let Some(handoff) = &task.handoff {
        // What the last candidate tried, as data (ADR-2611291404 §2).
        s.push_str(handoff);
        s.push_str("\n\n");
    }
    s.push_str(&format!(
        "Evidence command that must pass: `{}`\nExplore if needed, then call propose_edit.",
        task.evidence
    ));
    s
}

/// LLM half of hybrid compression: when even the mechanical pass is over budget,
/// summarize the older region (everything but the seed + last 2 turns) into one
/// note via a single cheap-model call. Best-effort: on failure, return the input.
async fn summarize_overflow(model: &str, messages: Vec<Value>) -> Vec<Value> {
    if messages.len() <= 3 {
        return messages;
    }
    let keep_tail = 2;
    let seed = messages[0].clone();
    let older = &messages[1..messages.len() - keep_tail];
    let tail = &messages[messages.len() - keep_tail..];

    let blob: String = older.iter().map(flatten_text).collect::<Vec<_>>().join("\n");
    let prompt = format!(
        "Summarize the agent's earlier exploration into at most 6 terse, specific bullet findings \
         (files/symbols seen, key facts, errors hit). Keep only what's needed to finish the edit.\n\n{}",
        cap_str(&blob, 8000, 2000)
    );
    let req = json!({
        "model": model,
        "max_tokens": 512,
        "messages": [{ "role": "user", "content": prompt }],
    });
    // Best-effort, as before: a failed summary returns the input unchanged rather than failing
    // the run. `content` is a block array now, not a string, so the text is joined out of it.
    let summary = hexa_infer::complete_raw(&req).await.ok().and_then(|b| {
        let joined: String = b
            .get("content")
            .and_then(|v| v.as_array())
            .map(|blocks| {
                blocks
                    .iter()
                    .filter_map(|x| x.get("text").and_then(|t| t.as_str()))
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default();
        if joined.is_empty() { None } else { Some(joined) }
    });

    // A failed summary keeps the transcript whole: the loop keeps what this
    // returns (ADR-2611300700 §6), so dropping the region here would lose it.
    let Some(s) = summary else {
        return messages;
    };
    let mut out = vec![seed, json!({ "role": "user", "content": format!("[Earlier exploration, summarized]\n{}", s) })];
    out.extend_from_slice(tail);
    out
}

/// Flatten a message to readable text for summarization input.
fn flatten_text(m: &Value) -> String {
    match m.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|b| {
                b.get("text")
                    .and_then(|v| v.as_str())
                    .or_else(|| b.get("content").and_then(|v| v.as_str()))
                    .map(|s| s.to_string())
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod commit_failure_tests {
    use crate::direct_exec::commit_failure_hint;

    /// The exact message a fresh clone produces, and the exact thing it failed
    /// to say: which half worked, and what to do about it.
    #[test]
    fn a_missing_git_identity_gets_an_actionable_hint() {
        let h = commit_failure_hint(
            "fatal: unable to auto-detect email address (got 'gary@max.(none)')",
        );
        assert!(h.contains("evidence PASSED"), "must say the gate passed: {h}");
        assert!(h.contains("git config user.email"), "must say how to fix it: {h}");
        assert!(h.contains("working tree"), "must say the change was kept: {h}");
    }

    /// Any other git failure still says the two things that matter.
    #[test]
    fn any_commit_failure_says_the_change_was_kept() {
        let h = commit_failure_hint("error: could not lock config file");
        assert!(h.contains("evidence PASSED"));
        assert!(h.contains("working tree"));
        assert!(!h.contains("git config user.email"), "no identity hint when that is not the cause");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_propose_edit_infers_mode() {
        let append = parse_propose_edit(&json!({ "new_string": "fn x() {}" })).unwrap();
        assert_eq!(append.mode, "append");
        let replace = parse_propose_edit(&json!({ "old_string": "a", "new_string": "b" })).unwrap();
        assert_eq!(replace.mode, "replace");
    }

    #[test]
    fn parse_propose_edit_rejects_empty() {
        assert!(parse_propose_edit(&json!({ "mode": "append", "new_string": "  " })).is_err());
        assert!(parse_propose_edit(&json!({ "mode": "replace", "new_string": "x" })).is_err());
    }

    /// 2026-10-14, weave: `hexa do run --model claude-opus-5-5` ended "loop
    /// ended with no edit" four times while the edit sat on disk. A claude id
    /// was not recognised as a frontier model, so it went to the per-step tool
    /// loop, whose `claude -p` backend cannot take hexa's tools: it ran its own
    /// agent, edited the file with its own Edit tool, and answered in prose.
    /// The loop saw no `propose_edit`, so it never ran the gate or committed.
    /// Any claude id no registered endpoint serves belongs to the delegate.
    #[test]
    fn a_claude_model_id_goes_to_the_frontier_delegate_not_the_tool_loop() {
        assert!(is_claude_model("claude-code"));
        assert!(is_claude_model("claude-opus-5-5"), "the id from the failing runs");
        assert!(is_claude_model("claude-sonnet-4-5"));
        assert!(!is_claude_model("qwen3-coder:30b"));
    }

    /// The refusal names a command that sets the model, and every key the
    /// do-loop reads. It named one key the default loop then ignored.
    #[test]
    fn no_model_configured_says_how_to_configure_one() {
        let m = direct_exec::NO_MODEL_CONFIGURED;
        assert!(m.contains("hexa config model t2 <model>"), "{m}");
        assert!(m.contains("--model"), "{m}");
        assert!(m.contains("inference.react_models"), "{m}");
    }

    #[test]
    fn curated_schema_includes_propose_edit_and_excludes_persona_tools() {
        let reg = crate::default_tools();
        let schema = curated_schema(&reg);
        let names: Vec<&str> = schema.as_array().unwrap().iter().filter_map(|t| t.get("name").and_then(|v| v.as_str())).collect();
        assert!(names.contains(&"propose_edit"));
        assert!(names.contains(&"repo_grep"));
        assert!(!names.contains(&"adr_draft"));
        assert!(!names.contains(&"delegate"));
    }
}

/// Resolve the ordered candidate-model list for the do-loop with precedence:
/// 1) explicit model always wins (list of one)
/// 2) the configured list, in order
/// 3) nothing
///
/// This used to take a third argument for the singular `inference.react_model`
/// key. Collapsing the two keys into one list is the *reader's* job, and this
/// function's job is precedence; splitting them left the singular key handled
/// in two places and read in only one of them. `configured` now arrives from
/// [`hexa_infer::react_models_in_config`], which is the only thing that reads
/// either key.
pub fn candidate_models(explicit: Option<&str>, configured: &[String]) -> Vec<String> {
    if let Some(m) = explicit {
        return vec![m.to_string()];
    }
    if !configured.is_empty() {
        return configured.to_vec();
    }
    // No hardcoded last resort. A model id written here is a model the
    // operator never chose and cannot change by editing configuration — the
    // founding-goal G1 failure in one line. An empty list makes the caller
    // say what is missing instead.
    Vec::new()
}
/// The do-loop's candidate models for an already-parsed `project.json`.
///
/// Reading is delegated to [`hexa_infer::react_models_in_config`] — the one
/// reader of `inference.react_models` / `inference.react_model`. This function
/// used to re-implement that read here, and the two implementations disagreed:
/// the copy in `hexa-infer` never looked at the singular key, so a project that
/// set only `react_model` ran fine in the do-loop and reported nothing
/// configured everywhere else. What stays here is precedence, which is a
/// do-loop concern.
///
/// Precedence: explicit (`--model` / `HEXA_REACT_MODEL`) →
/// `inference.react_models` / `react_model` → `inference.tier_models.t2` →
/// nothing.
pub fn react_models_from_config_value(cfg: &serde_json::Value, explicit: Option<&str>) -> Vec<String> {
    let mut configured = hexa_infer::react_models_in_config(cfg);
    if configured.is_empty() {
        if let Some(t2) = cfg
            .get("inference")
            .and_then(|i| i.get("tier_models"))
            .and_then(|t| t.get("t2"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        {
            configured = vec![t2.to_string()];
        }
    }
    candidate_models(explicit, &configured)
}

/// Pick the best-of-N winner from per-candidate outcomes in priority order: the
/// first whose result passed, else the last attempt. Moves each item (DirectResult
/// is not Clone) by holding the last as it iterates. (ADR-2606072044.)
/// Hand-finished: both local models stalled on this ownership pattern.
pub fn select_best_of_n(
    outcomes: Vec<(String, DirectResult)>,
) -> (String, DirectResult) {
    let mut last = None;
    for (model, result) in outcomes {
        if result.ok {
            return (model, result);
        }
        last = Some((model, result));
    }
    last.expect("select_best_of_n: outcomes must be non-empty")
}

/// Resolve the ordered candidate-model list for a run. Precedence: explicit
/// (`--model` / `HEXA_REACT_MODEL`) → `inference.react_models` / `react_model`
/// → `inference.tier_models.t2` → nothing, and the caller says
/// `NO_MODEL_CONFIGURED`. There is no default
/// pair — the doc comment claimed one for long after the code stopped having
/// one. (ADR-2606072044.)
pub(crate) fn resolve_react_models(task: &DirectTask) -> Vec<String> {
    // Managed mode answers from the harness's tier map alone (ADR-2610281500 §4).
    if let Some(m) = hexa_infer::managed::active() {
        return m.tier("react").map(|t| vec![t.model.clone()]).unwrap_or_default();
    }
    let explicit = task
        .model
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| std::env::var("HEXA_REACT_MODEL").ok().filter(|s| !s.is_empty()));
    let cfg = std::fs::read_to_string(direct_exec::repo_root().join(".hexa").join("project.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    react_models_from_config_value(&cfg, explicit.as_deref())
}

/// Evidence-gated best-of-N (ADR-2606072044): the candidates in order, the
/// first that passes commits. Each stops early on a stage signal and hands
/// what it tried to the next (ADR-2611291404 §1–§3); with `samples` above 1,
/// the first model runs that many times in parallel first (§4–§6). Returns
/// the result, the steps, the model and what the run record keeps (§7).
pub async fn react_cascade(deps: &ExecDeps, task: DirectTask) -> (DirectResult, u32, String, Cascade) {
    let candidates = resolve_react_models(&task);
    let samples = task.samples.unwrap_or(1).clamp(1, MAX_SAMPLES);
    let mut cascade = Cascade { samples, ..Default::default() };
    if candidates.is_empty() {
        return (DirectResult::err(direct_exec::NO_MODEL_CONFIGURED.to_string()), 0, String::new(), cascade);
    }
    eprintln!("⬡ candidates: {}", candidates.join(" → "));
    // Resource governor (ADR-2606080915): only divert a local model to the frontier
    // when a frontier candidate actually exists later in the list — otherwise run it
    // best-effort rather than skip the only option.
    let has_frontier_fallback = candidates.iter().any(|m| is_claude_model(m));
    let mut outcomes: Vec<(String, DirectResult)> = Vec::new();
    let mut total_steps = 0u32;
    let mut handoff: Option<String> = None;
    let count = candidates.len();
    for (i, model) in candidates.iter().enumerate() {
        let next = candidates.get(i + 1);
        // Before loading a LOCAL model, ask the governor whether it fits in real
        // available memory (RAM after VRAM offload + the compile job's headroom). If
        // not, skip it and fall through to the `claude -p` candidate instead of OOMing.
        if !is_claude_model(model)
            && has_frontier_fallback
            && matches!(
                crate::resource_governor::check_local_model(model).await,
                hexa_core::resource_governor::AdmissionDecision::RouteToFrontier
            )
        {
            eprintln!(
                "⬡ governor: {model} won't fit in available memory — routing to frontier (ADR-2606080915)"
            );
            outcomes.push((
                format!("{model} (skipped: resource governor)"),
                DirectResult::err(
                    "skipped by resource governor (insufficient memory; routed to frontier)".to_string(),
                ),
            ));
            continue;
        }
        let mut t = task.clone();
        t.model = Some(model.clone());
        t.handoff = handoff.take();
        t.has_next = next.is_some();
        // A `claude-code` candidate is the frontier fallback: delegate the whole
        // task to `claude -p` (an agent, not a per-step completion) instead of the
        // local ReAct tool-loop. Same evidence gate + worktree isolation.
        let (result, steps, used, attempt) = if is_claude_model(model) {
            let (r, s, u) = claude_execute(deps, t).await;
            (r, s, u, None)
        } else if i == 0 && samples > 1 {
            let run = run_samples(deps, t, samples).await;
            cascade.passing_samples = Some(run.passing);
            cascade.picked = run.picked;
            (run.result, run.steps, run.model, run.closest)
        } else {
            let (r, s, u, trace) = react_execute(deps, t, next.is_some()).await;
            (r, s, u, Some(trace.attempt))
        };
        total_steps += steps;
        // A capped run is not handed to the next candidate (ADR-2611300700 §4).
        if result.ok || matches!(result.code(), Some("turn-cap" | "run-budget")) {
            return (result, total_steps, used, cascade);
        }
        if let Some(attempt) = attempt {
            if let Some(sig @ (Signal::FailedCalls | Signal::SameFailure | Signal::NoProgress)) = attempt.signal {
                cascade.escalated.get_or_insert_with(|| sig.as_str().to_string());
            }
            if let Some(next) = next {
                let h = handoff_from(&attempt, &HandoffCaps::default());
                let bytes = h.bytes() as u64;
                cascade.handoff_bytes = Some(cascade.handoff_bytes.unwrap_or(0) + bytes);
                eprintln!(
                    "⬡ {used} stopped ({}); {next} starts with a {bytes}-byte handoff of what it tried ({} of {count})",
                    attempt.signal.map(|s| s.as_str()).unwrap_or("failed"),
                    i + 2
                );
                handoff = Some(h.render());
            }
        }
        outcomes.push((used, result));
    }
    let (model, result) = select_best_of_n(outcomes);
    (result, total_steps, model, cascade)
}

/// What `--samples` came to (ADR-2611291404 §4–§6).
struct SampleRun {
    result: DirectResult,
    steps: u32,
    model: String,
    passing: u32,
    picked: Option<u32>,
    /// With no sample passing: the attempt whose evidence reported the fewest
    /// failed tests, for the next model's handoff (§6).
    closest: Option<Attempt>,
}

/// Run `n` samples of the first model, each in its own worktree and none in
/// the operator's tree, at most as many at once as the governor allows; pick
/// among the passing ones and commit the pick in the operator's tree, behind
/// the same evidence gate (ADR-2611291404 §4, §5).
async fn run_samples(deps: &ExecDeps, task: DirectTask, n: u32) -> SampleRun {
    let model = resolve_react_model(&task).unwrap_or_default();
    let fail = |e: String| SampleRun {
        result: DirectResult::err(e),
        steps: 0,
        model: model.clone(),
        passing: 0,
        picked: None,
        closest: None,
    };
    if let Some(e) = direct_exec::managed_timeout() {
        return fail(e);
    }
    let main = direct_exec::repo_root();
    let _tree_lock = match direct_exec::lock_tree(&main).await {
        Ok(l) => l,
        Err(e) => return fail(e),
    };
    if let Err(e) = direct_exec::refuse_credentials(&task.file, &task.also) {
        return fail(e);
    }
    let start_dirty = direct_exec::dirty_paths(&main).await;
    if let Err(e) = direct_exec::refuse_dirty_riders(&main, &task, &start_dirty) {
        return fail(e);
    }
    if start_dirty.iter().any(|p| p == &task.file) {
        return fail(format!(
            "--samples needs {} committed: each sample starts from HEAD in its own worktree, and the picked edit replaces the file",
            task.file
        ));
    }
    let mut spaces = Vec::new();
    for _ in 0..n {
        let slug = crate::direct_workspace::next_run_slug();
        match crate::direct_workspace::RunWorkspace::acquire(&slug, true, deps.worktrees.clone(), main.clone()) {
            Ok(w) if w.assert_off_operator_tree().is_ok() => spaces.push(w),
            Ok(w) => {
                w.finish(false);
                spaces.into_iter().for_each(|w| w.finish(false));
                return fail("workspace: a sample's worktree is the operator's tree".into());
            }
            Err(e) => {
                spaces.into_iter().for_each(|w| w.finish(false));
                return fail(format!("workspace: {e}"));
            }
        }
    }
    let cap = crate::resource_governor::sample_capacity(&model, n).await;
    if cap < n {
        eprintln!("⬡ governor: limited concurrency to {cap} of {n} samples");
    }
    let gate = std::sync::Arc::new(tokio::sync::Semaphore::new(cap as usize));
    let runs = spaces.iter().enumerate().map(|(i, w)| {
        let mut t = task.clone();
        t.sample = Some((u32::try_from(i + 1).unwrap_or(u32::MAX), n));
        let root = w.workdir().to_path_buf();
        let gate = gate.clone();
        async move {
            let _permit = gate.acquire().await;
            let mut trace = Trace::default();
            let (r, s, _) = react_attempts(deps, &t, &root, true, &mut trace).await;
            (r, s, trace)
        }
    });
    let outs = futures::future::join_all(runs).await;
    spaces.into_iter().for_each(|w| w.finish(false));
    let steps = outs.iter().map(|o| o.1).sum();

    let mut patches = Vec::new();
    let mut contents = Vec::new();
    for (i, (_, _, trace)) in outs.iter().enumerate() {
        if let Some((content, diff)) = &trace.passed {
            patches.push(CandidatePatch { sample: u32::try_from(i + 1).unwrap_or(u32::MAX), diff: diff.clone() });
            contents.push(content.clone());
        }
    }
    let passing = u32::try_from(patches.len()).unwrap_or(u32::MAX);
    eprintln!("⬡ samples: {passing} of {n} passed their evidence");
    let Some(idx) = pick_consensus(&patches) else {
        let closest = outs
            .iter()
            .enumerate()
            .filter(|(_, o)| !o.2.attempt.output.is_empty())
            .min_by_key(|(i, o)| {
                let c = hexa_core::ports::evidence::count_tests(&o.2.attempt.output);
                (if c.recognised { c.failed } else { u64::MAX }, *i)
            })
            .map(|(_, o)| o.2.attempt.clone());
        let mut result = DirectResult::err(format!("none of the {n} samples passed its evidence"));
        result.edit_applied = outs.iter().any(|o| o.0.edit_applied);
        result.evidence_output = closest.as_ref().map(|a| a.output.chars().take(4000).collect()).unwrap_or_default();
        return SampleRun { result, steps, model, passing, picked: None, closest };
    };
    let picked = patches[idx].sample;
    eprintln!("⬡ picked sample {picked}: of the {passing} that passed, the one the others agree with most");

    // The pick lands in the operator's tree and passes the gate there before it
    // is committed, as any other edit (§4).
    let abs = main.join(&task.file);
    let before = std::fs::read(&abs).ok();
    let put_back = || match &before {
        Some(b) => {
            let _ = std::fs::write(&abs, b);
        }
        None => {
            let _ = std::fs::remove_file(&abs);
        }
    };
    if let Some(dir) = abs.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut result = DirectResult::err(String::new());
    result.error = None;
    result.edit_applied = true;
    if let Err(e) = std::fs::write(&abs, &contents[idx]) {
        result.error = Some(format!("write {}: {e}", task.file));
        return SampleRun { result, steps, model, passing, picked: Some(picked), closest: None };
    }
    let (passed, output) = direct_exec::run_evidence(&task.evidence, &main).await;
    let verdict = direct_exec::evidence_verdict(passed, &output, task.uncounted);
    if !verdict.passes() {
        put_back();
        let shown: String = output.chars().take(1800).collect();
        result.evidence_output = output.chars().take(4000).collect();
        result.error = Some(format!(
            "sample {picked} passed in its worktree but not in yours, so it was put back: {}",
            direct_exec::evidence_failure(&task.evidence, &verdict, &shown)
        ));
        return SampleRun { result, steps, model, passing, picked: Some(picked), closest: None };
    }
    result.evidence_passed = true;
    result.evidence_output = output.chars().take(4000).collect();
    match direct_exec::commit_with_also(&main, &task.file, &direct_exec::commit_instruction(&task), false, &start_dirty, &task.also).await
    {
        Ok(hash) => {
            result.committed = Some(hash);
            result.ok = true;
        }
        Err(e) => {
            // As a single run: a passing edit is kept, unstaged, never reverted.
            let _ = direct_exec::child_std("git").args(["reset", "-q", "--"]).arg(&task.file).current_dir(&main).output();
            result.error = Some(direct_exec::commit_failure_hint(&e));
        }
    }
    result.attempts = steps;
    SampleRun { result, steps, model, passing, picked: Some(picked), closest: None }
}

/// A model the frontier CLI serves is an agent, so the whole task is delegated
/// to it — the per-step loop cannot drive it, and sending it tool steps is
/// refused by `hexa-infer`.
///
/// Never in managed mode: a managed run is not delegated to `claude -p` (ADR-2610281500 §1).
pub(crate) fn is_claude_model(m: &str) -> bool {
    hexa_infer::managed::active().is_none() && hexa_infer::wiring::served_by_frontier_cli(m)
}

/// Frontier fallback: delegate the whole task to `claude -p` inside an isolated
/// worktree, then gate the result with the SAME evidence command + commit as the
/// ReAct path. `claude -p` is itself an agent, so it slots in as a task delegate
/// (no per-step tool protocol). Uses the operator's logged-in `claude` CLI — no
/// API key, no VRAM ceiling. Mirrors `react_execute`'s workspace lifecycle.
async fn claude_execute(deps: &ExecDeps, task: DirectTask) -> (DirectResult, u32, String) {
    // Serialize against every other run on this repository, in any process.
    let _tree_lock = match direct_exec::lock_tree(&direct_exec::repo_root()).await {
        Ok(l) => l,
        Err(e) => return (DirectResult::err(e), 0, task.model.clone().unwrap_or_else(|| "claude-code".into())),
    };
    let isolate = direct_exec::want_isolation(&task);
    let slug = crate::direct_workspace::next_run_slug();
    let workspace = match crate::direct_workspace::RunWorkspace::acquire(&slug, isolate, deps.worktrees.clone(), direct_exec::repo_root()) {
        Ok(w) => w,
        Err(e) => return (DirectResult::err(format!("workspace: {e}")), 0, task.model.clone().unwrap_or_else(|| "claude-code".into())),
    };
    if let Err(e) = workspace.assert_off_operator_tree() {
        workspace.finish(false);
        return (DirectResult::err(e), 0, task.model.clone().unwrap_or_else(|| "claude-code".into()));
    }
    let repo_root = workspace.workdir().to_path_buf();
    let factory = workspace.is_isolated();
    let out = claude_attempts(deps, &task, &repo_root, factory).await;
    workspace.finish(out.0.ok);
    out
}

/// One frontier-delegate (`claude -p`) attempt inside `repo_root`: snapshot the
/// target and every `--also` path, let the delegate edit, run the evidence gate,
/// and commit the target plus the `--also` files on a real pass — or restore all
/// of them on a failure or timeout. Returns the result, attempts spent, and model.
pub async fn claude_attempts(
    deps: &ExecDeps,
    task: &DirectTask,
    repo_root: &std::path::Path,
    factory: bool,
) -> (DirectResult, u32, String) {
    let model = task.model.clone().unwrap_or_else(|| "claude-code".to_string());
    if let Err(e) = direct_exec::refuse_credentials(&task.file, &task.also) {
        return (DirectResult::err(e), 0, model);
    }
    // Refuse an escaping --also path before the delegate is ever started.
    let also_snapshot = match direct_exec::AlsoSnapshot::capture(repo_root, &task.also) {
        Ok(s) => s,
        Err(e) => return (DirectResult::err(e), 0, model),
    };
    let agent = match hexa_infer::wiring::frontier_model_arg(&model) {
        None => deps.frontier.clone(),
        Some(id) => match deps.frontier.on_model(&id) {
            Some(a) => a,
            None => {
                return (
                    DirectResult::err(format!(
                        "the frontier agent cannot be pinned to model '{id}' — this adapter runs only its own default"
                    )),
                    0,
                    model,
                )
            }
        },
    };
    // Snapshot pre-run dirty files so the commit includes the supporting files the
    // evidence depends on (do-loop commit-gap fix).
    let start_dirty = direct_exec::dirty_paths(repo_root).await;
    if let Err(e) = direct_exec::refuse_dirty_riders(repo_root, task, &start_dirty) {
        return (DirectResult::err(e), 0, model);
    }
    let mut result = DirectResult {
        ok: false,
        attempts: 0,
        edit_applied: false,
        committed: None,
        evidence_passed: false,
        evidence_output: String::new(),
        error: None,

        restored_unlisted: Vec::new(),
        left_modified: Vec::new(),
    };
    let abs_path = repo_root.join(&task.file);
    let snapshot = direct_exec::FileSnapshot::capture(&abs_path);

    let prompt = delegate_prompt(task);
    let timeout = Duration::from_secs(
        std::env::var("CLAUDE_TIMEOUT_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(300),
    );

    // The delegate edits the task's file and the files named with it, and
    // runs only the evidence (ADR-2610161730 §1).
    let scope = crate::ports::Scope::Edit {
        target: task.file.clone(),
        extra: task.also.clone(),
        evidence: task.evidence.clone(),
    };
    match agent.run_scoped(&prompt, repo_root, timeout, "react", task.max_steps.map(|s| s.max(1)), &scope).await {
        // claude finished (or errored); the evidence gate decides. Its usage
        // and cost were recorded by the adapter either way: they were spent.
        Ok(_) => {}
        Err(crate::ports::FrontierError::OverBudget(msg)) => {
            result.error = Some(msg);
            return (result, 0, model);
        }
        Err(crate::ports::FrontierError::Spawn(e)) => {
            result.error = Some(format!("claude spawn failed ({e})"));
            return (result, 1, model);
        }
        // A cap reached ends the run without another attempt (ADR-2611300700
        // §4): its partial work is put back, as for a timeout.
        Err(e @ (crate::ports::FrontierError::TurnCap(_) | crate::ports::FrontierError::RunBudget(_))) => {
            snapshot.restore();
            also_snapshot.restore();
            let mut msg = e.to_string();
            if let Err(e) = settle_unlisted(repo_root, task, factory, &start_dirty, &mut result).await {
                msg.push_str(&format!("; {e}"));
            }
            result.error = Some(msg);
            return (result, 1, model);
        }
        Err(crate::ports::FrontierError::Timeout(t)) => {
            snapshot.restore();
            also_snapshot.restore();
            let mut msg = format!("claude -p timed out after {}s", t.as_secs());
            if let Err(e) = settle_unlisted(repo_root, task, factory, &start_dirty, &mut result).await {
                msg.push_str(&format!("; {e}"));
            }
            result.error = Some(msg);
            return (result, 1, model);
        }
    }

    // The delegate has a shell and is only *told* to keep to its files (parley
    // K17: its `cargo fmt` left 29 files changed). Settle what it changed
    // beyond them before the gate, so the gate judges what is committed.
    if let Err(e) = settle_unlisted(repo_root, task, factory, &start_dirty, &mut result).await {
        snapshot.restore();
        also_snapshot.restore();
        result.error = Some(e);
        return (result, 1, model);
    }

    result.edit_applied = snapshot.changed();
    let (passed, output) = direct_exec::run_evidence(&task.evidence, repo_root).await;
    let verdict = direct_exec::evidence_verdict(passed, &output, task.uncounted);
    result.evidence_output = output.chars().take(4000).collect();
    result.attempts = 1;

    if verdict.passes() {
        match direct_exec::commit_with_also(
            repo_root,
            &task.file,
            &direct_exec::commit_instruction(task),
            factory,
            &start_dirty,
            &task.also,
        )
        .await
        {
            Ok(hash) => {
                result.ok = true;
                result.evidence_passed = true;
                result.committed = Some(hash);
            }
            Err(e) => {
                // Same rule as the ReAct path: a change that passed the gate is
                // correct work, and git failing to record it is not a reason to
                // delete it. Keep it, unstage it, say which half failed.
                let _ = direct_exec::child_std("git")
                    .args(["reset", "-q", "--"])
                    .arg(&task.file)
                    .args(existing_also(repo_root, &task.also))
                    .current_dir(repo_root)
                    .output();
                result.evidence_passed = true;
                result.edit_applied = true;
                result.error = Some(direct_exec::commit_failure_hint(&e));
            }
        }
    } else {
        snapshot.restore();
        also_snapshot.restore();
        use hexa_core::domain::evidence::Evidence;
        let mut msg = match &verdict {
            Evidence::Vacuous => "claude: evidence measured nothing (0 tests) — reverted".to_string(),
            Evidence::Unrecognised => format!(
                "claude: evidence output is unrecognised (no known test runner: {}) — reverted; declare it --uncounted if it runs none",
                hexa_core::domain::evidence::KNOWN_RUNNERS
            ),
            _ => "claude: evidence did not pass — reverted".to_string(),
        };
        if !result.restored_unlisted.is_empty() {
            msg.push_str(&format!(
                ". Before the gate the run restored {} file(s) it was not given: {}. If the change needs \
                 them, name each with --also",
                result.restored_unlisted.len(),
                result.restored_unlisted.join(", ")
            ));
        }
        result.error = Some(msg);
    }
    (result, 1, model)
}

/// The files the delegate changed but was not given (`--file`, `--also`, or
/// dirty before the run). An isolated run owns its tree, so it restores them
/// and records them in `restored_unlisted`. The operator's tree may hold the
/// operator's own concurrent edits, which no check can tell apart, so there
/// they are left and recorded in `left_modified`. Errs, naming them, when an
/// isolated run cannot restore one: carrying on would commit from a tree the
/// gate never judged.
async fn settle_unlisted(
    repo_root: &std::path::Path,
    task: &DirectTask,
    factory: bool,
    start_dirty: &[String],
    result: &mut DirectResult,
) -> Result<(), String> {
    let unlisted = direct_exec::unlisted_changes(repo_root, start_dirty, &task.file, &task.also).await;
    if unlisted.is_empty() {
        return Ok(());
    }
    if !factory {
        tracing::warn!(files = ?unlisted, "delegate changed files it was not given; left on the operator tree");
        result.left_modified = unlisted;
        return Ok(());
    }
    let kept = direct_exec::restore_unlisted(repo_root, &unlisted).await;
    tracing::warn!(files = ?unlisted, "delegate changed files it was not given; restored");
    result.restored_unlisted = unlisted;
    if kept.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the delegate changed files it was not given and these could not be restored: {}; nothing committed",
            kept.join(", ")
        ))
    }
}

/// The delegate's instruction. With no `--also` files it is held to its one
/// file; otherwise it is told exactly which extra files it may create or edit.
fn delegate_prompt(task: &DirectTask) -> String {
    let scope = if task.also.is_empty() {
        format!("Edit ONLY the file `{}`", task.file)
    } else {
        let also = task.also.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", ");
        format!(
            "Edit the file `{}` (and you may create or edit only these additional files: {also})",
            task.file
        )
    };
    let mut prompt = format!(
        "Task: {}\n\n{scope} in this repository so that the shell command `{}` exits 0. Make the \
         change directly to the file now. Do not ask questions and do not explain — just apply the edit.",
        task.instruction, task.evidence
    );
    if let Some(handoff) = &task.handoff {
        // The frontier delegate gets the previous attempt too (ADR-2611291404 §2).
        prompt.push_str("\n\n");
        prompt.push_str(handoff);
    }
    prompt
}

/// The `--also` paths that exist in `repo_root`, for unstaging after a failed commit.
fn existing_also<'a>(repo_root: &'a std::path::Path, also: &'a [String]) -> impl Iterator<Item = &'a String> + 'a {
    also.iter().filter(move |p| repo_root.join(p).exists())
}
