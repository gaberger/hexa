//! `hexa plan ready <plan>` — which tasks may start now (ADR-2612011643 §7).
//!
//! hexa states the pool; a runner decides what to start. A task is ready when
//! it is `todo`, every dep is `done`, its ADR is accepted, its ADR's spec (if
//! there is one) is accepted, and none of its files is leased by a claimed or
//! running task in the repository's task ledger (`.hexa/tasks.json`, found
//! through `git rev-parse --git-common-dir`). Every other `todo` task is held,
//! with each reason: `deps`, `leased-by <task>`, `adr-not-accepted`,
//! `spec-not-accepted`. The order is the plan's: phase, then task.
//!
//! It reads the plan, the ADRs, the specs and the ledger, and writes nothing.
//! A runner claims a ready task with `hexa agent register`, whose leases take
//! it out of the pool.

use std::collections::HashMap;
use std::path::Path;

use hexa_core::ports::ledger::{overlaps, Ledger, Task};
use serde_json::{json, Value};

use super::add::{
    canonical_file, find_adr, plan_path, plan_tasks, project_root, read_plan, spec_state,
    PlanError, PlanTaskRef, SpecState,
};
use crate::commands::task_ledger;

/// A task the plan has not started: `todo`, or the older `pending` and an
/// unset status.
fn is_todo(status: &str) -> bool {
    matches!(status, "todo" | "pending" | "")
}

fn is_done(status: &str) -> bool {
    matches!(status, "done" | "completed")
}

/// How a held task names the ledger task holding its file: the task's name
/// when it is one word (a plan task id registered with `--task`), else its
/// ledger id.
fn holder_label(t: &Task) -> String {
    let name = t.name.trim();
    if !name.is_empty() && !name.contains(char::is_whitespace) {
        name.to_string()
    } else {
        t.id.clone()
    }
}

/// The ledger tasks, claimed or running, whose leases cover or sit inside one
/// of `files`, each once, in ledger order.
fn holders(ledger: &Ledger, files: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in ledger.active() {
        let holds = t
            .leases
            .iter()
            .any(|l| files.iter().any(|f| overlaps(l, f)));
        if holds {
            let label = holder_label(t);
            if !out.contains(&label) {
                out.push(label);
            }
        }
    }
    out
}

/// Whether an ADR is accepted, and its spec's state, read once per ADR.
struct AdrCache<'a> {
    root: &'a Path,
    seen: HashMap<String, (bool, SpecState)>,
}

impl AdrCache<'_> {
    fn get(&mut self, id: &str) -> (bool, SpecState) {
        if let Some(v) = self.seen.get(id) {
            return *v;
        }
        let accepted = find_adr(self.root, id).is_some_and(|a| a.accepted());
        let spec = spec_state(self.root, id);
        self.seen.insert(id.to_string(), (accepted, spec));
        (accepted, spec)
    }
}

/// The reasons a `todo` task is held back; empty when it is ready.
fn reasons_for(
    t: &PlanTaskRef<'_>,
    plan_adr: Option<&str>,
    status_of: &HashMap<String, String>,
    adrs: &mut AdrCache<'_>,
    ledger: &Ledger,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut reasons: Vec<String> = Vec::new();
    let unmet: Vec<String> = t
        .deps()
        .into_iter()
        .filter(|d| status_of.get(d).is_none_or(|s| !is_done(s)))
        .collect();
    if !unmet.is_empty() {
        reasons.push("deps".to_string());
    }
    let adr = t.adr().or_else(|| plan_adr.map(str::to_string));
    if let Some(adr) = adr.as_deref() {
        let (accepted, spec) = adrs.get(adr);
        if !accepted {
            reasons.push("adr-not-accepted".to_string());
        }
        if spec == SpecState::NotAccepted {
            reasons.push("spec-not-accepted".to_string());
        }
    }
    let files: Vec<String> = t.files().iter().map(|f| canonical_file(f)).collect();
    let held_by = holders(ledger, &files);
    for h in &held_by {
        reasons.push(format!("leased-by {h}"));
    }
    (reasons, unmet, held_by)
}

/// `hexa plan ready`: the pool and the reason for every task held back.
pub(super) fn ready(cwd: &Path, plan_arg: &str) -> Result<Value, PlanError> {
    let root = project_root(cwd);
    let path = plan_path(cwd, plan_arg);
    let plan = read_plan(&path)?;
    let ledger = task_ledger::read(cwd).map_err(|e| PlanError {
        code: e.code,
        message: e.message,
        hint: e.hint,
        field: e.field,
        retryable: e.retryable,
    })?;
    let plan_adr = plan
        .get("adr")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let tasks = plan_tasks(&plan);
    let status_of: HashMap<String, String> = tasks
        .iter()
        .map(|t| (t.id(), t.status()))
        .filter(|(id, _)| !id.is_empty())
        .collect();
    let mut adrs = AdrCache {
        root: &root,
        seen: HashMap::new(),
    };

    let mut ready: Vec<Value> = Vec::new();
    let mut held: Vec<Value> = Vec::new();
    for t in tasks.iter().filter(|t| is_todo(&t.status())) {
        let id = t.id();
        if id.is_empty() {
            continue;
        }
        let (reasons, unmet, held_by) = reasons_for(t, plan_adr, &status_of, &mut adrs, &ledger);
        let adr = t.adr().or_else(|| plan_adr.map(str::to_string));
        if reasons.is_empty() {
            ready.push(json!({
                "id": id,
                "phase": t.phase,
                "name": t.name(),
                "adr": adr,
                "files": t.files(),
                "deps": t.deps(),
                "gate": t.gate(),
            }));
        } else {
            held.push(json!({
                "id": id,
                "phase": t.phase,
                "name": t.name(),
                "adr": adr,
                "reasons": reasons,
                "unmet_deps": unmet,
                "leased_by": held_by,
            }));
        }
    }

    let next = ready.first().map(|t| {
        let files: Vec<&str> = t["files"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        format!(
            "hexa agent register --plan {plan_arg} --task {} --files {}",
            t["id"].as_str().unwrap_or(""),
            files.join(",")
        )
    });
    Ok(json!({
        "ok": true,
        "plan": plan_arg,
        "count": { "ready": ready.len(), "held": held.len() },
        "ready": ready,
        "held": held,
        "next": next,
    }))
}

pub(super) fn render_ready(v: &Value) -> String {
    let list = |key: &str| v[key].as_array().cloned().unwrap_or_default();
    let ready = list("ready");
    let held = list("held");
    let mut s = format!(
        "{}: {} ready, {} held\n",
        v["plan"].as_str().unwrap_or("?"),
        ready.len(),
        held.len()
    );
    for t in &ready {
        s += &format!(
            "  ready  {:<10} {:<6} {}\n",
            t["id"].as_str().unwrap_or("?"),
            t["phase"].as_str().unwrap_or(""),
            t["name"].as_str().unwrap_or("")
        );
    }
    for t in &held {
        let reasons: Vec<&str> = t["reasons"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        s += &format!(
            "  held   {:<10} {:<6} {}  ({})\n",
            t["id"].as_str().unwrap_or("?"),
            t["phase"].as_str().unwrap_or(""),
            t["name"].as_str().unwrap_or(""),
            reasons.join(", ")
        );
    }
    if let Some(next) = v["next"].as_str() {
        s += &format!("  next: {next}\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexa_core::ports::ledger::TaskStatus;

    /// Built from JSON, as the ledger file is read, so a field the ledger
    /// gains with a default does not break this test.
    fn ledger_task(name: &str, lease: &str, status: TaskStatus) -> Task {
        serde_json::from_value(json!({
            "id": format!("task-{name}"),
            "name": name,
            "owner": null,
            "worktree": null,
            "gate": null,
            "leases": [lease],
            "status": status,
            "run": null,
            "created": "",
            "updated": "",
        }))
        .expect("a ledger task")
    }

    #[test]
    fn only_active_tasks_hold_a_file_and_a_directory_lease_covers_it() {
        let ledger = Ledger {
            tasks: vec![
                ledger_task("R", "src/d.rs", TaskStatus::Claimed),
                ledger_task("old", "src/a.rs", TaskStatus::Done),
                ledger_task("dir", "src/x", TaskStatus::Running),
            ],
            ..Ledger::default()
        };
        assert_eq!(holders(&ledger, &["src/d.rs".into()]), vec!["R"]);
        assert!(holders(&ledger, &["src/a.rs".into()]).is_empty());
        assert_eq!(holders(&ledger, &["src/x/y.rs".into()]), vec!["dir"]);
    }

    #[test]
    fn a_ledger_name_with_spaces_is_named_by_its_id() {
        let t = ledger_task("two words", "src/a.rs", TaskStatus::Claimed);
        assert_eq!(holder_label(&t), "task-two words");
        let t = ledger_task("R", "src/a.rs", TaskStatus::Claimed);
        assert_eq!(holder_label(&t), "R");
    }
}
