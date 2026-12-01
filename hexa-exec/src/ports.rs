//! What hexa-exec's agent loop needs from the outside, as contracts.
//!
//! - [`Tool`] — one capability the model can call. Each tool in `crate::tools`
//!   is an adapter behind it.
//! - [`Worktrees`] — the git worktrees an isolated run works in.
//!
//! The loop holds these, never a concrete tool or git itself; which ones it gets
//! is wiring, at the crate root (`default_tools`, `default_deps`).

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde_json::Value;

/// Output envelope for every tool call. JSON shape preserved across all
/// tools so the SOP executor can handle errors uniformly without per-tool
/// downcasting.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ToolResult {
    pub ok: bool,
    pub output: Value,
    pub error: Option<String>,
    pub elapsed_ms: u64,
    /// True when output was truncated due to size cap.
    pub truncated: bool,
}

impl ToolResult {
    pub fn ok(output: Value, elapsed_ms: u64) -> Self {
        Self { ok: true, output, error: None, elapsed_ms, truncated: false }
    }
    pub fn ok_truncated(output: Value, elapsed_ms: u64) -> Self {
        Self { ok: true, output, error: None, elapsed_ms, truncated: true }
    }
    pub fn err(error: impl Into<String>, elapsed_ms: u64) -> Self {
        Self {
            ok: false,
            output: Value::Null,
            error: Some(error.into()),
            elapsed_ms,
            truncated: false,
        }
    }
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    /// JSON schema for `input_schema` field of an Anthropic function-calling tool.
    /// Must be a JSON object with `type: "object"`, `properties: {...}`, `required: [...]`.
    fn input_schema(&self) -> Value;
    async fn execute(&self, input: Value) -> ToolResult;
}

/// The git worktrees an isolated run is confined to (ADR-2606071323).
pub trait Worktrees: Send + Sync {
    /// Create a worktree at `path` on `branch` (created from HEAD if absent).
    fn create(&self, repo: &Path, branch: &str, path: &Path) -> Result<(), String>;

    /// Remove the worktree at `path` and delete its branch.
    fn remove(&self, repo: &Path, path: &Path) -> Result<(), String>;
}

/// The current branch's history, moved by harden's batch bisection
/// (ADR-2610160756 §4). Neither operation may touch the operator's
/// uncommitted files (ADR-2610141733 §6).
pub trait GitHistory: Send + Sync {
    /// Move the current branch to `sha`, keeping uncommitted changes
    /// (`git reset --keep`); refuse rather than overwrite one.
    fn reset_to(&self, repo: &Path, sha: &str) -> Result<(), String>;

    /// Apply commit `sha` on HEAD under hexa's own identity. On failure the
    /// pick is aborted and HEAD, the index and the tree are as they were.
    fn cherry_pick(&self, repo: &Path, sha: &str) -> Result<(), String>;
}

/// Which store a memory call reads or writes.
///
/// `Project` is the default everywhere. `Shared` is the old per-user file, kept
/// for the entries that really are cross-project — model calibration, a lesson
/// about the machine — and for reaching what a pre-scoping install already
/// wrote. Nothing falls back from one to the other: an implicit fallback is the
/// cross-project bleed this split exists to stop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemoryScope {
    #[default]
    Project,
    Shared,
}

/// Where lessons and keyed notes are kept, by scope (ADR-2609211200).
pub trait MemoryStore: Send + Sync {
    /// The file a scope's entries live in.
    fn path(&self, scope: MemoryScope) -> PathBuf;
    fn put(&self, scope: MemoryScope, key: &str, value: &str) -> Result<(), String>;
    fn get(&self, scope: MemoryScope, key: &str) -> Option<String>;
    /// The most recent `limit` entries.
    fn entries(&self, scope: MemoryScope, limit: usize) -> Vec<(String, String)>;
    fn search(&self, scope: MemoryScope, query: &str) -> Vec<(String, String)>;
    /// Whether the key was there to delete.
    fn delete(&self, scope: MemoryScope, key: &str) -> Result<bool, String>;
}

/// Why a frontier call produced no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrontierError {
    /// Today's budget is spent; nothing was run. The message names the numbers.
    OverBudget(String),
    /// The CLI could not be started.
    Spawn(String),
    /// It ran past its time limit.
    Timeout(std::time::Duration),
    /// It stopped at its turn cap (ADR-2611300700 §4). Not retried.
    TurnCap(String),
    /// It stopped at its dollar cap (ADR-2611300700 §4). Not retried.
    RunBudget(String),
}

impl std::fmt::Display for FrontierError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OverBudget(m) => write!(f, "{m}"),
            Self::Spawn(e) => write!(f, "spawn claude: {e}"),
            Self::Timeout(t) => write!(f, "claude -p timed out after {}s", t.as_secs()),
            Self::TurnCap(m) => write!(f, "turn-cap: {m}"),
            Self::RunBudget(m) => write!(f, "run-budget: {m}"),
        }
    }
}

/// What one frontier call may do (ADR-2610161730 §1). Every call names one;
/// none runs with permissions skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// A completion: no tools at all.
    Complete,
    /// A reviewer: it reads the tree and changes nothing.
    Review,
    /// An edit: `target` (a path, or a glob such as `src/lib/**`) and each
    /// `extra` path may be written, and `evidence` is the one shell command
    /// it may run.
    Edit { target: String, extra: Vec<String>, evidence: String },
}

/// The frontier agent (`claude -p`): given a prompt and a working tree, it
/// works and answers. The budget, the process, and recording what it cost are
/// the adapter's; the loops only ask.
#[async_trait]
pub trait Frontier: Send + Sync {
    /// Run one agent on `prompt` in `cwd`; its cost is recorded under `source`.
    async fn run(
        &self,
        prompt: &str,
        cwd: &Path,
        timeout: std::time::Duration,
        source: &str,
    ) -> Result<String, FrontierError>;

    /// [`Frontier::run`] with a task's own turn cap, which may lower the
    /// project's and never raise it (ADR-2611300700 §4). An adapter with no
    /// caps of its own runs as [`Frontier::run`] does.
    async fn run_capped(
        &self,
        prompt: &str,
        cwd: &Path,
        timeout: std::time::Duration,
        source: &str,
        task_turns: Option<u32>,
    ) -> Result<String, FrontierError> {
        let _ = task_turns;
        self.run(prompt, cwd, timeout, source).await
    }

    /// [`Frontier::run_capped`] held to `scope` (ADR-2610161730 §1). An
    /// adapter with no permission model of its own runs as `run_capped` does.
    async fn run_scoped(
        &self,
        prompt: &str,
        cwd: &Path,
        timeout: std::time::Duration,
        source: &str,
        task_turns: Option<u32>,
        scope: &Scope,
    ) -> Result<String, FrontierError> {
        let _ = scope;
        self.run_capped(prompt, cwd, timeout, source, task_turns).await
    }

    /// The same agent, pinned to `model`. An adapter that cannot choose a model
    /// returns `None`, and a caller given `None` must fail the run naming the
    /// model rather than run on the agent's default in silence (ADR-2610141733).
    fn on_model(&self, model: &str) -> Option<std::sync::Arc<dyn Frontier>> {
        let _ = model;
        None
    }
}

/// Where the dead ends hexa hit are recorded (ADR-2610301500): one record
/// per guide printed, and one per guide added by hand.
pub trait GapLog: Send + Sync {
    /// Append one record. The error is returned: `hexa gap add` must not say
    /// it recorded what it did not.
    fn record(&self, record: &Value) -> Result<(), String>;
    /// Every record, oldest first.
    fn all(&self) -> Vec<Value>;
}

/// Where finished runs are kept — the feed `hexa do runs` reads.
pub trait RunLog: Send + Sync {
    /// Keep one run. Never fails a run: losing a feed entry must not lose an edit.
    fn record(&self, run: &Value);
    /// The most recent `limit` rows, newest first.
    fn recent(&self, limit: usize) -> Vec<Value>;
    /// The whole feed, oldest first, or why it could not be read. `recent`
    /// answers "unreadable" with an empty list, which is right for a display
    /// and wrong for a count (ADR-2611051850). The default says "cannot",
    /// never "empty".
    fn read_checked(&self) -> Result<AgentRunsRead, String> {
        Err("this run log cannot be read in full".to_string())
    }
}

/// The run feed as read by a consumer that has to tell "empty" from "could
/// not read".
#[derive(Debug, Clone)]
pub struct AgentRunsRead {
    pub path: PathBuf,
    /// False when the file does not exist: a zero that is true, not a failure.
    pub present: bool,
    /// Oldest first.
    pub rows: Vec<Value>,
    /// Lines that were not JSON (a torn final line from a killed writer).
    /// Counted, so a log that is mostly garbage does not read as empty.
    pub skipped_lines: usize,
}

/// Where a tool that proposes a change files it for a person to approve, and
/// where a tool reads what inference has cost (ADR-2610271649 §5). The tools
/// hold this, never the store behind it.
pub trait ToolLedger: Send + Sync {
    /// File one proposed action; its id.
    fn propose_action(&self, kind: &str, payload: &str, source: &str) -> Result<u64, String>;
    /// The most recent `limit` spend rows, each keyed by `group_by`.
    fn spend_rows(&self, group_by: &str, limit: usize) -> Vec<Value>;
}

/// Who hears when an agent escalates to its operator (ADR-2610271649 §5).
/// Not configured is not an error: the escalation is still recorded.
#[async_trait]
pub trait OperatorNotifier: Send + Sync {
    async fn send(&self, message: &str) -> Result<(), String>;
}

/// Where a frontier call's spend is checked and recorded (ADR-2610271649 §5).
pub trait SpendLog: Send + Sync {
    /// `Err` with the reason when today's budget is spent.
    fn check_budget(&self) -> Result<(), String>;
    /// Record one `claude -p --output-format json` answer's usage under `source`.
    fn record_frontier(&self, reply: &Value, input_tokens: u64, output_tokens: u64, cost_usd: Option<f64>, source: &str);
    /// Record one delegate answer as a run: its call row and its run row,
    /// sharing one run id, with how it ended (ADR-2611300700 §1, §4).
    /// Defaults to the call row alone.
    fn record_frontier_run(&self, reply: &Value, source: &str, outcome: hexa_core::ports::run_cost::Outcome) {
        let _ = outcome;
        let tokens = |k: &str| reply.get("usage").and_then(|u| u.get(k)).and_then(Value::as_u64).unwrap_or(0);
        let cost = reply.get("total_cost_usd").and_then(Value::as_f64);
        self.record_frontier(reply, tokens("input_tokens"), tokens("output_tokens"), cost, source);
    }
}

/// What a build run can say about itself, truthfully.
///
/// Every field is something the run observed. There is deliberately no field
/// for "the model that wrote this": the runner resolves a tier at dispatch and
/// does not record which model answered each call, so that claim has no source.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// RFC 3339, UTC.
    pub date_utc: String,
    pub hexa_version: String,
    pub challenge: String,
    /// The command that had to exit 0.
    pub gate: String,
    pub gate_passed: bool,
    pub designs: usize,
    pub critiques: usize,
    /// Each configured tier and the model it resolved to, at run time.
    pub tiers: Vec<(String, String)>,
    /// The do-loop's candidate models, in preference order.
    pub react_models: Vec<String>,
}

/// Where a build's receipt is written (ADR-2609221900).
pub trait Provenance: Send + Sync {
    fn write(&self, dir: &Path, facts: &Facts) -> std::io::Result<()>;
}

/// The repository's forge: where an issue is filed and a pull request is
/// opened (ADR-2611031914 §1). `ForgeGithub` drives the `gh` CLI;
/// `ForgeForgejo` calls the Gitea-compatible REST API v1.
pub trait Forge: Send + Sync {
    /// The issue, open or closed, whose body carries `key`'s marker (§4).
    fn find_issue(&self, key: &str) -> Result<Option<hexa_core::ports::forge::IssueRef>, hexa_core::ports::forge::ForgeError>;
    fn open_issue(&self, d: &hexa_core::ports::forge::IssueDraft) -> Result<hexa_core::ports::forge::IssueRef, hexa_core::ports::forge::ForgeError>;
    /// The open pull request from branch `head`, if any (§5).
    fn find_pr(&self, head: &str) -> Result<Option<hexa_core::ports::forge::PrRef>, hexa_core::ports::forge::ForgeError>;
    fn open_pr(&self, d: &hexa_core::ports::forge::PrDraft) -> Result<hexa_core::ports::forge::PrRef, hexa_core::ports::forge::ForgeError>;
    /// One pull request's state: open, merged, checks, reviews, head
    /// (ADR-2611290029). A forge that cannot say refuses.
    fn pr_state(
        &self,
        number: u64,
    ) -> Result<hexa_core::ports::forge::PrState, hexa_core::ports::forge::ForgeError> {
        Err(hexa_core::ports::forge::ForgeError::Refused(format!(
            "this forge cannot read pull request #{number}"
        )))
    }
    /// Merge pull request `number` only if its head is still `head_sha`.
    fn merge_pr(
        &self,
        number: u64,
        head_sha: &str,
    ) -> Result<(), hexa_core::ports::forge::ForgeError> {
        let _ = head_sha;
        Err(hexa_core::ports::forge::ForgeError::Refused(format!(
            "this forge cannot merge pull request #{number}"
        )))
    }
}

/// What `hexa forge status` asks a forge, and nothing else: whether it
/// answers, and whether the credential is accepted. Neither call writes.
pub trait ForgeStatus {
    /// The server's version, or the repository's name: proof it answers.
    fn answers(&self) -> Result<String, hexa_core::ports::forge::ForgeError>;
    /// The login the credential belongs to, or "accepted".
    fn credential(&self) -> Result<String, hexa_core::ports::forge::ForgeError>;
}

/// A forge adapter with both faces: the one the verbs build.
pub trait ForgeBoth: Forge + ForgeStatus {}
impl<T: Forge + ForgeStatus> ForgeBoth for T {}

/// The hosts hexa knows a forge on: `$HEXA_HOME/forges.json` (ADR-2611031914 §2).
pub trait ForgeHosts: Send + Sync {
    fn path(&self) -> PathBuf;
    /// A missing file is an empty list; a file that does not parse is an
    /// error naming it, never treated as empty.
    fn list(&self) -> Result<Vec<hexa_core::ports::forge::ForgeHost>, String>;
    /// Add or replace the entry for `h.host`.
    fn upsert(&self, h: hexa_core::ports::forge::ForgeHost) -> Result<(), String>;
}

/// One process at a time files on a target: held over find → open → record.
/// The guard releases the lock when dropped; a killed process releases it too.
pub trait TargetLock: Send + Sync {
    fn acquire(&self, t: &hexa_core::ports::forge::ForgeTarget, wait: std::time::Duration) -> Result<Box<dyn Send>, String>;
}

/// The identity hexa commits under (ADR-2606071323 §4). The frontier adapter
/// gives it to every claude it starts, and harden folds back only commits
/// made as it (ADR-2611160730 §1): one value, shared through the port.
pub const HEXA_GIT_NAME: &str = "hexa-factory";
pub const HEXA_GIT_EMAIL: &str = "factory@hexa.local";

pub use hexa_core::ports::confinement::{Availability, ConfinementError, ConfinementPolicy, GateCommand};

/// The one way hexa starts a gate or evidence command (ADR-2611291346 §1).
/// Each adapter confines the command its own way; which one runs is the
/// resolved `sandbox.adapter` (`crate::confine`), and the wiring is
/// `crate::confinements()`.
pub trait Confinement: Send + Sync {
    /// The adapter's name as runs record it: "none", "landlock", "container", "sandbox-exec".
    fn name(&self) -> &'static str;
    /// Whether this adapter can confine on this machine now, and why not.
    fn probe(&self) -> Availability;
    /// The command, wrapped so it runs under `policy`; an error when it cannot be.
    fn wrap(&self, cmd: GateCommand, policy: &ConfinementPolicy) -> Result<tokio::process::Command, ConfinementError>;
}
