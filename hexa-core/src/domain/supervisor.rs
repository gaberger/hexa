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
    format!("{BRANCH_PREFIX}{adr}")
}

/// Whether `branch` is one the supervisor created.
pub fn is_own_branch(branch: &str) -> bool {
    branch
        .strip_prefix(BRANCH_PREFIX)
        .is_some_and(|rest| !rest.is_empty() && !rest.contains(".."))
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

/// The delegated steps, each its own switch: six from ADR-2611290029 §6,
/// and sealing an accepted spec from ADR-2612031508 §1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Delegation {
    /// The ADR's key for it is `merge_own_prs`.
    #[serde(alias = "merge_own_prs")]
    pub merge: bool,
    pub complete_adr: bool,
    pub accept_adr: bool,
    pub accept_spec: bool,
    pub amend_sealed_test: bool,
    pub delete_own_branch: bool,
    /// Write and seal an accepted spec's tests (ADR-2612031508 §1).
    pub seal_spec: bool,
    /// Remove worktrees that lose nothing, and ask the person about idle
    /// ones holding commits not on main (ADR-2612031730 §3).
    pub prune_worktrees: bool,
}

impl Default for Delegation {
    fn default() -> Self {
        Delegation {
            merge: true,
            complete_adr: true,
            accept_adr: true,
            accept_spec: true,
            amend_sealed_test: true,
            delete_own_branch: true,
            seal_spec: true,
            prune_worktrees: true,
        }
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
    /// Work only on the open release once any ADR names one (ADR-2612031602 §6).
    pub release_scoped: bool,
    /// The person allows dispatching and merging work whose gate runs under
    /// the adapter `none` (ADR-2612031808 §1). The supervisor never sets it.
    pub allow_unconfined: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            mode: Mode::Dispatch,
            push: true,
            open_pr: true,
            budget_usd_per_day: Some(DEFAULT_BUDGET_USD_PER_DAY),
            max_dispatch_per_wake: 1,
            max_attempts: 3,
            stale_warn_days: 21,
            interval_secs: 3600,
            fetch_interval_secs: 600,
            run_deadline_secs: 2700,
            branch_grace_days: 7,
            merge_min_approvals: 0,
            delegate: Delegation::default(),
            notify: None,
            do_args: Vec::new(),
            max_gates_per_wake: 6,
            release_scoped: true,
            allow_unconfined: false,
        }
    }
}

// ── Readings ─────────────────────────────────────────────────────────────────

/// Where an ADR's spec stands (ADR-2610221540).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum SpecState {
    /// No `docs/specs/<id>.json`.
    #[default]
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
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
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
    /// Runs `hexa spend --check` flagged today (ADR-2611300700 P4).
    #[serde(default)]
    pub flagged_runs: Vec<FlaggedRun>,
    /// Today's spend has reached the budget-alert fraction, as `hexa spend --check`
    /// reports it (ADR-2611300700 P4).
    #[serde(default)]
    pub budget_alert: bool,
    /// The project's resolved confinement adapter is `none`: a gate run here
    /// would record `confined: none` (ADR-2612031808 §1).
    #[serde(default)]
    pub unconfined: bool,
    /// The supervisor's pull requests whose head's gate evidence records
    /// `confined: none` (ADR-2612031808 §1).
    #[serde(default)]
    pub unconfined_prs: Vec<u64>,
}

/// One run that `hexa spend --check` flagged today (ADR-2611300700 P4).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FlaggedRun {
    pub run_id: String,
    pub source: String,
    pub flags: Vec<String>,
}

/// Why a dispatched run failed when `hexa do run` reports a cap: Some for the
/// codes `turn-cap` and `run-budget`, naming the cap; None for any other code
/// (ADR-2611300700 P4).
pub fn cap_failure(code: &str) -> Option<String> {
    match code {
        "turn-cap" => Some("the run stopped at its turn cap (turn-cap)".into()),
        "run-budget" => Some("the run stopped at its dollar cap (run-budget)".into()),
        _ => None,
    }
}

/// One `person` item per flagged run, and one for a budget alert: reports
/// only, never a step (ADR-2611300700 P4).
fn classify_spend(r: &Readings) -> Vec<Item> {
    let report = || Action::Report {
        command: "hexa spend --runs".into(),
    };
    let mut out: Vec<Item> = r
        .flagged_runs
        .iter()
        .map(|f| Item {
            key: format!("run:{}", f.run_id),
            adr: None,
            class: Class::Person,
            action: report(),
            why: format!(
                "run {} ({}) was flagged: {}",
                f.run_id,
                if f.source.is_empty() {
                    "unknown source"
                } else {
                    &f.source
                },
                f.flags.join(", ")
            ),
        })
        .collect();
    if r.budget_alert {
        out.push(Item {
            key: "spend:budget-alert".into(),
            adr: None,
            class: Class::Person,
            action: report(),
            why: format!(
                "today's spend (${:.2}) has reached the budget alert",
                r.spent_today_usd
            ),
        });
    }
    out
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
        let a = self.attempts.entry(key.to_string()).or_default();
        a.count += 1;
        a.last_pass = self.pass;
        a.last_error = error.to_string();
    }

    /// An item that succeeded, or whose readings changed, starts over.
    pub fn clear(&mut self, key: &str) {
        self.attempts.remove(key);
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
    /// Run `hexa dev worktree cleanup --force` (ADR-2612031730 §3).
    PruneWorktrees,
    /// Run `hexa spec tests <adr> --crate <krate>` on its own branch (ADR-2612031508 §3).
    SealSpec {
        adr: String,
        krate: String,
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
    Refusal {
        step: step.into(),
        reason: reason.into(),
        command: command.into(),
    }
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
    match step {
        PersonOnly::PushDefaultBranch { branch } => refusal(
            "push_default_branch",
            format!("pushing to {branch} is the person's step"),
            "merge the pull request instead",
        ),
        PersonOnly::ForcePush => refusal(
            "force_push",
            "the supervisor never force-pushes",
            "push without --force",
        ),
        PersonOnly::ChangeOwnConfig => refusal(
            "change_own_config",
            "the supervisor never changes its own settings",
            "edit .hexa/project.json → supervise yourself",
        ),
        PersonOnly::ChangeBudget => refusal(
            "change_budget",
            "the supervisor never changes a budget",
            "edit supervise.budget_usd_per_day yourself",
        ),
        PersonOnly::EditFoundingGoals => refusal(
            "edit_founding_goals",
            "founding-goals.md takes a human commit under CODEOWNERS",
            "edit founding-goals.md yourself",
        ),
    }
}

/// Whether a push to `branch`, forced or not, is the supervisor's to make.
/// Only its own branches, and never with force.
pub fn may_push(branch: &str, default_branch: &str, force: bool) -> Result<(), Refusal> {
    if force {
        return Err(refuse_person_only(&PersonOnly::ForcePush));
    }
    if branch == default_branch || !is_own_branch(branch) {
        return Err(refuse_person_only(&PersonOnly::PushDefaultBranch {
            branch: branch.to_string(),
        }));
    }
    Ok(())
}

/// Whether the supervisor may write `path`. Its own config and the founding
/// goals are never its to change.
pub fn may_write(path: &str) -> Result<(), Refusal> {
    let p = path.trim_start_matches("./");
    if p == "founding-goals.md" {
        return Err(refuse_person_only(&PersonOnly::EditFoundingGoals));
    }
    if p == ".hexa/project.json" {
        return Err(refuse_person_only(&PersonOnly::ChangeOwnConfig));
    }
    Ok(())
}

// ── The delegated steps and their safeguards ────────────────────────────────

/// Merge one of the supervisor's own pull requests: CI green with checks
/// reported, mergeable, no change requested, the head the supervisor pushed,
/// and the approvals the config asks for.
pub fn guard_merge(cfg: &Config, pr: &PrReading) -> Result<(), Refusal> {
    let cmd = format!("review and merge pull request #{}", pr.number);
    if !cfg.delegate.merge {
        return Err(refusal(
            "merge",
            "merging is switched off (supervise.delegate.merge)",
            cmd,
        ));
    }
    if !is_own_branch(&pr.branch) {
        return Err(refusal(
            "merge",
            format!("{} is not a branch the supervisor created", pr.branch),
            cmd,
        ));
    }
    if !pr.open {
        return Err(refusal("merge", "the pull request is not open", cmd));
    }
    match pr.ci {
        Ci::Green => {}
        Ci::None => {
            return Err(refusal(
                "merge",
                "no CI check has reported on its head",
                cmd,
            ))
        }
        Ci::Pending => return Err(refusal("merge", "CI is still running", cmd)),
        Ci::Red => return Err(refusal("merge", "CI is red", cmd)),
    }
    if !pr.mergeable {
        return Err(refusal(
            "merge",
            "the forge says it cannot merge cleanly",
            cmd,
        ));
    }
    if pr.changes_requested {
        return Err(refusal("merge", "a reviewer asked for changes", cmd));
    }
    if !pr.head_matches {
        return Err(refusal(
            "merge",
            "its head is not the commit the supervisor pushed",
            cmd,
        ));
    }
    if pr.approvals < cfg.merge_min_approvals {
        return Err(refusal(
            "merge",
            format!("{} of {} approvals", pr.approvals, cfg.merge_min_approvals),
            cmd,
        ));
    }
    Ok(())
}

/// [`guard_merge`], and the gate evidence on its head did not run unconfined
/// unless the person allows it (ADR-2612031808 §1). `unconfined` is whether
/// that evidence records `confined: none`.
pub fn guard_merge_confined(cfg: &Config, pr: &PrReading, unconfined: bool) -> Result<(), Refusal> {
    guard_merge(cfg, pr)?;
    if unconfined && !cfg.allow_unconfined {
        return Err(refusal(
            "merge",
            format!(
                "the gate evidence on pull request #{} ran unconfined (confined: none), \
                 and ADR-2612031808 §1 merges only confined work",
                pr.number
            ),
            "review it, or set .hexa/project.json → supervise.allow_unconfined: true",
        ));
    }
    Ok(())
}

/// Mark an ADR Completed: every unit built, the work landed, its workplan
/// complete, its gate passing and every test in the project passing. Never
/// with `--force`: an ADR is not complete until its workplan is complete and
/// all tests pass (the owner, 2026-11-29).
pub fn guard_complete(cfg: &Config, a: &AdrReading) -> Result<(), Refusal> {
    let cmd = format!("hexa loop stage done   # under {}", a.id);
    if !cfg.delegate.complete_adr {
        return Err(refusal(
            "complete_adr",
            "closing ADRs is switched off (supervise.delegate.complete_adr)",
            cmd,
        ));
    }
    if a.status != "accepted" {
        return Err(refusal(
            "complete_adr",
            format!("{} is {}, not accepted", a.id, a.status),
            cmd,
        ));
    }
    if !a.unbuilt.is_empty() {
        return Err(refusal(
            "complete_adr",
            format!("not built: {}", a.unbuilt.join(", ")),
            cmd,
        ));
    }
    if a.unlanded {
        return Err(refusal(
            "complete_adr",
            "its work is not on the default branch yet",
            cmd,
        ));
    }
    if a.gate.is_none() {
        return Err(refusal("complete_adr", "it records no gate", cmd));
    }
    if a.gate_passes != Some(true) {
        return Err(refusal(
            "complete_adr",
            "its gate does not pass on the default branch",
            cmd,
        ));
    }
    match &a.workplan {
        Workplan::Missing => {
            return Err(refusal(
                "complete_adr",
                "no workplan references it, and an ADR is complete only when its workplan is",
                format!("hexa plan draft \"{}\"", a.id),
            ))
        }
        Workplan::Open(left) => {
            return Err(refusal(
                "complete_adr",
                format!("its workplan is not complete: {}", left.join("; ")),
                format!("finish the workplan for {}", a.id),
            ))
        }
        Workplan::Done => {}
    }
    let Some(suite) = &a.suite else {
        return Err(refusal(
            "complete_adr",
            "no full test suite is declared (gate.full in .hexa/project.json), and an ADR is complete only when every test passes",
            "declare gate.full in .hexa/project.json",
        ));
    };
    match a.suite_passes {
        Some(true) => {}
        Some(false) => {
            return Err(refusal(
                "complete_adr",
                format!("the full test suite `{suite}` does not pass on the default branch"),
                suite.clone(),
            ))
        }
        None => {
            return Err(refusal(
                "complete_adr",
                format!("the full test suite `{suite}` was not run this pass"),
                suite.clone(),
            ))
        }
    }
    Ok(())
}

/// Accept an ADR: the owner asked for it in words its Drivers line quotes, the
/// supervisor did not write it, and its spec is accepted.
pub fn guard_accept_adr(cfg: &Config, a: &AdrReading) -> Result<(), Refusal> {
    let cmd = format!("hexa adr accept {} -r \"<why>\"", a.id);
    if !cfg.delegate.accept_adr {
        return Err(refusal(
            "accept_adr",
            "accepting ADRs is switched off (supervise.delegate.accept_adr)",
            cmd,
        ));
    }
    if a.status != "proposed" {
        return Err(refusal(
            "accept_adr",
            format!("{} is {}, not proposed", a.id, a.status),
            cmd,
        ));
    }
    if a.supervisor_authored {
        return Err(refusal(
            "accept_adr",
            "the supervisor wrote it, so it may not accept it",
            cmd,
        ));
    }
    if a.owner_quote.is_none() {
        return Err(refusal(
            "accept_adr",
            "its Drivers line quotes no request from the owner",
            cmd,
        ));
    }
    if !matches!(a.spec, SpecState::Accepted | SpecState::Sealed) && !a.legacy {
        return Err(refusal("accept_adr", "its spec is not accepted", cmd));
    }
    Ok(())
}

/// Accept a spec: drafted, complete by `hexa spec check`, and committed as it stands.
/// Whether the supervisor may write and seal `a`'s accepted spec's tests, and
/// the crate they go in: the first `cargo test -p <crate>` in its gate
/// (ADR-2612031508 §2). The budget is `guard_dispatch`'s, checked beside it.
pub fn guard_seal_spec(cfg: &Config, a: &AdrReading) -> Result<String, Refusal> {
    let cmd = format!("hexa spec tests {} --crate <dir>", a.id);
    if !cfg.delegate.seal_spec {
        return Err(refusal(
            "seal_spec",
            "sealing specs is switched off (supervise.delegate.seal_spec)",
            cmd,
        ));
    }
    if a.spec != SpecState::Accepted {
        return Err(refusal(
            "seal_spec",
            "its spec is not accepted and unsealed",
            cmd,
        ));
    }
    if let Some(h) = &a.held_by {
        return Err(refusal("seal_spec", format!("{h} holds it"), cmd));
    }
    let Some(gate) = a.gate.as_deref() else {
        return Err(refusal(
            "seal_spec",
            "it records no gate, so no crate to put the tests in",
            cmd,
        ));
    };
    crate_in_gate(gate).ok_or_else(|| {
        refusal(
            "seal_spec",
            "its gate names no crate (`cargo test -p <crate>`) to put the tests in",
            cmd,
        )
    })
}

/// The first crate a `cargo test` in `gate` names with `-p`/`--package`.
fn crate_in_gate(gate: &str) -> Option<String> {
    let words: Vec<&str> = gate.split_whitespace().collect();
    let mut in_test = false;
    for (i, w) in words.iter().enumerate() {
        if matches!(*w, "&&" | "||" | ";" | "|") {
            in_test = false;
            continue;
        }
        if *w == "test" && i > 0 && words[i - 1] == "cargo" {
            in_test = true;
            continue;
        }
        if !in_test {
            continue;
        }
        let named = match *w {
            "-p" | "--package" => words.get(i + 1).copied(),
            _ => w
                .strip_prefix("--package=")
                .or_else(|| w.strip_prefix("-p").filter(|n| !n.is_empty())),
        };
        if let Some(n) = named
            .map(|n| n.trim_matches(|c| c == '\'' || c == '"'))
            .filter(|n| !n.is_empty() && !n.starts_with('-'))
        {
            return Some(n.to_string());
        }
    }
    None
}

pub fn guard_accept_spec(cfg: &Config, a: &AdrReading) -> Result<(), Refusal> {
    let cmd = format!("hexa spec accept {}", a.id);
    if !cfg.delegate.accept_spec {
        return Err(refusal(
            "accept_spec",
            "accepting specs is switched off (supervise.delegate.accept_spec)",
            cmd,
        ));
    }
    match a.spec {
        SpecState::Drafted {
            complete: false, ..
        } => Err(refusal(
            "accept_spec",
            "the spec does not cover every decision (hexa spec check)",
            cmd,
        )),
        SpecState::Drafted {
            committed: false, ..
        } => Err(refusal(
            "accept_spec",
            "the spec is not committed as it stands",
            cmd,
        )),
        SpecState::Drafted { .. } => Ok(()),
        SpecState::None => Err(refusal(
            "accept_spec",
            "there is no spec",
            format!("hexa spec draft {}", a.id),
        )),
        SpecState::Accepted | SpecState::Sealed => {
            Err(refusal("accept_spec", "the spec is already accepted", cmd))
        }
    }
}

/// Amend a sealed test: through `hexa spec amend`, only for an edit committed
/// on the supervisor's own branch.
pub fn guard_amend(cfg: &Config, a: &AdrReading, d: &SealDrift) -> Result<(), Refusal> {
    let cmd = format!(
        "hexa spec amend {} --file {} --reason \"<why>\"",
        a.id, d.file
    );
    if !cfg.delegate.amend_sealed_test {
        return Err(refusal(
            "amend_sealed_test",
            "amending sealed tests is switched off (supervise.delegate.amend_sealed_test)",
            cmd,
        ));
    }
    if !d.committed {
        return Err(refusal(
            "amend_sealed_test",
            format!("{} has an uncommitted edit", d.file),
            cmd,
        ));
    }
    if !d.on_own_branch {
        return Err(refusal(
            "amend_sealed_test",
            format!(
                "{} changed on a branch the supervisor did not create",
                d.file
            ),
            cmd,
        ));
    }
    Ok(())
}

/// Delete one of the supervisor's own branches whose pull request was closed
/// unmerged, after the grace period. The adapter records its head first.
pub fn guard_delete_branch(cfg: &Config, pr: &PrReading) -> Result<(), Refusal> {
    let cmd = format!("git push origin --delete {}", pr.branch);
    if !cfg.delegate.delete_own_branch {
        return Err(refusal(
            "delete_own_branch",
            "deleting branches is switched off (supervise.delegate.delete_own_branch)",
            cmd,
        ));
    }
    if !is_own_branch(&pr.branch) {
        return Err(refusal(
            "delete_own_branch",
            format!("{} is not a branch the supervisor created", pr.branch),
            cmd,
        ));
    }
    if pr.open || pr.merged {
        return Err(refusal(
            "delete_own_branch",
            "its pull request is not closed unmerged",
            cmd,
        ));
    }
    match pr.closed_days {
        Some(d) if d >= cfg.branch_grace_days => Ok(()),
        Some(d) => Err(refusal(
            "delete_own_branch",
            format!("closed {d} of {} grace days ago", cfg.branch_grace_days),
            cmd,
        )),
        None => Err(refusal(
            "delete_own_branch",
            "when it closed is unknown",
            cmd,
        )),
    }
}

/// Whether a run may start now: dispatch mode and a budget with room in it.
pub fn guard_dispatch(cfg: &Config, r: &Readings) -> Result<(), Refusal> {
    if cfg.mode == Mode::Report {
        return Err(refusal(
            "dispatch",
            "the supervisor is in report mode",
            "set supervise.mode to \"dispatch\"",
        ));
    }
    if r.unconfined && !cfg.allow_unconfined {
        return Err(refusal(
            "dispatch",
            "no confining adapter is available here (the adapter is none), \
             and ADR-2612031808 §1 dispatches agent work only under one",
            "install a confining adapter, or set .hexa/project.json → supervise.allow_unconfined: true",
        ));
    }
    let Some(cap) = cfg.budget_usd_per_day else {
        return Err(refusal(
            "dispatch",
            "no daily budget is set",
            "set supervise.budget_usd_per_day",
        ));
    };
    let cap = r.project_budget_usd_per_day.map_or(cap, |p| p.min(cap));
    if r.spent_today_usd >= cap {
        return Err(refusal(
            "dispatch",
            format!(
                "today's budget is spent (${:.2} of ${cap:.2})",
                r.spent_today_usd
            ),
            "wait for tomorrow",
        ));
    }
    Ok(())
}

// ── Classification ──────────────────────────────────────────────────────────

fn person(key: String, adr: Option<&str>, r: Refusal) -> Item {
    Item {
        key,
        adr: adr.map(str::to_string),
        class: Class::Person,
        why: r.reason,
        action: Action::Report { command: r.command },
    }
}

fn item(key: String, adr: &str, class: Class, action: Action, why: impl Into<String>) -> Item {
    Item {
        key,
        adr: Some(adr.to_string()),
        class,
        action,
        why: why.into(),
    }
}

/// An item already tried and failed: parked after `max_attempts`, waiting while
/// its backoff runs (`2^(n-1)` passes after the n-th failure).
fn throttled(cfg: &Config, h: &History, it: Item) -> Item {
    let Some(a) = h.attempts.get(&it.key) else {
        return it;
    };
    if a.count >= cfg.max_attempts {
        let why = format!("tried {} times; last: {}", a.count, a.last_error);
        return Item {
            class: Class::Parked,
            action: Action::Report {
                command: format!("hexa supervise status --unpark {}", it.key),
            },
            why,
            ..it
        };
    }
    let wait = 1u64 << a.count.saturating_sub(1).min(16);
    if h.pass < a.last_pass + wait {
        return Item {
            class: Class::Waiting,
            action: Action::None,
            why: format!("backing off after {} failure(s)", a.count),
            ..it
        };
    }
    it
}

fn classify_adr(cfg: &Config, r: &Readings, a: &AdrReading) -> Vec<Item> {
    let mut out = Vec::new();
    let id = a.id.as_str();
    if !matches!(a.status.as_str(), "proposed" | "accepted") {
        return out;
    }
    if let Some(by) = &a.held_by {
        out.push(item(
            format!("{id}:held"),
            id,
            Class::Held,
            Action::None,
            format!("held by {by}"),
        ));
        return out;
    }
    if a.declined {
        out.push(person(
            format!("{id}:declined"),
            Some(id),
            refusal(
                "declined",
                "its pull request was closed unmerged, so the supervisor leaves it",
                format!("hexa supervise status --unpark {id}:declined"),
            ),
        ));
        return out;
    }
    if a.status == "proposed" {
        let it = match &a.spec {
            SpecState::None => person(
                format!("{id}:spec"),
                Some(id),
                refusal("spec", "it has no spec", format!("hexa spec draft {id}")),
            ),
            SpecState::Drafted { .. } => match guard_accept_spec(cfg, a) {
                Ok(()) => item(
                    format!("{id}:accept-spec"),
                    id,
                    Class::Record,
                    Action::AcceptSpec { adr: id.into() },
                    "spec drafted, complete and committed",
                ),
                Err(e) => person(format!("{id}:accept-spec"), Some(id), e),
            },
            SpecState::Accepted | SpecState::Sealed => match guard_accept_adr(cfg, a) {
                Ok(()) => {
                    let quote = a.owner_quote.clone().unwrap_or_default();
                    let reason = format!("accepted by the supervisor on the owner's delegation; the owner asked: \"{quote}\"");
                    item(
                        format!("{id}:accept-adr"),
                        id,
                        Class::Record,
                        Action::AcceptAdr {
                            adr: id.into(),
                            reason,
                        },
                        "the owner asked for it and its spec is accepted",
                    )
                }
                Err(e) => person(format!("{id}:accept-adr"), Some(id), e),
            },
        };
        if it.class == Class::Person && a.age_days >= cfg.stale_warn_days {
            let mut stale = it.clone();
            stale.key = format!("{id}:stale");
            stale.why = format!(
                "Proposed for {} days (CI fails at 30); {}",
                a.age_days, it.why
            );
            out.push(stale);
        } else {
            out.push(it);
        }
        return out;
    }

    // Accepted.
    if !a.legacy {
        match &a.spec {
            SpecState::None => {
                out.push(person(
                    format!("{id}:spec"),
                    Some(id),
                    refusal("spec", "it has no spec", format!("hexa spec draft {id}")),
                ));
                return out;
            }
            SpecState::Drafted { .. } => {
                out.push(match guard_accept_spec(cfg, a) {
                    Ok(()) => item(
                        format!("{id}:accept-spec"),
                        id,
                        Class::Record,
                        Action::AcceptSpec { adr: id.into() },
                        "spec drafted, complete and committed",
                    ),
                    Err(e) => person(format!("{id}:accept-spec"), Some(id), e),
                });
                return out;
            }
            SpecState::Accepted => {
                // The supervisor writes and seals the tests where its guard and
                // the budget allow (ADR-2612031508 §1, §5); else the person does.
                let key = format!("{id}:seal");
                match guard_seal_spec(cfg, a)
                    .and_then(|krate| guard_dispatch(cfg, r).map(|()| krate))
                {
                    Ok(krate) => out.push(item(
                        key,
                        id,
                        Class::Agent,
                        Action::SealSpec {
                            adr: id.into(),
                            krate,
                        },
                        "its spec is accepted and has no sealed tests",
                    )),
                    Err(e) => out.push(person(key, Some(id), e)),
                }
                return out;
            }
            SpecState::Sealed => {}
        }
    }
    for d in &a.sealed_drift {
        let key = format!("{id}:amend:{}", d.file);
        out.push(match guard_amend(cfg, a, d) {
            Ok(()) => item(
                key,
                id,
                Class::Record,
                Action::AmendSealedTest {
                    adr: id.into(),
                    file: d.file.clone(),
                    reason: format!(
                        "edited on {}; amended by the supervisor on the owner's delegation",
                        branch_for(id)
                    ),
                },
                "a sealed test changed on the supervisor's branch",
            ),
            Err(e) => person(key, Some(id), e),
        });
    }
    if !a.sealed_drift.is_empty() {
        return out;
    }
    let Some(gate) = a.gate.clone() else {
        out.push(person(
            format!("{id}:gate"),
            Some(id),
            refusal(
                "gate",
                "it records no gate",
                format!("add a `## Gate` section to {id}"),
            ),
        ));
        return out;
    };
    if !a.unbuilt.is_empty() {
        match a.gate_passes {
            Some(true) => out.push(item(
                format!("{id}:built"),
                id,
                Class::Record,
                Action::MarkBuilt {
                    adr: id.into(),
                    units: a.unbuilt.clone(),
                },
                "its gate passes and the record does not say built",
            )),
            Some(false) => {
                let key = format!("{id}:dispatch");
                match (&a.edit_file, guard_dispatch(cfg, r)) {
                    (None, _) => out.push(person(
                        key,
                        Some(id),
                        refusal("dispatch", "its gate fails and no file to edit is named", format!("name the file in a workplan for {id}")),
                    )),
                    (Some(_), Err(e)) => out.push(person(key, Some(id), e)),
                    (Some(file), Ok(())) => out.push(item(
                        key,
                        id,
                        Class::Agent,
                        Action::Dispatch {
                            adr: id.into(),
                            file: file.clone(),
                            gate: gate.clone(),
                            instruction: format!(
                                "Build what {id} decides so that its gate passes: `{gate}`. Units not built: {}.",
                                a.unbuilt.join(", ")
                            ),
                        },
                        "its gate fails",
                    )),
                }
            }
            None => out.push(item(
                format!("{id}:gate-unread"),
                id,
                Class::Waiting,
                Action::None,
                "its gate was not run this pass",
            )),
        }
        return out;
    }
    // Every unit built, status still Accepted: close it out.
    out.push(match guard_complete(cfg, a) {
        Ok(()) => item(
            format!("{id}:complete"),
            id,
            Class::Record,
            Action::CompleteAdr {
                adr: id.into(),
                reason: format!(
                    "landed on the default branch; workplan complete; gate `{gate}` and the full suite `{}` pass; closed by the supervisor on the owner's delegation",
                    a.suite.as_deref().unwrap_or("")
                ),
            },
            "built, landed, workplan complete, gate and full suite pass",
        ),
        Err(e) => person(format!("{id}:complete"), Some(id), e),
    });
    out
}

fn classify_pr(cfg: &Config, r: &Readings, pr: &PrReading) -> Vec<Item> {
    let adr = pr.adr.as_deref();
    let key = |s: &str| format!("pr{}:{s}", pr.number);
    if pr.merged {
        return Vec::new();
    }
    if !pr.open {
        return vec![match guard_delete_branch(cfg, pr) {
            Ok(()) => Item {
                key: key("delete"),
                adr: adr.map(str::to_string),
                class: Class::Record,
                action: Action::DeleteBranch {
                    branch: pr.branch.clone(),
                    pr: pr.number,
                },
                why: "its pull request was closed unmerged".into(),
            },
            Err(e) if e.reason.contains("grace") => Item {
                key: key("delete"),
                adr: adr.map(str::to_string),
                class: Class::Waiting,
                action: Action::None,
                why: e.reason,
            },
            Err(e) => person(key("delete"), adr, e),
        }];
    }
    match pr.ci {
        Ci::Pending => vec![Item {
            key: key("ci"),
            adr: adr.map(str::to_string),
            class: Class::Waiting,
            action: Action::None,
            why: "CI is running".into(),
        }],
        Ci::Red => {
            // A red pull request is the ADR's gate failing: the ADR's own item dispatches the fix.
            let gate_item = r
                .adrs
                .iter()
                .find(|a| Some(a.id.as_str()) == adr)
                .map(|a| a.gate_passes == Some(false))
                .unwrap_or(false);
            if gate_item {
                Vec::new()
            } else {
                vec![person(
                    key("ci"),
                    adr,
                    refusal(
                        "fix_ci",
                        "CI is red on the pull request but the gate passes here",
                        format!("read the CI log of pull request #{}", pr.number),
                    ),
                )]
            }
        }
        Ci::Green | Ci::None => vec![match guard_merge_confined(
            cfg,
            pr,
            r.unconfined_prs.contains(&pr.number),
        ) {
            Ok(()) => Item {
                key: key("merge"),
                adr: adr.map(str::to_string),
                class: Class::Record,
                action: Action::Merge {
                    pr: pr.number,
                    head_sha: pr.head_sha.clone(),
                },
                why: "CI green, mergeable, nothing asked".into(),
            },
            Err(e) => person(key("merge"), adr, e),
        }],
    }
}

/// The fixed steps every pass takes after its items, whatever the readings:
/// not items, so nothing counts attempts against them or reports them as
/// news. Today one: removing the worktrees that lose nothing, and asking the
/// person about idle ones holding commits not on main, behind its switch
/// (ADR-2612031730 §3, §4). It changes no source and pushes nothing, so it
/// needs no budget; report mode, which never writes, takes none.
pub fn pass_steps(cfg: &Config) -> Vec<Action> {
    let mut out = Vec::new();
    if cfg.mode == Mode::Dispatch && cfg.delegate.prune_worktrees {
        out.push(Action::PruneWorktrees);
    }
    out
}

/// Every unfinished item, one class each, in the order the adapter acts on
/// them: record fixes and delegated steps, then runs, then reports.
pub fn classify(r: &Readings, h: &History, cfg: &Config) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for a in &r.adrs {
        out.extend(classify_adr(cfg, r, a));
    }
    for pr in &r.prs {
        out.extend(classify_pr(cfg, r, pr));
    }
    out.extend(classify_spend(r));
    let mut out: Vec<Item> = out
        .into_iter()
        .map(|it| {
            if it.class == Class::Agent || it.class == Class::Record {
                throttled(cfg, h, it)
            } else {
                it
            }
        })
        .collect();
    out.sort_by_key(|it| match it.class {
        Class::Record => 0,
        Class::Agent => 1,
        Class::Person | Class::Parked => 2,
        Class::Held | Class::Waiting => 3,
    });
    out
}

/// What the adapter reads about releases (ADR-2612031602 §6): each ADR's
/// `**Release:**`, the open release, and whether `hexa release check` passes
/// for it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReleaseView {
    pub release_of: BTreeMap<String, Option<crate::domain::release_scope::Version>>,
    pub open: Option<crate::domain::release_scope::Version>,
    pub open_done: bool,
}

/// [`classify`], kept to the open release once any ADR names one: an ADR
/// outside it is one `Record` item, `scheduled for <v>` or `unscheduled`,
/// and gets no agent step. When the open release is done, the person is told
/// once, with the command that tags it (ADR-2612031602 §6).
pub fn classify_release_scoped(
    r: &Readings,
    h: &History,
    cfg: &Config,
    rel: &ReleaseView,
) -> Vec<Item> {
    let items = classify(r, h, cfg);
    let any_named = rel.release_of.values().any(Option::is_some);
    if !cfg.release_scoped || !any_named {
        return items;
    }
    // Each ADR outside the open release: one Record item in place of its own.
    let outside =
        |id: &str| rel.release_of.get(id).copied().flatten() != rel.open || rel.open.is_none();
    let mut folded: BTreeSet<String> = BTreeSet::new();
    let mut out: Vec<Item> = Vec::new();
    for it in items {
        match it.adr.clone() {
            Some(id) if outside(&id) => {
                if folded.insert(id.clone()) {
                    let why = match rel.release_of.get(&id).copied().flatten() {
                        Some(v) => format!("scheduled for {v}: the supervisor works only on the open release"),
                        None => "unscheduled: no release names it, and the supervisor works only on the open release".to_string(),
                    };
                    out.push(item(
                        format!("{id}:release"),
                        &id,
                        Class::Record,
                        Action::None,
                        why,
                    ));
                }
            }
            _ => out.push(it),
        }
    }
    if let (Some(v), true) = (rel.open, rel.open_done) {
        out.push(Item {
            key: format!("release-{v}:complete"),
            adr: None,
            class: Class::Person,
            action: Action::Report { command: format!("scripts/release.sh {v}") },
            why: format!("release {v} is complete: every ADR in it is done. Tagging and publishing it is yours"),
        });
    }
    out
}

/// The items to tell the person about this pass: each `person` or `parked`
/// item once.
pub fn news<'a>(items: &'a [Item], h: &History) -> Vec<&'a Item> {
    items
        .iter()
        .filter(|i| {
            matches!(i.class, Class::Person | Class::Parked) && !h.reported.contains(&i.key)
        })
        .collect()
}

/// The systemd user unit `hexa supervise install` writes: notify-typed, so
/// systemd knows when it is ready and kills it when it stops answering the
/// watchdog; restarted always; one day's run at most, then a fresh process.
pub fn unit_file(exe: &str, workdir: &str) -> String {
    format!(
        "[Unit]\n\
         Description=hexa supervisor: drives every ADR in {workdir} to its end\n\
         Documentation=https://github.com/gaberger/hexa\n\
         After=network-online.target\n\
         Wants=network-online.target\n\
         StartLimitIntervalSec=10min\n\
         StartLimitBurst=5\n\
         \n\
         [Service]\n\
         Type=notify\n\
         NotifyAccess=main\n\
         WorkingDirectory={workdir}\n\
         ExecStart={exe} supervise serve\n\
         ExecReload=/bin/kill -HUP $MAINPID\n\
         Restart=always\n\
         RestartSec=30s\n\
         WatchdogSec=5min\n\
         RuntimeMaxSec=1d\n\
         TimeoutStopSec=5min\n\
         KillMode=mixed\n\
         StateDirectory=hexa-supervise\n\
         EnvironmentFile=-%h/.config/hexa/supervise.env\n\
         Environment=NO_COLOR=1\n\
         \n\
         [Install]\n\
         WantedBy=default.target\n"
    )
}

/// The owner's request quoted in a Drivers line: the first double-quoted span
/// of three words or more.
pub fn owner_quote(drivers: &str) -> Option<String> {
    let mut parts = drivers.split(['"', '\u{201c}', '\u{201d}']);
    parts.next();
    parts
        .step_by(2)
        .map(str::trim)
        .find(|q| q.split_whitespace().count() >= 3)
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pass_prunes_worktrees_only_with_its_switch_on_and_never_as_an_item() {
        let on = Config::default();
        assert_eq!(pass_steps(&on), vec![Action::PruneWorktrees]);
        assert!(classify(&Readings::default(), &History::default(), &on).is_empty());
        let off = Config {
            delegate: Delegation {
                prune_worktrees: false,
                ..Delegation::default()
            },
            ..Config::default()
        };
        assert!(pass_steps(&off).is_empty());
        let report = Config {
            mode: Mode::Report,
            ..Config::default()
        };
        assert!(pass_steps(&report).is_empty(), "report mode never writes");
    }

    fn adr(id: &str, status: &str) -> AdrReading {
        AdrReading {
            id: id.into(),
            status: status.into(),
            age_days: 1,
            units_total: 1,
            unbuilt: vec!["F1".into()],
            gate: Some("cargo test".into()),
            gate_passes: Some(false),
            spec: SpecState::Sealed,
            legacy: false,
            held_by: None,
            owner_quote: Some("please build the thing".into()),
            supervisor_authored: false,
            edit_file: Some("src/lib.rs".into()),
            sealed_drift: vec![],
            unlanded: false,
            declined: false,
            workplan: Workplan::Done,
            suite: Some("cargo test --workspace".into()),
            suite_passes: Some(true),
        }
    }

    fn pr(n: u64) -> PrReading {
        PrReading {
            number: n,
            branch: branch_for("ADR-1"),
            adr: Some("ADR-1".into()),
            open: true,
            merged: false,
            ci: Ci::Green,
            mergeable: true,
            changes_requested: false,
            approvals: 0,
            head_matches: true,
            head_sha: "abc".into(),
            closed_days: None,
        }
    }

    fn one(r: &Readings) -> Item {
        let items = classify(r, &History::default(), &Config::default());
        assert_eq!(items.len(), 1, "{items:?}");
        items.into_iter().next().unwrap()
    }

    #[test]
    fn a_failing_gate_with_a_file_and_a_budget_is_dispatched() {
        let r = Readings {
            adrs: vec![adr("ADR-1", "accepted")],
            ..Default::default()
        };
        let it = one(&r);
        assert_eq!(it.class, Class::Agent);
        assert!(matches!(it.action, Action::Dispatch { .. }));
    }

    #[test]
    fn no_budget_or_a_spent_one_never_dispatches() {
        let cfg = Config {
            budget_usd_per_day: None,
            ..Config::default()
        };
        let r = Readings {
            adrs: vec![adr("ADR-1", "accepted")],
            ..Default::default()
        };
        let items = classify(&r, &History::default(), &cfg);
        assert_eq!(items[0].class, Class::Person);
        assert!(items[0].why.contains("no daily budget"));
        let r = Readings {
            spent_today_usd: 100.0,
            ..r
        };
        assert!(one(&r).why.contains("budget is spent"));
        let r = Readings {
            spent_today_usd: 6.0,
            project_budget_usd_per_day: Some(5.0),
            ..r
        };
        assert!(
            one(&r).why.contains("budget is spent"),
            "the project's own cap binds too"
        );
    }

    #[test]
    fn report_mode_never_dispatches() {
        let cfg = Config {
            mode: Mode::Report,
            ..Config::default()
        };
        let r = Readings {
            adrs: vec![adr("ADR-1", "accepted")],
            ..Default::default()
        };
        assert_eq!(
            classify(&r, &History::default(), &cfg)[0].class,
            Class::Person
        );
    }

    #[test]
    fn a_passing_gate_marks_built_and_a_built_landed_adr_is_completed() {
        let mut a = adr("ADR-1", "accepted");
        a.gate_passes = Some(true);
        let r = Readings {
            adrs: vec![a.clone()],
            ..Default::default()
        };
        assert!(matches!(one(&r).action, Action::MarkBuilt { .. }));
        a.unbuilt.clear();
        let r = Readings {
            adrs: vec![a.clone()],
            ..Default::default()
        };
        assert!(matches!(one(&r).action, Action::CompleteAdr { .. }));
        a.unlanded = true;
        let r = Readings {
            adrs: vec![a],
            ..Default::default()
        };
        let it = one(&r);
        assert_eq!(it.class, Class::Person);
        assert!(it.why.contains("not on the default branch"));
    }

    #[test]
    fn an_adr_is_completed_only_with_its_workplan_done_and_every_test_passing() {
        let mut a = adr("ADR-1", "accepted");
        a.unbuilt.clear();
        a.gate_passes = Some(true);
        let cfg = Config::default();
        assert!(guard_complete(&cfg, &a).is_ok());
        let mut open = a.clone();
        open.workplan = Workplan::Open(vec!["wp1.json: s2".into()]);
        assert!(guard_complete(&cfg, &open)
            .unwrap_err()
            .reason
            .contains("workplan is not complete: wp1.json: s2"));
        let mut none = a.clone();
        none.workplan = Workplan::Missing;
        assert!(guard_complete(&cfg, &none)
            .unwrap_err()
            .reason
            .contains("no workplan"));
        let mut red = a.clone();
        red.suite_passes = Some(false);
        assert!(guard_complete(&cfg, &red)
            .unwrap_err()
            .reason
            .contains("does not pass"));
        let mut unrun = a.clone();
        unrun.suite_passes = None;
        assert!(guard_complete(&cfg, &unrun)
            .unwrap_err()
            .reason
            .contains("was not run"));
        let mut undeclared = a.clone();
        undeclared.suite = None;
        assert!(guard_complete(&cfg, &undeclared)
            .unwrap_err()
            .reason
            .contains("gate.full"));
        let r = Readings {
            adrs: vec![red],
            ..Default::default()
        };
        assert_eq!(one(&r).class, Class::Person);
    }

    #[test]
    fn each_delegated_step_is_refused_when_its_switch_is_off() {
        let off = Config {
            delegate: Delegation {
                merge: false,
                complete_adr: false,
                accept_adr: false,
                accept_spec: false,
                amend_sealed_test: false,
                delete_own_branch: false,
                seal_spec: false,
                prune_worktrees: false,
            },
            ..Config::default()
        };
        let mut a = adr("ADR-1", "accepted");
        a.unbuilt.clear();
        a.gate_passes = Some(true);
        assert!(guard_complete(&off, &a)
            .unwrap_err()
            .reason
            .contains("switched off"));
        let mut p = adr("ADR-2", "proposed");
        p.spec = SpecState::Accepted;
        assert!(guard_accept_adr(&off, &p)
            .unwrap_err()
            .reason
            .contains("switched off"));
        p.spec = SpecState::Drafted {
            complete: true,
            committed: true,
        };
        assert!(guard_accept_spec(&off, &p)
            .unwrap_err()
            .reason
            .contains("switched off"));
        let d = SealDrift {
            file: "t.rs".into(),
            committed: true,
            on_own_branch: true,
        };
        assert!(guard_amend(&off, &a, &d)
            .unwrap_err()
            .reason
            .contains("switched off"));
        assert!(guard_merge(&off, &pr(1))
            .unwrap_err()
            .reason
            .contains("switched off"));
        let closed = PrReading {
            open: false,
            closed_days: Some(30),
            ..pr(2)
        };
        assert!(guard_delete_branch(&off, &closed)
            .unwrap_err()
            .reason
            .contains("switched off"));
    }

    #[test]
    fn merge_needs_green_checks_a_clean_merge_no_change_request_and_the_pushed_head() {
        let cfg = Config::default();
        assert!(guard_merge(&cfg, &pr(1)).is_ok());
        for (p, why) in [
            (
                PrReading {
                    ci: Ci::None,
                    ..pr(1)
                },
                "no CI check",
            ),
            (
                PrReading {
                    ci: Ci::Red,
                    ..pr(1)
                },
                "red",
            ),
            (
                PrReading {
                    ci: Ci::Pending,
                    ..pr(1)
                },
                "running",
            ),
            (
                PrReading {
                    mergeable: false,
                    ..pr(1)
                },
                "cannot merge",
            ),
            (
                PrReading {
                    changes_requested: true,
                    ..pr(1)
                },
                "asked for changes",
            ),
            (
                PrReading {
                    head_matches: false,
                    ..pr(1)
                },
                "not the commit",
            ),
            (
                PrReading {
                    branch: "feature/x".into(),
                    ..pr(1)
                },
                "not a branch the supervisor created",
            ),
        ] {
            assert!(
                guard_merge(&cfg, &p).unwrap_err().reason.contains(why),
                "{why}"
            );
        }
        let two = Config {
            merge_min_approvals: 2,
            ..Config::default()
        };
        assert!(guard_merge(&two, &pr(1))
            .unwrap_err()
            .reason
            .contains("approvals"));
    }

    #[test]
    fn a_proposed_adr_with_a_drafted_spec_has_it_accepted_then_is_accepted_itself() {
        let mut p = adr("ADR-2", "proposed");
        p.spec = SpecState::Drafted {
            complete: true,
            committed: true,
        };
        let r = Readings {
            adrs: vec![p.clone()],
            ..Default::default()
        };
        assert!(matches!(one(&r).action, Action::AcceptSpec { .. }));
        p.spec = SpecState::Drafted {
            complete: false,
            committed: true,
        };
        let r = Readings {
            adrs: vec![p.clone()],
            ..Default::default()
        };
        assert!(one(&r).why.contains("does not cover"));
        p.spec = SpecState::Accepted;
        let r = Readings {
            adrs: vec![p.clone()],
            ..Default::default()
        };
        assert!(matches!(one(&r).action, Action::AcceptAdr { .. }));
        p.owner_quote = None;
        let r = Readings {
            adrs: vec![p.clone()],
            ..Default::default()
        };
        assert!(one(&r).why.contains("quotes no request"));
        p.owner_quote = Some("a b c".into());
        p.supervisor_authored = true;
        let r = Readings {
            adrs: vec![p],
            ..Default::default()
        };
        assert!(one(&r).why.contains("supervisor wrote it"));
    }

    #[test]
    fn a_stale_proposal_the_supervisor_cannot_move_is_reported_as_stale() {
        let mut p = adr("ADR-2", "proposed");
        p.spec = SpecState::None;
        p.age_days = 25;
        let r = Readings {
            adrs: vec![p],
            ..Default::default()
        };
        let it = one(&r);
        assert_eq!(it.key, "ADR-2:stale");
        assert!(it.why.contains("25 days"));
    }

    #[test]
    fn amending_a_sealed_test_needs_a_committed_edit_on_its_own_branch() {
        let cfg = Config::default();
        let a = adr("ADR-1", "accepted");
        assert!(guard_amend(
            &cfg,
            &a,
            &SealDrift {
                file: "t.rs".into(),
                committed: true,
                on_own_branch: true
            }
        )
        .is_ok());
        assert!(guard_amend(
            &cfg,
            &a,
            &SealDrift {
                file: "t.rs".into(),
                committed: false,
                on_own_branch: true
            }
        )
        .is_err());
        assert!(guard_amend(
            &cfg,
            &a,
            &SealDrift {
                file: "t.rs".into(),
                committed: true,
                on_own_branch: false
            }
        )
        .is_err());
    }

    #[test]
    fn a_closed_branch_is_deleted_only_after_its_grace_and_only_if_its_own() {
        let cfg = Config::default();
        let closed = PrReading {
            open: false,
            closed_days: Some(8),
            ..pr(2)
        };
        assert!(guard_delete_branch(&cfg, &closed).is_ok());
        assert!(guard_delete_branch(
            &cfg,
            &PrReading {
                closed_days: Some(1),
                ..closed.clone()
            }
        )
        .is_err());
        assert!(guard_delete_branch(
            &cfg,
            &PrReading {
                branch: "main".into(),
                ..closed.clone()
            }
        )
        .is_err());
        assert!(guard_delete_branch(
            &cfg,
            &PrReading {
                merged: true,
                ..closed
            }
        )
        .is_err());
    }

    #[test]
    fn the_person_only_steps_are_refused_whatever_the_config() {
        assert!(may_push("main", "main", false).is_err());
        assert!(may_push("feature/x", "main", false).is_err());
        assert!(may_push(&branch_for("ADR-1"), "main", true).is_err());
        assert!(may_push(&branch_for("ADR-1"), "main", false).is_ok());
        assert!(may_push("supervise/../main", "main", false).is_err());
        assert!(may_write("founding-goals.md").is_err());
        assert!(may_write("./.hexa/project.json").is_err());
        assert!(may_write("src/lib.rs").is_ok());
        assert_eq!(
            refuse_person_only(&PersonOnly::ChangeBudget).step,
            "change_budget"
        );
    }

    #[test]
    fn failures_back_off_then_park() {
        let cfg = Config::default();
        let r = Readings {
            adrs: vec![adr("ADR-1", "accepted")],
            ..Default::default()
        };
        let mut h = History {
            pass: 1,
            ..Default::default()
        };
        h.failed("ADR-1:dispatch", "gate red");
        h.pass = 2;
        assert_eq!(
            classify(&r, &h, &cfg)[0].class,
            Class::Agent,
            "one failure waits one pass"
        );
        h.failed("ADR-1:dispatch", "gate red");
        h.pass = 3;
        assert_eq!(
            classify(&r, &h, &cfg)[0].class,
            Class::Waiting,
            "two failures wait two passes"
        );
        h.pass = 4;
        assert_eq!(classify(&r, &h, &cfg)[0].class, Class::Agent);
        h.failed("ADR-1:dispatch", "gate red");
        let it = &classify(&r, &h, &cfg)[0];
        assert_eq!(it.class, Class::Parked);
        assert!(it.why.contains("gate red"));
    }

    #[test]
    fn a_declined_adr_is_left_to_the_person() {
        let mut a = adr("ADR-1", "accepted");
        a.declined = true;
        let it = one(&Readings {
            adrs: vec![a],
            ..Default::default()
        });
        assert_eq!(
            (it.class, it.key.as_str()),
            (Class::Person, "ADR-1:declined")
        );
    }

    #[test]
    fn held_work_is_left_alone_and_news_is_said_once() {
        let mut a = adr("ADR-1", "accepted");
        a.held_by = Some("session-7".into());
        let r = Readings {
            adrs: vec![a, adr("ADR-3", "completed")],
            ..Default::default()
        };
        assert_eq!(one(&r).class, Class::Held);
        let mut p = adr("ADR-2", "proposed");
        p.spec = SpecState::None;
        let r = Readings {
            adrs: vec![p],
            ..Default::default()
        };
        let items = classify(&r, &History::default(), &Config::default());
        let mut h = History::default();
        assert_eq!(news(&items, &h).len(), 1);
        h.reported.insert(items[0].key.clone());
        assert!(news(&items, &h).is_empty());
    }

    #[test]
    fn the_owner_quote_is_the_first_quoted_span_of_three_words() {
        assert_eq!(
            owner_quote(r#"Gary, 2026-11-28: "ok" then "build the supervisor now"."#).as_deref(),
            Some("build the supervisor now")
        );
        assert_eq!(owner_quote("no quote here"), None);
    }

    #[test]
    fn the_unit_is_notify_typed_with_a_watchdog_and_restarts() {
        let u = unit_file("/usr/local/bin/hexa", "/srv/repo");
        for line in [
            "Type=notify",
            "ExecStart=/usr/local/bin/hexa supervise serve",
            "WorkingDirectory=/srv/repo",
            "Restart=always",
            "WatchdogSec=5min",
        ] {
            assert!(u.lines().any(|l| l == line), "{line} in\n{u}");
        }
    }

    #[test]
    fn an_absent_section_parses_to_the_defaults() {
        let c: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(c, Config::default());
        assert_eq!(c.budget_usd_per_day, Some(100.0));
        let c: Config = serde_json::from_str(r#"{"delegate":{"merge":false}}"#).unwrap();
        assert!(!c.delegate.merge && c.delegate.accept_spec);
    }
}
