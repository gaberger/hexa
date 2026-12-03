//! `hexa agent register|report|list|release` — the task ledger's verbs
//! (ADR-2611051850, phases 2 and 3).
//!
//! hexa keeps the record and the rules; the harness owns the processes. An
//! agent (or whoever runs it) claims a task and the paths it will edit with
//! `register`, edits inside that lease, and closes the task with `report`.
//! hexa never spawns, supervises or kills an agent.
//!
//! Every verb prints JSON when stdout is not a terminal, and with `--json`.
//! Every refusal is an object with `code`, `message`, `hint`, `field` and
//! `retryable`, and exits 1. Every write takes `--dry-run`: all checks run,
//! nothing is written.
//!
//! A task closes with the evidence it has (ADR-2612011643 §5): `passed`
//! reruns its gate (here, or through `test.remote` for a pushed commit, never
//! falling back to a run here); `done` closes a task with no gate on a commit
//! the remote holds, as `done (uncounted)`; `release` frees a task as
//! `released`, never `abandoned`. `register --plan` claims a workplan task,
//! its files as the leases (§7).

use clap::{Subcommand, ValueEnum};
use hexa_core::ports::evidence::{read_gate_evidence, Evidence};
use hexa_core::ports::ledger::{
    find_overlap, never_leasable, normalize_lease, Ledger, LedgerError, Task, TaskStatus,
};
use serde_json::{json, Value};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::commands::lease_layers::{self, Arch};
use crate::commands::{run_record, task_ledger};

#[derive(Clone, Copy, Debug, ValueEnum, PartialEq, Eq)]
pub enum Outcome {
    /// The task's gate passes (rerun here, or through test.remote for --commit)
    Passed,
    Failed,
    Killed,
    /// A task with no gate (docs, an ADR, a plan), closed on a --commit the remote holds
    Done,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Outcome::Passed => "passed",
            Outcome::Failed => "failed",
            Outcome::Killed => "killed",
            Outcome::Done => "done",
        }
    }
}

#[derive(Subcommand)]
pub enum AgentAction {
    /// Claim a task and the paths it may edit; prints the task id. Refuses a lease that overlaps another task's, a sealed path, or a credential
    #[command(after_help = "\
Layer slices: a lease whose first segment is domain, ports, usecases or adapters and that is not \
an existing path resolves through the layer map to the paths it covers; a slice covering no file is refused.
Contracts: a lease on domain or ports files is refused while a live lease covers a file that imports one \
(Rust `crate::` paths, TS/JS relative imports, read from the files now). A use-case or adapter lease \
records the contract files it imports as `frozen`, and waits while another task leases one of them.
Binding: a session is held to its lease when HEXA_TASK=<id> is in its environment, \
or when its Claude Code agent_id equals --owner. An unbound session is not constrained.
Never leasable: any path a docs/specs/*.json lists as sealed, and credential-looking names \
(.runner, .env*, *.pem, *.key, *.p12, id_rsa*, credentials*, .netrc, *token*, *secret*).
Errors are JSON objects with code, message, hint, field, retryable.")]
    Register {
        /// A short name for the task; with --plan, the id of the workplan task to claim
        #[arg(long)]
        task: String,
        /// A repo-relative file or directory this task may edit, or a layer slice such as
        /// `usecases/billing` or `adapters/secondary/postgres` (repeatable or comma-separated; at least one, unless
        /// --plan gives them). `--files` is the same flag
        #[arg(
            long,
            alias = "files",
            num_args = 1..,
            value_delimiter = ',',
            action = clap::ArgAction::Append,
            value_name = "PATH"
        )]
        lease: Vec<String>,
        /// Claim the task --task names in this workplan: its `files` become the leases (with any
        /// --lease added) and its `gate` the gate unless --gate is given (ADR-2612011643 §7)
        #[arg(long, value_name = "PLAN")]
        plan: Option<String>,
        /// The worktree the task works in
        #[arg(long, value_name = "DIR")]
        worktree: Option<String>,
        /// The command that must exit 0 for the task to count as done
        #[arg(long, value_name = "CMD")]
        gate: Option<String>,
        /// The agent label that is bound to this task: a session id, or the Claude Code agent_id
        #[arg(long)]
        owner: Option<String>,
        /// Check everything and write nothing
        #[arg(long)]
        dry_run: bool,
        /// Print JSON (the default when stdout is not a terminal)
        #[arg(long)]
        json: bool,
    },
    /// Close a task with its outcome and commit, and release its leases
    #[command(after_help = "\
Outcomes (ADR-2612011643 §5):
  passed  reruns the task's gate and records `passed (<n> passed)`. When .hexa/project.json sets \
test.remote, the gate goes through it for --commit, which must be pushed, and the counts are that \
run's; it never falls back to a run here. A gate that is one script and exits 0 counts as one test.
  done    closes a task registered with no gate: --commit is required and must be on the remote \
(`git ls-remote`); records `done (uncounted)`. Refused for a task that has a gate.
  failed, killed  close the task as failed.
Errors are JSON objects with code, message, hint, field, retryable.")]
    Report {
        /// The task id `register` printed
        #[arg(long, conflicts_with = "task")]
        id: Option<String>,
        /// The task's name, in place of --id: the one active task of that name
        #[arg(long)]
        task: Option<String>,
        #[arg(long, value_enum)]
        outcome: Outcome,
        /// The commit the task produced (required for `done`, and for `passed` under test.remote)
        #[arg(long, value_name = "SHA")]
        commit: Option<String>,
        /// Free text kept on the task
        #[arg(long)]
        note: Option<String>,
        /// Check everything and write nothing
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },
    /// The ledger: every task with its leases, status and run record
    List {
        /// Only tasks that still hold their leases (claimed or running)
        #[arg(long)]
        active: bool,
        #[arg(long)]
        json: bool,
    },
    /// Free a claimed task without an outcome (a harness that crashed before it could report);
    /// it is listed as `released`
    Release {
        /// The task id `register` printed
        #[arg(long, conflicts_with = "task")]
        id: Option<String>,
        /// The task's name, in place of --id: the one active task of that name
        #[arg(long)]
        task: Option<String>,
        /// Check everything and write nothing
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },
}

pub async fn run(action: AgentAction) -> anyhow::Result<()> {
    let cwd = std::env::current_dir()?;
    match action {
        AgentAction::Register {
            task,
            lease,
            plan,
            worktree,
            gate,
            owner,
            dry_run,
            json,
        } => {
            let json = want_json(json);
            let req = match plan.as_deref() {
                Some(p) => from_plan(p, task, lease, worktree, gate, owner),
                None => Ok(Register {
                    name: task,
                    leases: lease,
                    worktree,
                    gate,
                    owner,
                    note: None,
                }),
            };
            finish(req.and_then(|r| register(&cwd, &r, dry_run)), json)
        }
        AgentAction::Report {
            id,
            task,
            outcome,
            commit,
            note,
            dry_run,
            json,
        } => {
            let json = want_json(json);
            let r = resolve_task(&cwd, id.as_deref(), task.as_deref()).and_then(|id| {
                report(
                    &cwd,
                    &id,
                    outcome,
                    commit.as_deref(),
                    note.as_deref(),
                    dry_run,
                )
            });
            finish(r, json)
        }
        AgentAction::List { active, json } => {
            let json = want_json(json);
            finish(list(&cwd, active), json)
        }
        AgentAction::Release {
            id,
            task,
            dry_run,
            json,
        } => {
            let json = want_json(json);
            let r = resolve_task(&cwd, id.as_deref(), task.as_deref())
                .and_then(|id| release(&cwd, &id, dry_run));
            finish(r, json)
        }
    }
}

fn want_json(flag: bool) -> bool {
    flag || !std::io::stdout().is_terminal()
}

/// Print the result or the refusal; a refusal exits 1 with nothing else on stderr in JSON mode.
fn finish(r: Result<Value, LedgerError>, json: bool) -> anyhow::Result<()> {
    match r {
        Ok(v) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                print!("{}", render_text(&v));
            }
            Ok(())
        }
        Err(e) => {
            if json {
                let mut v = serde_json::to_value(&e)?;
                v["ok"] = json!(false);
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                eprintln!("\u{2717} {}\n  hint: {}", e.message, e.hint);
                eprintln!(
                    "  code: {}  field: {}  retryable: {}",
                    e.code,
                    e.field.as_deref().unwrap_or("-"),
                    e.retryable
                );
            }
            crate::commands::events::exit(1);
        }
    }
}

fn render_text(v: &Value) -> String {
    if let Some(tasks) = v.get("tasks").and_then(Value::as_array) {
        let mut s = format!("{} task(s), {} active\n", tasks.len(), v["count"]["active"]);
        for t in tasks {
            s += &format!(
                "  {}  {:<8}  {}  leases: {}\n",
                t["id"].as_str().unwrap_or("?"),
                t["status"].as_str().unwrap_or("?"),
                t["name"].as_str().unwrap_or("?"),
                t["leases"]
                    .as_array()
                    .map(|a| a
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", "))
                    .unwrap_or_default()
            );
        }
        return s;
    }
    let mut s = String::new();
    if v["dry_run"] == true {
        s += "dry run: nothing written\n";
    }
    s += &serde_json::to_string_pretty(v).unwrap_or_default();
    s + "\n"
}

pub struct Register {
    pub name: String,
    pub leases: Vec<String>,
    pub worktree: Option<String>,
    pub gate: Option<String>,
    pub owner: Option<String>,
    /// Kept on the task: for a workplan task, which plan it was claimed from.
    pub note: Option<String>,
}

/// What `register --plan` reads of a workplan task (ADR-2612011643 §7).
struct PlanTask {
    files: Vec<String>,
    gate: Option<String>,
    status: String,
}

/// The task `id` of the workplan at `plan`, read with the plan module's own
/// types; its `gate`, which they do not carry, from the same JSON.
fn plan_task(plan: &str, id: &str) -> Result<PlanTask, LedgerError> {
    let refuse = |code: &str, message: String, hint: &str, field: &str| {
        LedgerError::new(code, message, hint.into(), Some(field), false)
    };
    let path = crate::commands::plan::resolve_workplan_path(plan).map_err(|e| {
        refuse(
            "plan_not_found",
            format!("{e}"),
            "Pass the workplan's JSON file: --plan <path>; `hexa plan list` lists the plans.",
            "plan",
        )
    })?;
    let text = std::fs::read_to_string(&path).map_err(|e| {
        refuse(
            "plan_unreadable",
            format!("{}: {e}", path.display()),
            "Check that the plan file is readable, then register again.",
            "plan",
        )
    })?;
    let unreadable = |e: serde_json::Error| {
        refuse(
            "plan_unreadable",
            format!("{} is not a workplan: {e}", path.display()),
            "Fix the plan (`hexa plan lint <plan>` names what is wrong), then register again.",
            "plan",
        )
    };
    let raw: Value = serde_json::from_str(&text).map_err(unreadable)?;
    let wp: crate::commands::plan::Workplan =
        serde_json::from_value(raw.clone()).map_err(unreadable)?;
    let gate_in = |list: &Value| -> Option<String> {
        list.as_array()?
            .iter()
            .find(|t| t.get("id").and_then(Value::as_str) == Some(id))?
            .get("gate")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(str::to_string)
    };
    if !id.trim().is_empty() {
        for (i, phase) in wp.phases.iter().enumerate() {
            if let Some(t) = phase.tasks.iter().find(|t| t.id == id) {
                return Ok(PlanTask {
                    files: t.files.clone(),
                    gate: gate_in(&raw["phases"][i]["tasks"]),
                    status: t.status.clone(),
                });
            }
        }
        if let Some(s) = wp.steps.iter().find(|s| s.id == id) {
            return Ok(PlanTask {
                files: s.files.clone(),
                gate: gate_in(&raw["steps"]),
                status: s.status.clone(),
            });
        }
    }
    Err(refuse(
        "plan_task_not_found",
        format!("no task `{id}` in {}", path.display()),
        "Pass the id of one of the plan's tasks: --task <id>; `hexa plan ready <plan>` lists those that may start.",
        "task",
    ))
}

/// The registration that claims workplan task `task` (ADR-2612011643 §7):
/// named by its id, so `hexa plan ready` can say who holds a file; its files
/// are the leases, with any `--lease` added; its gate unless `--gate` is given.
fn from_plan(
    plan: &str,
    task: String,
    leases: Vec<String>,
    worktree: Option<String>,
    gate: Option<String>,
    owner: Option<String>,
) -> Result<Register, LedgerError> {
    let pt = plan_task(plan, &task)?;
    if matches!(
        pt.status.to_ascii_lowercase().as_str(),
        "done" | "completed" | "complete"
    ) {
        return Err(LedgerError::new(
            "plan_task_done",
            format!("task `{task}` of {plan} is already {}", pt.status),
            "Claim a task that may start: `hexa plan ready <plan>` lists them.".into(),
            Some("task"),
            false,
        ));
    }
    let mut all: Vec<String> = pt
        .files
        .into_iter()
        .filter(|f| !f.trim().is_empty())
        .collect();
    for l in leases {
        if !all.contains(&l) {
            all.push(l);
        }
    }
    if all.is_empty() {
        return Err(LedgerError::new(
            "lease_invalid",
            format!("task `{task}` of {plan} lists no files, so there is nothing to lease"),
            "Add the task's files to the plan, or pass them: --lease <path>.".into(),
            Some("lease"),
            false,
        ));
    }
    Ok(Register {
        note: Some(format!("plan {plan} task {task}")),
        name: task,
        leases: all,
        worktree,
        gate: gate.or(pt.gate),
        owner,
    })
}

/// The task id `--id` gives, or the one `--task <name>` names (ADR-2612011643 §5).
pub fn resolve_task(
    cwd: &Path,
    id: Option<&str>,
    name: Option<&str>,
) -> Result<String, LedgerError> {
    match (id, name) {
        (Some(id), _) => Ok(id.to_string()),
        (None, Some(name)) => match task_ledger::read(cwd)?.named(name) {
            Ok(Some(t)) => Ok(t.id.clone()),
            Ok(None) => Err(LedgerError::new(
                "task_not_found",
                format!("no task named `{name}` in the ledger"),
                "List the tasks with `hexa agent list`, or pass the id: --id <task id>.".into(),
                Some("task"),
                false,
            )),
            Err(ids) => Err(LedgerError::new(
                "task_ambiguous",
                format!(
                    "{} active tasks are named `{name}`: {}",
                    ids.len(),
                    ids.join(", ")
                ),
                "Pass the id of the one you mean: --id <task id>.".into(),
                Some("task"),
                false,
            )),
        },
        (None, None) => Err(LedgerError::new(
            "task_unspecified",
            "no task given".into(),
            "Pass the id `register` printed (--id <task id>) or the task's name (--task <name>); `hexa agent list` lists both."
                .into(),
            Some("id"),
            false,
        )),
    }
}

fn task_json(t: &Task) -> Value {
    let mut v = json!({
        "id": t.id, "name": t.name, "status": t.status, "owner": t.owner,
        "leases": t.leases, "frozen": t.frozen, "worktree": t.worktree, "gate": t.gate, "run": t.run,
        "outcome": t.outcome, "commit": t.commit, "note": t.note,
        "created": t.created, "updated": t.updated,
    });
    // A count only where a `passed` close earned one (ADR-2612011643 §5).
    if let Some(n) = t.tests_passed {
        v["tests_passed"] = json!(n);
    }
    v
}

/// Every check `register` makes, shared by the real call and `--dry-run`.
fn check_register(
    ledger: &Ledger,
    leases: &[String],
    sealed: &[String],
    arch: &Arch,
    frozen: &[String],
) -> Result<(), LedgerError> {
    for l in leases {
        if let Some(e) = never_leasable(l, sealed) {
            return Err(e);
        }
    }
    if let Some((held, want, holder)) = find_overlap(ledger, leases) {
        return Err(LedgerError::new(
            "lease_overlap",
            format!(
                "lease `{want}` overlaps `{held}`, held by task {} ({}, {})",
                holder.id, holder.name, holder.status
            ),
            format!(
                "Choose a path disjoint from `{held}`, or wait until task {} reports (`hexa agent report --id {}`) or is released (`hexa agent release --id {}`).",
                holder.id, holder.id, holder.id
            ),
            Some("lease"),
            true,
        ));
    }
    lease_layers::check_contracts(arch, ledger, leases, frozen)
}

pub fn register(cwd: &Path, req: &Register, dry_run: bool) -> Result<Value, LedgerError> {
    if req.name.trim().is_empty() {
        return Err(LedgerError::new(
            "name_invalid",
            "the task name is empty".into(),
            "Pass a short name: --task <name>.".into(),
            Some("task"),
            false,
        ));
    }
    if req.leases.is_empty() {
        return Err(LedgerError::new(
            "lease_invalid",
            "a task needs at least one lease".into(),
            "Pass the file or directory the task edits: --lease src/a/".into(),
            Some("lease"),
            false,
        ));
    }
    // Slices resolve against the task's worktree when it has one, else the caller's checkout.
    let arch_dir = req
        .worktree
        .as_deref()
        .map(PathBuf::from)
        .filter(|w| w.is_dir())
        .unwrap_or_else(|| cwd.to_path_buf());
    let arch = Arch::load(&arch_dir)?;
    let mut leases: Vec<String> = Vec::new();
    for l in &req.leases {
        for n in arch.resolve(&normalize_lease(l)?)? {
            if !leases.contains(&n) {
                leases.push(n);
            }
        }
    }
    let sealed = task_ledger::sealed(cwd);
    for l in &leases {
        if let Some(e) = never_leasable(l, &sealed) {
            return Err(e);
        }
    }
    let frozen = arch.frozen_for(&leases)?;
    let worktree = req.worktree.as_ref().map(|w| {
        task_ledger::canonical_lenient(&PathBuf::from(w))
            .display()
            .to_string()
    });

    if dry_run {
        let ledger = task_ledger::read(cwd)?;
        check_register(&ledger, &leases, &sealed, &arch, &frozen)?;
        return Ok(json!({
            "ok": true, "dry_run": true, "would_register": {
                "name": req.name, "leases": leases, "frozen": frozen, "owner": req.owner, "worktree": worktree, "gate": req.gate,
                "note": req.note,
            }
        }));
    }

    let id = task_ledger::new_task_id();
    let root = task_ledger::main_root(cwd);
    let task = task_ledger::update(cwd, |ledger| {
        check_register(ledger, &leases, &sealed, &arch, &frozen)?;
        let run =
            run_record::begin_for_task(&id, &req.name, req.gate.as_deref(), worktree.as_deref())
                .map_err(|e| {
                    LedgerError::new(
                        "record_unwritable",
                        format!("the run record could not be written: {e}"),
                        "Check that ~/.hexa/runs is writable (or HEXA_HOME), then register again."
                            .into(),
                        None,
                        true,
                    )
                })?;
        let now = task_ledger::now();
        let task = Task {
            id: id.clone(),
            name: req.name.clone(),
            owner: req.owner.clone(),
            worktree: worktree.clone(),
            gate: req.gate.clone(),
            leases: leases.clone(),
            frozen: frozen.clone(),
            status: TaskStatus::Claimed,
            run: Some(run),
            outcome: None,
            tests_passed: None,
            commit: None,
            note: req.note.clone(),
            created: now.clone(),
            updated: now,
        };
        ledger.tasks.push(task.clone());
        Ok(task)
    })?;
    let ignored = task_ledger::ensure_ignored(&root).unwrap_or(false);
    let mut out = task_json(&task);
    out["ok"] = json!(true);
    out["ledger"] = json!(task_ledger::ledger_path(cwd).display().to_string());
    out["git_ignored_by"] = json!(if ignored {
        Some(".hexa/.gitignore")
    } else {
        None
    });
    out["bind"] = json!({
        "env": format!("{}={}", task_ledger::ENV_TASK, task.id),
        "hint": format!(
            "Export HEXA_TASK={} in the session that does this work, or register with --owner <agent_id> so Claude Code's agent_id binds it. Then `hexa agent report --id {} --outcome {} --commit <sha>` when done.",
            task.id,
            task.id,
            if task.has_gate() { "passed" } else { "done" }
        ),
    });
    Ok(out)
}

fn not_found(id: &str) -> LedgerError {
    LedgerError::new(
        "task_not_found",
        format!("no task {id} in the ledger"),
        "List the ids with `hexa agent list`.".into(),
        Some("id"),
        false,
    )
}

fn not_active(t: &Task) -> LedgerError {
    LedgerError::new(
        "task_not_active",
        format!("task {} ({}) is already {}", t.id, t.name, t.status),
        "A task is reported or released once; register a new task for more work.".into(),
        Some("id"),
        false,
    )
}

fn valid_commit(c: &str) -> bool {
    (4..=64).contains(&c.len()) && c.chars().all(|x| x.is_ascii_hexdigit())
}

/// What closing a task does to the ledger entry; shared by `report`, `release` and the SubagentStop hook.
pub fn close_task(
    cwd: &Path,
    id: &str,
    status: TaskStatus,
    outcome: Option<&str>,
    tests_passed: Option<u64>,
    commit: Option<&str>,
    note: Option<&str>,
    dry_run: bool,
) -> Result<Value, LedgerError> {
    let apply = |ledger: &mut Ledger| -> Result<Task, LedgerError> {
        let t = ledger.get_mut(id).ok_or_else(|| not_found(id))?;
        if !t.status.is_active() {
            return Err(not_active(t));
        }
        t.status = status;
        t.outcome = outcome.map(str::to_string);
        if tests_passed.is_some() {
            t.tests_passed = tests_passed;
        }
        if commit.is_some() {
            t.commit = commit.map(str::to_string);
        }
        if note.is_some() {
            t.note = note.map(str::to_string);
        }
        t.updated = task_ledger::now();
        Ok(t.clone())
    };
    if dry_run {
        let mut ledger = task_ledger::read(cwd)?;
        let t = apply(&mut ledger)?;
        let mut v = task_json(&t);
        v["ok"] = json!(true);
        v["dry_run"] = json!(true);
        return Ok(v);
    }
    let t = task_ledger::update(cwd, apply)?;
    let mut v = task_json(&t);
    v["ok"] = json!(true);
    let mut warnings: Vec<String> = Vec::new();
    match &t.run {
        Some(run) => {
            // A released task's record says `released`, so `hexa status` never
            // lists it as abandoned (ADR-2612011643 §5).
            let run_outcome = run_record::task_run_outcome(outcome, status == TaskStatus::Released);
            if let Err(e) = run_record::close_task_run(run, run_outcome, commit) {
                warnings.push(format!(
                    "the ledger entry is closed but its run record was not: {e}"
                ));
            }
        }
        None => warnings.push("the task has no run record to close".into()),
    }
    v["warnings"] = json!(warnings);
    Ok(v)
}

pub fn report(
    cwd: &Path,
    id: &str,
    outcome: Outcome,
    commit: Option<&str>,
    note: Option<&str>,
    dry_run: bool,
) -> Result<Value, LedgerError> {
    if let Some(c) = commit {
        if !valid_commit(c) {
            return Err(LedgerError::new(
                "commit_invalid",
                format!("`{c}` is not a commit hash"),
                "Pass the hexadecimal hash of the commit: --commit $(git rev-parse --short HEAD)."
                    .into(),
                Some("commit"),
                false,
            ));
        }
    }
    let ledger = task_ledger::read(cwd)?;
    let t = ledger.get(id).ok_or_else(|| not_found(id))?;
    if !t.status.is_active() {
        return Err(not_active(t));
    }
    let (status, label, tests, evidence) = match outcome {
        Outcome::Passed => {
            let earned = earn_passed(cwd, t, commit)?;
            (
                TaskStatus::Done,
                outcome.as_str().to_string(),
                Some(earned.tests),
                Some(json!({ "tests": { "passed": earned.tests }, "ran": earned.ran })),
            )
        }
        Outcome::Done => {
            earn_done(cwd, t, commit)?;
            (
                TaskStatus::Done,
                Task::DONE_UNCOUNTED.to_string(),
                None,
                Some(json!({
                    "tests": Value::Null,
                    "ran": "nothing: the task has no gate, and its commit is on the remote",
                })),
            )
        }
        Outcome::Failed | Outcome::Killed => {
            (TaskStatus::Failed, outcome.as_str().to_string(), None, None)
        }
    };
    let mut v = close_task(cwd, id, status, Some(&label), tests, commit, note, dry_run)?;
    if let Some(e) = evidence {
        v["evidence"] = e;
    }
    Ok(v)
}

/// The checkout a task works in: its worktree when that exists, else the caller's.
fn task_dir(cwd: &Path, t: &Task) -> PathBuf {
    t.worktree
        .as_deref()
        .map(PathBuf::from)
        .filter(|w| w.is_dir())
        .unwrap_or_else(|| cwd.to_path_buf())
}

/// `git <args>` in `dir`: its trimmed stdout when it exits 0.
fn git_out(dir: &Path, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// The full id of commit `c` in `dir`, or the refusal naming it.
fn resolve_commit(dir: &Path, c: &str) -> Result<String, LedgerError> {
    git_out(dir, &["rev-parse", "--verify", "--quiet", &format!("{c}^{{commit}}")])
        .filter(|full| !full.is_empty())
        .ok_or_else(|| {
            LedgerError::new(
                "commit_not_found",
                format!("`{c}` is not a commit in {}", dir.display()),
                "Pass the commit the task produced: --commit $(git rev-parse --short HEAD), from its worktree."
                    .into(),
                Some("commit"),
                false,
            )
        })
}

/// Refuse a commit no remote holds (ADR-2612011643 §5, ADR-2611191120 §5):
/// the remote itself is asked (`git ls-remote`), and the commit must be one
/// of its refs' heads or an ancestor of one. A remote that cannot be read is
/// said, never counted as "not pushed" or as pushed.
fn ensure_on_remote(dir: &Path, given: &str, full: &str) -> Result<(), LedgerError> {
    let remotes: Vec<String> = git_out(dir, &["remote"])
        .map(|s| {
            s.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let not_pushed = |why: String| {
        LedgerError::new(
            "commit_not_pushed",
            why,
            format!("Push it (`git push`), then report again with --commit {given}."),
            Some("commit"),
            true,
        )
    };
    if remotes.is_empty() {
        return Err(not_pushed(format!(
            "`{given}` cannot be on the remote: this repository has no remote (`git remote add origin <url>`)"
        )));
    }
    let mut unreachable: Vec<String> = Vec::new();
    for r in &remotes {
        let Some(refs) = git_out(dir, &["ls-remote", r]) else {
            unreachable.push(r.clone());
            continue;
        };
        let mut heads: Vec<&str> = refs
            .lines()
            .filter_map(|l| l.split_whitespace().next())
            .collect();
        heads.sort_unstable();
        heads.dedup();
        if heads.contains(&full) {
            return Ok(());
        }
        let holds = heads.iter().any(|h| {
            std::process::Command::new("git")
                .args(["merge-base", "--is-ancestor", full, *h])
                .current_dir(dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        });
        if holds {
            return Ok(());
        }
    }
    if !unreachable.is_empty() {
        return Err(LedgerError::new(
            "remote_unreachable",
            format!(
                "`git ls-remote` could not read {}, so whether `{given}` is pushed is not known",
                unreachable.join(", ")
            ),
            "Check the network and the remote's URL (`git remote -v`), then report again.".into(),
            Some("commit"),
            true,
        ));
    }
    Err(not_pushed(format!(
        "`{given}` is on no branch or tag of {} (`git ls-remote`)",
        remotes.join(", ")
    )))
}

/// A `done` closes a task that has no gate, on a commit the remote holds
/// (ADR-2612011643 §5). A task with a gate closes when its gate passes.
fn earn_done(cwd: &Path, t: &Task, commit: Option<&str>) -> Result<(), LedgerError> {
    if t.has_gate() {
        return Err(LedgerError::new(
            "gate_present",
            format!(
                "task {} ({}) has a gate (`{}`), so `done` cannot close it: a task with a gate closes when its gate passes",
                t.id,
                t.name,
                t.gate.as_deref().unwrap_or_default()
            ),
            "Report --outcome passed --commit <sha>, which runs its gate; or --outcome failed.".into(),
            Some("outcome"),
            false,
        ));
    }
    let Some(c) = commit else {
        return Err(LedgerError::new(
            "commit_required",
            format!(
                "`done` closes task {} on a commit, and none was given",
                t.id
            ),
            "Commit and push the task's work, then pass it: --commit $(git rev-parse HEAD).".into(),
            Some("commit"),
            false,
        ));
    };
    let dir = task_dir(cwd, t);
    let full = resolve_commit(&dir, c)?;
    ensure_on_remote(&dir, c, &full)
}

/// What a passing gate showed: how many tests it counted, and where it ran.
struct Earned {
    tests: u64,
    ran: String,
}

/// A `passed` is earned, not stated: the commit resolves to a commit, and the
/// task's registered gate runs and passes by the one evidence reader — exit 0
/// and at least one test, never "running 0 tests"; a gate that is one script
/// and exits 0 counts as one (ADR-2611191120 §7). It recorded done on
/// `--commit deadbeef` with no check at all.
///
/// Under `test.remote` the gate goes through it for `--commit`, which the
/// remote must hold, and the counts are that run's; a runner failure is
/// refused and nothing runs here instead (ADR-2612011643 §5, ADR-2611191120
/// §5). Otherwise the gate reruns here, confined like every gate.
fn earn_passed(cwd: &Path, t: &Task, commit: Option<&str>) -> Result<Earned, LedgerError> {
    let dir = task_dir(cwd, t);
    let full = match commit {
        Some(c) => Some(resolve_commit(&dir, c)?),
        None => None,
    };
    let Some(gate) = t.gate.as_deref().filter(|g| !g.trim().is_empty()) else {
        return Err(LedgerError::new(
            "gate_missing",
            format!("task {} has no gate, so nothing can show it passed", t.id),
            "A task with no gate closes with --outcome done --commit <pushed sha>, as `done (uncounted)`; or register it with --gate '<command that must exit 0>'; or report --outcome failed.".into(),
            Some("outcome"),
            false,
        ));
    };
    let root = git_out(&dir, &["rev-parse", "--show-toplevel"])
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.clone());
    let cfg = hexa_exec::test_exec::test_config(&root).map_err(|e| {
        LedgerError::new(
            "test_config_invalid",
            e,
            "Fix the `test` section of .hexa/project.json (ADR-2611191120 §3), then report again."
                .into(),
            None,
            false,
        )
    })?;
    let (ok, text, ran) = match cfg.remote.as_deref() {
        Some(template) => {
            let (Some(c), Some(full)) = (commit, full.as_deref()) else {
                return Err(LedgerError::new(
                    "commit_required",
                    format!(
                        "task {}: test.remote is set, so the gate runs on the remote runner for a commit, and none was given",
                        t.id
                    ),
                    "Commit and push the task's work, then pass it: --commit $(git rev-parse HEAD)."
                        .into(),
                    Some("commit"),
                    false,
                ));
            };
            ensure_on_remote(&dir, c, full)?;
            let (ok, text) = run_remote_gate(&root, template, full, gate).map_err(|e| {
                LedgerError::new(
                    "runner_failed",
                    format!("task {}: {e}", t.id),
                    "Nothing ran here instead, and nothing is recorded. Check the remote runner (test.remote in .hexa/project.json), then report again."
                        .into(),
                    Some("outcome"),
                    true,
                )
            })?;
            (
                ok,
                text,
                format!("on the remote runner (test.remote) for {full}"),
            )
        }
        None => {
            // Confined, like every gate (ADR-2611291346).
            let (ok, text) = hexa_exec::confine::run_blocking(gate, &dir);
            (ok, text, format!("here, in {}", dir.display()))
        }
    };
    let verdict = read_gate_evidence(gate, ok, &text, false);
    if let Evidence::Passed { tests } = verdict {
        return Ok(Earned { tests, ran });
    }
    let why = hexa_exec::direct_exec::evidence_failure(gate, &verdict, "");
    let tail: Vec<&str> = text
        .lines()
        .rev()
        .take(15)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Err(LedgerError::new(
        "gate_failed",
        format!("task {}: {}", t.id, why.trim_end_matches(|c: char| c == ':' || c.is_whitespace() || c == '.').trim_end_matches(". Output")),
        format!("The gate ran {ran} and did not pass; fix it, or report --outcome failed. Its output ended:\n{}", tail.join("\n")),
        Some("outcome"),
        false,
    ))
}

/// Send `gate` for `commit` through the project's `test.remote` template, from `root`, with the
/// runner every remote run uses (`hexa_exec::test_exec::run_remote_gate`, ADR-2611191120 §3–§5).
/// `Err` is a runner failure, never a result. `report` is synchronous, so the run gets a runtime
/// of its own on a scoped thread.
fn run_remote_gate(
    root: &Path,
    template: &str,
    commit: &str,
    gate: &str,
) -> Result<(bool, String), String> {
    std::thread::scope(|s| {
        s.spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| format!("runner failure: no runtime for the remote run: {e}"))?
                .block_on(hexa_exec::test_exec::run_remote_gate(
                    root, template, commit, gate,
                ))
        })
        .join()
        .unwrap_or_else(|_| Err("runner failure: the remote run panicked".into()))
    })
}

pub fn release(cwd: &Path, id: &str, dry_run: bool) -> Result<Value, LedgerError> {
    close_task(
        cwd,
        id,
        TaskStatus::Released,
        None,
        None,
        None,
        None,
        dry_run,
    )
}

pub fn list(cwd: &Path, active_only: bool) -> Result<Value, LedgerError> {
    let ledger = task_ledger::read(cwd)?;
    let tasks: Vec<Value> = ledger
        .tasks
        .iter()
        .filter(|t| !active_only || t.status.is_active())
        .map(task_json)
        .collect();
    Ok(json!({
        "ok": true,
        "ledger": task_ledger::ledger_path(cwd).display().to_string(),
        "tasks": tasks,
        "count": { "tasks": ledger.tasks.len(), "active": ledger.active().count() },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        assert!(std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(d.path())
            .status()
            .unwrap()
            .success());
        d
    }

    fn req(name: &str, leases: &[&str]) -> Register {
        Register {
            name: name.into(),
            leases: leases.iter().map(|s| s.to_string()).collect(),
            worktree: None,
            gate: None,
            owner: None,
            note: None,
        }
    }

    // `register` writes a run record under the state dir; a test must not touch the real one.
    // The scope is shared with every other test that reads HEXA_HOME (`run_record::with_env_home`).
    fn with_home<T>(f: impl FnOnce() -> T) -> T {
        let home = tempfile::tempdir().unwrap();
        crate::commands::run_record::with_env_home(Some(home.path()), f)
    }

    #[test]
    fn two_disjoint_tasks_register_and_a_third_overlapping_one_is_refused_with_the_four_fields() {
        let d = repo();
        with_home(|| {
            let a = register(d.path(), &req("one", &["src/a/"]), false).unwrap();
            let b = register(d.path(), &req("two", &["src/b/"]), false).unwrap();
            assert_ne!(a["id"], b["id"]);
            let e = register(d.path(), &req("three", &["src/a/x.rs"]), false).unwrap_err();
            let v = serde_json::to_value(&e).unwrap();
            assert_eq!(v["code"], "lease_overlap");
            assert_eq!(v["field"], "lease");
            assert_eq!(v["retryable"], true);
            assert!(
                v["hint"]
                    .as_str()
                    .unwrap()
                    .contains(a["id"].as_str().unwrap()),
                "the hint names the holder: {v}"
            );
            assert_eq!(
                list(d.path(), false).unwrap()["count"]["active"],
                2,
                "the refused task was not recorded"
            );
        });
    }

    #[test]
    fn a_dry_run_checks_but_writes_nothing() {
        let d = repo();
        with_home(|| {
            let v = register(d.path(), &req("one", &["src/a"]), true).unwrap();
            assert_eq!(v["dry_run"], true);
            assert!(
                !task_ledger::ledger_path(d.path()).exists(),
                "no ledger written"
            );
            register(d.path(), &req("one", &["src/a"]), false).unwrap();
            let e = register(d.path(), &req("again", &["src/a"]), true).unwrap_err();
            assert_eq!(
                e.code, "lease_overlap",
                "a dry run refuses what the real call would"
            );
        });
    }

    /// A commit in `d`, so `passed` has something to resolve.
    fn commit(d: &Path) -> String {
        let git = |args: &[&str]| {
            let o = std::process::Command::new("git")
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@x",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .current_dir(d)
                .output()
                .unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        };
        git(&["commit", "-q", "--allow-empty", "-m", "work"]);
        git(&["rev-parse", "--short", "HEAD"])
    }

    const GREEN_GATE: &str = "echo 'test result: ok. 1 passed; 0 failed; 0 ignored'";

    #[test]
    fn report_closes_the_task_and_its_run_record_and_frees_the_lease() {
        let d = repo();
        let sha = commit(d.path());
        with_home(|| {
            let mut with_gate = req("one", &["src/a"]);
            with_gate.gate = Some(GREEN_GATE.into());
            let a = register(d.path(), &with_gate, false).unwrap();
            let id = a["id"].as_str().unwrap();
            let run = a["run"].as_str().unwrap().to_string();
            let r = report(d.path(), id, Outcome::Passed, Some(&sha), None, false).unwrap();
            assert_eq!(
                (
                    r["status"].as_str(),
                    r["outcome"].as_str(),
                    r["commit"].as_str()
                ),
                (Some("done"), Some("passed"), Some(sha.as_str()))
            );
            assert_eq!(r["evidence"]["tests"]["passed"], 1, "{r}");
            assert_eq!(r["warnings"].as_array().unwrap().len(), 0, "{r}");
            let rec: Value = serde_json::from_str(
                &std::fs::read_to_string(run_record::runs_dir().join(format!("{run}.json")))
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(
                (rec["outcome"].as_str(), rec["commit"].as_str()),
                (Some("passed"), Some(sha.as_str()))
            );
            assert!(rec["ended"].is_string() && rec["task"] == id);
            register(d.path(), &req("reuse", &["src/a"]), false).expect("the lease is free again");
            assert_eq!(
                report(d.path(), id, Outcome::Passed, None, None, false)
                    .unwrap_err()
                    .code,
                "task_not_active"
            );
        });
    }

    #[test]
    fn report_refuses_a_missing_task_and_a_bad_commit_naming_the_field() {
        let d = repo();
        with_home(|| {
            let e = report(d.path(), "nope", Outcome::Failed, None, None, false).unwrap_err();
            assert_eq!(
                (e.code.as_str(), e.field.as_deref()),
                ("task_not_found", Some("id"))
            );
            let a = register(d.path(), &req("one", &["src/a"]), false).unwrap();
            let e = report(
                d.path(),
                a["id"].as_str().unwrap(),
                Outcome::Passed,
                Some("not-a-sha"),
                None,
                false,
            )
            .unwrap_err();
            assert_eq!(
                (e.code.as_str(), e.field.as_deref()),
                ("commit_invalid", Some("commit"))
            );
        });
    }

    #[test]
    fn passed_is_refused_for_an_unknown_commit_a_failing_or_vacuous_gate_or_no_gate() {
        let d = repo();
        let sha = commit(d.path());
        with_home(|| {
            let task = |gate: Option<&str>| {
                let mut r = req("one", &["src/a"]);
                r.gate = gate.map(str::to_string);
                register(d.path(), &r, false).unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_string()
            };
            let id = task(Some(GREEN_GATE));
            let e = report(
                d.path(),
                &id,
                Outcome::Passed,
                Some("deadbeef"),
                None,
                false,
            )
            .unwrap_err();
            assert_eq!(
                (e.code.as_str(), e.field.as_deref()),
                ("commit_not_found", Some("commit"))
            );
            release(d.path(), &id, false).unwrap();
            for (gate, code) in [
                (Some("false"), "gate_failed"),
                (
                    Some("echo 'test result: ok. 0 passed; 0 failed; 0 ignored'"),
                    "gate_failed",
                ),
                (None, "gate_missing"),
            ] {
                let id = task(gate);
                let e =
                    report(d.path(), &id, Outcome::Passed, Some(&sha), None, false).unwrap_err();
                assert_eq!(e.code, code, "{gate:?}: {}", e.message);
                assert_eq!(
                    list(d.path(), true).unwrap()["count"]["active"],
                    1,
                    "the refused task stays open"
                );
                release(d.path(), &id, false).unwrap();
            }
        });
    }

    #[test]
    fn a_failed_or_killed_report_is_a_failed_task_and_release_leaves_no_outcome() {
        let d = repo();
        with_home(|| {
            let a = register(d.path(), &req("one", &["src/a"]), false).unwrap();
            let b = register(d.path(), &req("two", &["src/b"]), false).unwrap();
            let r = report(
                d.path(),
                a["id"].as_str().unwrap(),
                Outcome::Killed,
                None,
                None,
                false,
            )
            .unwrap();
            assert_eq!(
                (r["status"].as_str(), r["outcome"].as_str()),
                (Some("failed"), Some("killed"))
            );
            let r = release(d.path(), b["id"].as_str().unwrap(), false).unwrap();
            assert_eq!(
                (r["status"].as_str(), r["outcome"].is_null()),
                (Some("released"), true)
            );
        });
    }

    #[test]
    fn sealed_paths_and_credentials_are_refused_before_the_ledger_is_read() {
        let d = repo();
        std::fs::create_dir_all(d.path().join("docs/specs")).unwrap();
        std::fs::write(
            d.path().join("docs/specs/S.json"),
            r#"{"sealed":{"tests/s.rs":"00"}}"#,
        )
        .unwrap();
        // A seal counts as HEAD has it (main's `seals`: an agent cannot loosen one by editing the
        // spec record in its working tree), so the spec must be committed.
        for args in [
            &["add", "-A"][..],
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "commit",
                "-qm",
                "seal",
            ][..],
        ] {
            assert!(std::process::Command::new("git")
                .args(args)
                .current_dir(d.path())
                .status()
                .unwrap()
                .success());
        }
        with_home(|| {
            for l in ["tests/s.rs", ".runner", "a/.env"] {
                assert_eq!(
                    register(d.path(), &req("x", &[l]), false).unwrap_err().code,
                    "lease_not_allowed",
                    "{l}"
                );
            }
            assert_eq!(
                register(d.path(), &req("x", &[]), false).unwrap_err().code,
                "lease_invalid"
            );
        });
    }

    /// `git <args>` in `d`, asserting it succeeds.
    fn git_in(d: &Path, args: &[&str]) {
        let o = std::process::Command::new("git")
            .args(args)
            .current_dir(d)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }

    fn record_of(run: &str) -> Value {
        serde_json::from_str(
            &std::fs::read_to_string(run_record::runs_dir().join(format!("{run}.json"))).unwrap(),
        )
        .unwrap()
    }

    /// ADR-2612011643 §5: `done` closes a gateless task on a commit the remote
    /// holds, as `done (uncounted)`, and is refused for a gated task, with no
    /// commit, and for a commit the remote does not hold.
    #[test]
    fn done_closes_a_gateless_task_only_on_a_pushed_commit_and_never_a_gated_one() {
        let d = repo();
        let remote = tempfile::tempdir().unwrap();
        git_in(remote.path(), &["init", "--bare", "-q"]);
        git_in(
            d.path(),
            &["remote", "add", "origin", remote.path().to_str().unwrap()],
        );
        let sha = commit(d.path());
        with_home(|| {
            let docs = register(d.path(), &req("docs", &["docs"]), false).unwrap();
            let id = docs["id"].as_str().unwrap().to_string();
            let e = report(d.path(), &id, Outcome::Done, None, None, false).unwrap_err();
            assert_eq!(
                (e.code.as_str(), e.field.as_deref()),
                ("commit_required", Some("commit"))
            );
            let e = report(d.path(), &id, Outcome::Done, Some(&sha), None, false).unwrap_err();
            assert_eq!(
                (e.code.as_str(), e.field.as_deref(), e.retryable),
                ("commit_not_pushed", Some("commit"), true),
                "{}",
                e.message
            );
            assert_eq!(
                list(d.path(), true).unwrap()["count"]["active"],
                1,
                "the refused task stays open"
            );

            git_in(d.path(), &["push", "-q", "origin", "HEAD:refs/heads/main"]);
            let r = report(d.path(), &id, Outcome::Done, Some(&sha), None, false).unwrap();
            assert_eq!(
                (r["status"].as_str(), r["outcome"].as_str()),
                (Some("done"), Some("done (uncounted)"))
            );
            let rec = record_of(docs["run"].as_str().unwrap());
            assert_eq!(rec["outcome"], "done (uncounted)");

            let mut gated = req("gated", &["src/a"]);
            gated.gate = Some(GREEN_GATE.into());
            let g = register(d.path(), &gated, false).unwrap();
            let e = report(
                d.path(),
                g["id"].as_str().unwrap(),
                Outcome::Done,
                Some(&sha),
                None,
                false,
            )
            .unwrap_err();
            assert_eq!(
                (e.code.as_str(), e.field.as_deref()),
                ("gate_present", Some("outcome"))
            );
            assert_eq!(
                list(d.path(), true).unwrap()["count"]["active"],
                1,
                "the gated task stays open"
            );
        });
    }

    /// ADR-2612011643 §5: a released task's run record says `released`, never `abandoned`.
    #[test]
    fn a_released_task_and_its_run_record_say_released() {
        let d = repo();
        with_home(|| {
            let a = register(d.path(), &req("one", &["src/a"]), false).unwrap();
            let r = release(d.path(), a["id"].as_str().unwrap(), false).unwrap();
            assert_eq!(r["status"], "released");
            assert_eq!(r["warnings"].as_array().unwrap().len(), 0, "{r}");
            let rec = record_of(a["run"].as_str().unwrap());
            assert_eq!(rec["outcome"], "released", "{rec}");
            assert!(rec["ended"].is_string());
        });
    }

    /// ADR-2611191120 §7: a gate that is one script and exits 0 counts as one passed test.
    #[test]
    fn a_one_script_gate_that_exits_0_passes_as_one_test() {
        let d = repo();
        std::fs::create_dir_all(d.path().join("scripts")).unwrap();
        let script = d.path().join("scripts/gate-one.sh");
        std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let sha = commit(d.path());
        with_home(|| {
            let mut r = req("one", &["src/a"]);
            r.gate = Some("scripts/gate-one.sh".into());
            let id = register(d.path(), &r, false).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string();
            let v = report(d.path(), &id, Outcome::Passed, Some(&sha), None, false).unwrap();
            assert_eq!(v["outcome"], "passed", "{v}");
            assert_eq!(v["tests_passed"], 1, "{v}");
        });
    }

    #[test]
    fn a_task_is_named_by_its_id_or_its_name_and_nothing_else() {
        let d = repo();
        with_home(|| {
            let a = register(d.path(), &req("one", &["src/a"]), false).unwrap();
            let id = a["id"].as_str().unwrap();
            assert_eq!(resolve_task(d.path(), None, Some("one")).unwrap(), id);
            assert_eq!(resolve_task(d.path(), Some("x"), None).unwrap(), "x");
            let e = resolve_task(d.path(), None, Some("two")).unwrap_err();
            assert_eq!(
                (e.code.as_str(), e.field.as_deref()),
                ("task_not_found", Some("task"))
            );
            let e = resolve_task(d.path(), None, None).unwrap_err();
            assert_eq!(
                (e.code.as_str(), e.field.as_deref()),
                ("task_unspecified", Some("id"))
            );
        });
    }

    /// ADR-2612011643 §7: `register --plan` claims a workplan task, named by
    /// its id, its files as the leases and its gate as the gate.
    #[test]
    fn a_plan_task_is_claimed_with_its_files_and_gate() {
        let d = repo();
        let plan = d.path().join("work.json");
        std::fs::write(
            &plan,
            serde_json::to_string_pretty(&json!({
                "name": "work",
                "phases": [{ "id": "P1", "name": "Phase 1", "tasks": [
                    { "id": "T1", "name": "one", "files": ["src/t1.rs"], "gate": "scripts/gate-t1.sh", "status": "done" },
                    { "id": "T2", "name": "two", "files": ["src/a.rs"], "gate": "scripts/gate-t2.sh", "status": "todo" },
                ]}]
            }))
            .unwrap(),
        )
        .unwrap();
        let p = plan.to_str().unwrap();
        let r = from_plan(p, "T2".into(), vec!["src/a.rs".into()], None, None, None).unwrap();
        assert_eq!(
            (r.name.as_str(), r.leases.clone(), r.gate.as_deref()),
            (
                "T2",
                vec!["src/a.rs".to_string()],
                Some("scripts/gate-t2.sh")
            )
        );
        assert!(r.note.as_deref().is_some_and(|n| n.contains("T2")));
        let r = from_plan(
            p,
            "T2".into(),
            vec![],
            None,
            Some("cargo test".into()),
            None,
        )
        .unwrap();
        assert_eq!(
            r.gate.as_deref(),
            Some("cargo test"),
            "--gate wins over the plan's"
        );
        for (task, code, field) in [
            ("T1", "plan_task_done", "task"),
            ("T9", "plan_task_not_found", "task"),
        ] {
            let e = from_plan(p, task.into(), vec![], None, None, None)
                .err()
                .unwrap();
            assert_eq!(
                (e.code.as_str(), e.field.as_deref()),
                (code, Some(field)),
                "{task}"
            );
        }
        let e = from_plan("nope/missing.json", "T2".into(), vec![], None, None, None)
            .err()
            .unwrap();
        assert_eq!(
            (e.code.as_str(), e.field.as_deref()),
            ("plan_not_found", Some("plan"))
        );
        with_home(|| {
            let r = from_plan(p, "T2".into(), vec![], None, None, None).unwrap();
            let v = register(d.path(), &r, false).unwrap();
            assert_eq!(
                (v["name"].as_str(), v["leases"][0].as_str()),
                (Some("T2"), Some("src/a.rs"))
            );
        });
    }
}
