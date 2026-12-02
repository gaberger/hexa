//! `hexa describe`: what the verbs a runner drives the work with take, write and answer, as JSON
//! (ADR-2612011643 decision 8, after ADR-2611051850 §7). A runner reads this instead of keeping its
//! own copy of hexa's rules. Each entry names the verb, its usage, whether it writes, whether it
//! has a dry run, its output shape and its error codes.

use serde_json::{json, Value};

/// Every described verb, in the order a runner meets them.
pub fn entries() -> Value {
    let mut verbs: Vec<Value> = vec![
        json!({
            "verb": "spec check",
            "usage": "hexa spec check [ADR] [--json]",
            "does": "Checks that every behaviour decision has an example and a negative scenario. A decision whose bold lead ends with (process) or (constraint) is listed as prose and needs none.",
            "writes": false,
            "dry_run": false,
            "output": "JSON when stdout is not a terminal: {ok, adrs: [{adr, ok, behaviour, uncovered, needs, prose, findings, scenarios}], covered, failed, legacy}",
            "adr": "ADR-2612011643"
        }),
        json!({
            "verb": "spec drop",
            "usage": "hexa spec drop <ADR> <scenario> --reason <text> [--dry-run]",
            "does": "Removes a scenario from an unaccepted draft and records why in the spec. Refused on an accepted spec, which changes only through its ADR.",
            "writes": true,
            "dry_run": true,
            "errors": {
                "shape": ["code", "message", "hint", "field", "retryable"],
                "codes": ["reason_missing", "adr_unknown", "spec_missing", "spec_unreadable", "spec_accepted", "scenario_unknown"]
            },
            "adr": "ADR-2612011643"
        }),
        json!({
            "verb": "spec accept",
            "usage": "hexa spec accept <ADR> [--by <person>]",
            "does": "Records that a person accepted the spec: by (--by, else HEXA_PERSON, else git config hexa.person), recorded_by (git user.name) and via (claude-code, terminal or other).",
            "writes": true,
            "dry_run": false,
            "errors": {
                "shape": ["code", "message", "hint", "field", "retryable"],
                "codes": ["person_unknown"]
            },
            "adr": "ADR-2612011643"
        }),
        json!({
            "verb": "adr accept",
            "usage": "hexa adr accept <ADR> --rationale <why>",
            "does": "Sets the ADR to Accepted and records the reason with the person and the channel.",
            "writes": true,
            "dry_run": false,
            "errors": {
                "shape": ["code", "message", "hint", "field", "retryable"],
                "codes": ["person_unknown"]
            },
            "adr": "ADR-2612011643"
        }),
        json!({
            "verb": "agent register",
            "usage": "hexa agent register --task <name> --lease <path>... | --files <paths> | --plan <plan.json> --task <task-id> [--gate <cmd>] [--worktree <dir>] [--owner <label>] [--dry-run]",
            "does": "Claims a task and the paths it may edit. With --plan, claims a workplan task: its leases are the task's files, which takes it out of `hexa plan ready`.",
            "writes": true,
            "dry_run": true,
            "adr": "ADR-2611051850, ADR-2612011643"
        }),
        json!({
            "verb": "agent report",
            "usage": "hexa agent report (--id <id> | --task <name>) --outcome passed|failed|killed|done [--commit <sha>] [--note <text>]",
            "does": "Closes a task with the evidence it has. passed needs the gate: through test.remote for a pushed --commit when the project sets it (never falling back to a local run), else rerun locally; a one-script gate that exits 0 counts as one passed test. done is for a task with no gate and needs a pushed --commit; it records `done (uncounted)`.",
            "outcomes": ["passed", "failed", "killed", "done"],
            "writes": true,
            "dry_run": true,
            "errors": {
                "shape": ["code", "message", "hint", "field", "retryable"],
                "codes": ["gate_present", "commit_required", "commit_not_pushed", "remote_unreachable", "runner_failed", "gate_missing"]
            },
            "adr": "ADR-2612011643"
        }),
        json!({
            "verb": "agent release",
            "usage": "hexa agent release (--id <id> | --task <name>)",
            "does": "Frees a task's leases with no outcome. `hexa status` lists it as released, never abandoned.",
            "writes": true,
            "dry_run": true,
            "adr": "ADR-2612011643"
        }),
        json!({
            "verb": "memory store",
            "usage": "hexa memory store <key> <value>",
            "does": "Stores a lesson in the session's work checkout: the worktree its loop is in, else the checkout the command ran in; warns when that is the main checkout on the default branch.",
            "writes": true,
            "dry_run": false,
            "adr": "ADR-2612011643"
        }),
        json!({
            "verb": "status",
            "usage": "hexa status [--json]",
            "does": "Lists every recorded loop in the repository (session, worktree, ADR, stage, gate, checklist, age, alive). next is this session's loop's step wherever its worktree is; another session's loop is offered only when this session has none, labelled with its session, worktree and age.",
            "writes": false,
            "dry_run": false,
            "adr": "ADR-2612011643"
        }),
    ];
    if let Value::Array(plan) = super::plan::describe() {
        verbs.extend(plan);
    }
    json!({ "ok": true, "verbs": verbs })
}

/// `hexa describe`: prints [`entries`] as JSON, pretty on a terminal and on one line otherwise.
pub fn run() -> anyhow::Result<()> {
    use std::io::IsTerminal;
    let v = entries();
    if std::io::stdout().is_terminal() {
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        println!("{v}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_lists_the_verbs_a_runner_drives_the_work_with() {
        let v = entries();
        let text = v.to_string();
        for verb in ["plan add", "plan ready", "spec drop", "agent report", "agent register", "status"] {
            assert!(text.contains(&format!("\"verb\":\"{verb}\"")), "missing {verb}: {text}");
        }
        assert!(text.contains("passed|failed|killed|done"));
    }
}
