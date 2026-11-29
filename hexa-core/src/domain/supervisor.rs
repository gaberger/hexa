//! The supervisor's rules (ADR-2611290029): what each unfinished piece of
//! work is, what the supervisor may do about it, and what it must refuse.
//!
//! Pure: every input is a reading the adapter took, every output is a value.
//! Nothing here touches a file, git, a clock, a forge or a model.
//!
//! Six steps that were the person's are delegated, each behind its own switch
//! (all on by default, at the owner's word on 2026-11-28) and its own
//! safeguards: merging the supervisor's own pull requests, marking an ADR
//! Completed, accepting an ADR, accepting a spec, amending a sealed test, and
//! deleting the supervisor's own unmerged branches. Four stay with the person
//! whatever the config says: pushing to the default branch, force-pushing,
//! changing the supervisor's own budget or settings, and `founding-goals.md`.

// The red commit's stub (ADR-2611290029 §3): the port's types and signatures,
// every body failing, so the sealed tests compile and fail on assertions.
#![allow(unused_variables, unused_imports, dead_code)]

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The prefix of every branch the supervisor creates, and the only branches it
/// pushes, merges from or deletes.
pub const BRANCH_PREFIX: &str = "supervise/";

/// The daily budget, in US dollars of priced inference, when the project sets
/// none (the owner's figure, 2026-11-28). The unit is that of
/// `inference.budget_usd_per_day`, the one budget hexa has.
pub const DEFAULT_BUDGET_USD_PER_DAY: f64 = 100.0;

/// The branch a supervisor works an ADR on.
pub fn branch_for(adr: &str) -> String {
    todo!("not built yet: ADR-2611290029")
}

/// Whether `branch` is one the supervisor created.
pub fn is_own_branch(branch: &str) -> bool {
    todo!("not built yet: ADR-2611290029")
}

// ── Config ───────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Read and report; never run a model, never write.
    Report,
    /// Do the work an agent may do (the default).
    #[default]
    Dispatch,
}

/// The six delegated steps, each its own switch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Delegation {
    pub merge: bool,
    pub complete_adr: bool,
    pub accept_adr: bool,
    pub accept_spec: bool,
    pub amend_sealed_test: bool,
    pub delete_own_branch: bool,
}

impl Default for Delegation {
    fn default() -> Self {
    todo!("not built yet: ADR-2611290029")
}
}

/// `.hexa/project.json → supervise`. Every field has a default, so an absent
/// section is a config too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub mode: Mode,
    pub push: bool,
    pub open_pr: bool,
    pub budget_usd_per_day: Option<f64>,
    pub max_dispatch_per_wake: u32,
    pub max_attempts: u32,
    pub stale_warn_days: i64,
    pub interval_secs: u64,
    pub fetch_interval_secs: u64,
    pub run_deadline_secs: u64,
    /// Days a closed, unmerged pull request's branch is kept before deletion.
    pub branch_grace_days: i64,
    /// Approvals a pull request needs before the supervisor merges it.
    pub merge_min_approvals: u32,
    pub delegate: Delegation,
    /// A command run when something new needs the person.
    pub notify: Option<String>,
    /// Extra arguments to every `hexa do run` it starts (a tier, `--fast`).
    pub do_args: Vec<String>,
    /// Gates run per pass, taken in turn across passes: a project with many
    /// accepted ADRs is read over several passes, not all at once.
    pub max_gates_per_wake: u32,
}

impl Default for Config {
    fn default() -> Self {
    todo!("not built yet: ADR-2611290029")
}
}

// ── Readings ─────────────────────────────────────────────────────────────────

/// Where an ADR's spec stands (ADR-2610221540).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum SpecState {
    /// No `docs/specs/<id>.json`.
    None,
    /// Drafted, not accepted. `complete`: `hexa spec check` passes for it.
    /// `committed`: the spec file is committed as it stands.
    Drafted { complete: bool, committed: bool },
    /// Accepted, no sealed tests yet.
    Accepted,
    /// Accepted and sealed.
    Sealed,
}

/// A sealed test file whose content differs from its seal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealDrift {
    pub file: String,
    /// The edit is committed, not sitting in the working tree.
    pub committed: bool,
    /// It was read on a branch the supervisor created.
    pub on_own_branch: bool,
}

/// One ADR as the adapter read it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdrReading {
    pub id: String,
    /// The status word, lower case: proposed, accepted, completed, superseded…
    pub status: String,
    pub age_days: i64,
    pub units_total: usize,
    pub unbuilt: Vec<String>,
    pub gate: Option<String>,
    /// The gate's result on the supervisor's copy of the ADR's work; `None`
    /// when it was not run.
    pub gate_passes: Option<bool>,
    pub spec: SpecState,
    /// Accepted before ADR-2610221540: needs no spec.
    pub legacy: bool,
    /// Who holds it in the task ledger, when it is not the supervisor.
    pub held_by: Option<String>,
    /// The owner's own words asking for it, quoted in its Drivers line.
    pub owner_quote: Option<String>,
    /// The ADR file was first committed by the supervisor.
    pub supervisor_authored: bool,
    /// The file a run should edit to make the gate pass.
    pub edit_file: Option<String>,
    pub sealed_drift: Vec<SealDrift>,
    /// Commits on the supervisor's branch for it that are not on the default branch.
    pub unlanded: bool,
    /// The person closed the supervisor's pull request for it unmerged: a
    /// no, which the supervisor does not argue with by pushing again.
    #[serde(default)]
    pub declined: bool,
    /// Where its workplan stands: an ADR is complete only when it is done.
    #[serde(default)]
    pub workplan: Workplan,
    /// The command that runs every test in the project (`gate.full`), if declared.
    #[serde(default)]
    pub suite: Option<String>,
    /// Whether that suite passed on the default branch this pass; `None` when not run.
    #[serde(default)]
    pub suite_passes: Option<bool>,
}

/// Where an ADR's workplan stands. Every workplan that references the ADR
/// counts: one left open keeps the ADR open.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "state", content = "left")]
pub enum Workplan {
    /// No workplan references it.
    #[default]
    Missing,
    /// What is left: each open step, or a workplan whose status is not done.
    Open(Vec<String>),
    /// Every workplan that references it is done, every step in it too.
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ci {
    Green,
    Red,
    Pending,
    /// No check reported at all: not green.
    None,
}

/// One of the supervisor's own pull requests, as the forge reported it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrReading {
    pub number: u64,
    pub branch: String,
    pub adr: Option<String>,
    pub open: bool,
    pub merged: bool,
    pub ci: Ci,
    pub mergeable: bool,
    pub changes_requested: bool,
    pub approvals: u32,
    /// The forge's head is the commit the supervisor last pushed.
    pub head_matches: bool,
    /// The head commit, for a merge pinned to it.
    pub head_sha: String,
    /// Days since it was closed unmerged.
    pub closed_days: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Readings {
    pub adrs: Vec<AdrReading>,
    pub prs: Vec<PrReading>,
    /// Priced spend of the supervisor's own runs today, in US dollars.
    pub spent_today_usd: f64,
    /// The project's own `inference.budget_usd_per_day`, if set.
    pub project_budget_usd_per_day: Option<f64>,
}

/// What the supervisor remembers between passes: a file, never a cache of the record.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct History {
    pub pass: u64,
    pub attempts: BTreeMap<String, Attempts>,
    /// Items already reported to the person, so each is said once.
    pub reported: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Attempts {
    pub count: u32,
    pub last_pass: u64,
    pub last_error: String,
}

impl History {
    /// Record a failed attempt at `key` in this pass.
    pub fn failed(&mut self, key: &str, error: &str) {
    todo!("not built yet: ADR-2611290029")
}

    /// An item that succeeded, or whose readings changed, starts over.
    pub fn clear(&mut self, key: &str) {
    todo!("not built yet: ADR-2611290029")
}
}

// ── Items ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    Agent,
    Record,
    Person,
    Held,
    Parked,
    /// Nothing to do now (CI pending, backoff).
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// `hexa do run` on the ADR's branch.
    Dispatch {
        adr: String,
        file: String,
        gate: String,
        instruction: String,
    },
    /// Add a `**Built:**` line: the gate passed on the supervisor's branch.
    MarkBuilt {
        adr: String,
        units: Vec<String>,
    },
    AcceptSpec {
        adr: String,
    },
    AcceptAdr {
        adr: String,
        reason: String,
    },
    CompleteAdr {
        adr: String,
        reason: String,
    },
    AmendSealedTest {
        adr: String,
        file: String,
        reason: String,
    },
    Merge {
        pr: u64,
        head_sha: String,
    },
    DeleteBranch {
        branch: String,
        pr: u64,
    },
    /// Tell the person; the command is what they run.
    Report {
        command: String,
    },
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// Stable across passes: what attempts and reports are counted against.
    pub key: String,
    pub adr: Option<String>,
    pub class: Class,
    pub action: Action,
    pub why: String,
}

/// Why a step was not taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub step: String,
    pub reason: String,
    /// What the person runs instead.
    pub command: String,
}

fn refusal(step: &str, reason: impl Into<String>, command: impl Into<String>) -> Refusal {
    todo!("not built yet: ADR-2611290029")
}

// ── The steps that stay with the person ─────────────────────────────────────

/// Steps no config hands to the supervisor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum PersonOnly {
    PushDefaultBranch { branch: String },
    ForcePush,
    ChangeOwnConfig,
    ChangeBudget,
    EditFoundingGoals,
}

/// Always a refusal: these are the person's, whatever the config says.
pub fn refuse_person_only(step: &PersonOnly) -> Refusal {
    todo!("not built yet: ADR-2611290029")
}

/// Whether a push to `branch`, forced or not, is the supervisor's to make.
/// Only its own branches, and never with force.
pub fn may_push(branch: &str, default_branch: &str, force: bool) -> Result<(), Refusal> {
    todo!("not built yet: ADR-2611290029")
}

/// Whether the supervisor may write `path`. Its own config and the founding
/// goals are never its to change.
pub fn may_write(path: &str) -> Result<(), Refusal> {
    todo!("not built yet: ADR-2611290029")
}

// ── The delegated steps and their safeguards ────────────────────────────────

/// Merge one of the supervisor's own pull requests: CI green with checks
/// reported, mergeable, no change requested, the head the supervisor pushed,
/// and the approvals the config asks for.
pub fn guard_merge(cfg: &Config, pr: &PrReading) -> Result<(), Refusal> {
    todo!("not built yet: ADR-2611290029")
}

/// Mark an ADR Completed: every unit built, the work landed, its workplan
/// complete, its gate passing and every test in the project passing. Never
/// with `--force`: an ADR is not complete until its workplan is complete and
/// all tests pass (the owner, 2026-11-29).
pub fn guard_complete(cfg: &Config, a: &AdrReading) -> Result<(), Refusal> {
    todo!("not built yet: ADR-2611290029")
}

/// Accept an ADR: the owner asked for it in words its Drivers line quotes, the
/// supervisor did not write it, and its spec is accepted.
pub fn guard_accept_adr(cfg: &Config, a: &AdrReading) -> Result<(), Refusal> {
    todo!("not built yet: ADR-2611290029")
}

/// Accept a spec: drafted, complete by `hexa spec check`, and committed as it stands.
pub fn guard_accept_spec(cfg: &Config, a: &AdrReading) -> Result<(), Refusal> {
    todo!("not built yet: ADR-2611290029")
}

/// Amend a sealed test: through `hexa spec amend`, only for an edit committed
/// on the supervisor's own branch.
pub fn guard_amend(cfg: &Config, a: &AdrReading, d: &SealDrift) -> Result<(), Refusal> {
    todo!("not built yet: ADR-2611290029")
}

/// Delete one of the supervisor's own branches whose pull request was closed
/// unmerged, after the grace period. The adapter records its head first.
pub fn guard_delete_branch(cfg: &Config, pr: &PrReading) -> Result<(), Refusal> {
    todo!("not built yet: ADR-2611290029")
}

/// Whether a run may start now: dispatch mode and a budget with room in it.
pub fn guard_dispatch(cfg: &Config, r: &Readings) -> Result<(), Refusal> {
    todo!("not built yet: ADR-2611290029")
}

// ── Classification ──────────────────────────────────────────────────────────

fn person(key: String, adr: Option<&str>, r: Refusal) -> Item {
    todo!("not built yet: ADR-2611290029")
}

fn item(key: String, adr: &str, class: Class, action: Action, why: impl Into<String>) -> Item {
    todo!("not built yet: ADR-2611290029")
}

/// An item already tried and failed: parked after `max_attempts`, waiting while
/// its backoff runs (`2^(n-1)` passes after the n-th failure).
fn throttled(cfg: &Config, h: &History, it: Item) -> Item {
    todo!("not built yet: ADR-2611290029")
}

fn classify_adr(cfg: &Config, r: &Readings, a: &AdrReading) -> Vec<Item> {
    todo!("not built yet: ADR-2611290029")
}

fn classify_pr(cfg: &Config, r: &Readings, pr: &PrReading) -> Vec<Item> {
    todo!("not built yet: ADR-2611290029")
}

/// Every unfinished item, one class each, in the order the adapter acts on
/// them: record fixes and delegated steps, then runs, then reports.
pub fn classify(r: &Readings, h: &History, cfg: &Config) -> Vec<Item> {
    todo!("not built yet: ADR-2611290029")
}

/// The items to tell the person about this pass: each `person` or `parked`
/// item once.
pub fn news<'a>(items: &'a [Item], h: &History) -> Vec<&'a Item> {
    todo!("not built yet: ADR-2611290029")
}

/// The systemd user unit `hexa supervise install` writes: notify-typed, so
/// systemd knows when it is ready and kills it when it stops answering the
/// watchdog; restarted always; one day's run at most, then a fresh process.
pub fn unit_file(exe: &str, workdir: &str) -> String {
    todo!("not built yet: ADR-2611290029")
}

/// The owner's request quoted in a Drivers line: the first double-quoted span
/// of three words or more.
pub fn owner_quote(drivers: &str) -> Option<String> {
    todo!("not built yet: ADR-2611290029")
}


