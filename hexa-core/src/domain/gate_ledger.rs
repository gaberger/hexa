//! Whether a run of every ADR's gate passes, given the decisions a project
//! declares not yet built (ADR-2610271110), and whether the board reads a
//! passing gate's ADR as built (ADR-2611302215). Pure: the caller runs the
//! gates, reads `.hexa/project.json` and the ADR text.

use crate::domain::adr_board::State;
use std::collections::BTreeMap;

/// What running one ADR's recorded gate established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    /// Not a command that can be executed: prose, a placeholder.
    Unrunnable,
    /// A program the gate needs is missing here.
    CannotRunHere,
    /// A test skipped for want of a toolchain.
    NotProvenHere,
    /// The ADR records no gate.
    NoGate,
}

/// One ADR's verdict in the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Passed,
    /// Fails the run, with why.
    Fails(String),
    /// Declared unbuilt and still unbuilt: reported, never counted as a pass.
    Unbuilt { reason: String },
    /// Not proven here, outside `--ci`: reported, not failing.
    Unproven,
    NoGate,
    /// Declared in `adr.partial`, its gate passes: reported with what is not
    /// built, never counted as a pass, not failing (ADR-2611302215 §2).
    Partial { reason: String },
    /// A Proposed ADR whose gate does not pass: reported with why, not
    /// failing. Proposed means not yet required; acceptance makes it count.
    Proposed { why: String },
}

/// `adr.unbuilt` in `.hexa/project.json`: ADR id → why it is not built yet.
pub type Unbuilt = BTreeMap<String, String>;

/// `adr.partial` in `.hexa/project.json`: ADR id → what part of it is not
/// built yet, for an ADR whose gate passes (ADR-2611302215 §2).
pub type Partial = BTreeMap<String, String>;

/// The verdict for `adr`, whose gate gave `outcome` (§2, §3, §5).
pub fn judge(adr: &str, outcome: &Outcome, unbuilt: &Unbuilt, ci: bool) -> Verdict {
    if let Some(reason) = unbuilt.get(adr) {
        return match outcome {
            // Built, so the declaration is now false (§3).
            Outcome::Passed => Verdict::Fails(format!(
                "{adr} is declared unbuilt but its gate passes: remove it from adr.unbuilt"
            )),
            // A declared id with no gate is the declaration's error (§4), not the gate's.
            Outcome::NoGate => Verdict::NoGate,
            _ => Verdict::Unbuilt { reason: reason.clone() },
        };
    }
    match outcome {
        Outcome::Passed => Verdict::Passed,
        Outcome::Failed => Verdict::Fails("gate failed".to_string()),
        Outcome::Unrunnable => Verdict::Fails("not a runnable command".to_string()),
        Outcome::CannotRunHere => Verdict::Fails("cannot run here".to_string()),
        Outcome::NotProvenHere if ci => Verdict::Fails("not proven here (--ci)".to_string()),
        Outcome::NotProvenHere => Verdict::Unproven,
        Outcome::NoGate => Verdict::NoGate,
    }
}

/// What is wrong with the declaration itself (§4): an id that names no ADR,
/// or names one that records no gate. `gated` maps every ADR id to whether
/// it records a gate. One error per bad id, in id order.
pub fn declaration_errors(unbuilt: &Unbuilt, gated: &BTreeMap<String, bool>) -> Vec<String> {
    unbuilt
        .keys()
        .filter_map(|id| match gated.get(id) {
            Some(true) => None,
            Some(false) => Some(format!("adr.unbuilt names {id}, which records no gate")),
            None => Some(format!("adr.unbuilt names {id}, which names no ADR in docs/adrs/")),
        })
        .collect()
}

/// The verdict once a passing gate is held to the board's reading of its ADR
/// (ADR-2611302215 §1, §2, §5). Only a `Verdict::Passed` is changed, and only
/// for an `accepted` ADR the board reads as not built.
pub fn hold_to_board(adr: &str, verdict: Verdict, status: &str, state: State, partial: &Partial) -> Verdict {
    let held = verdict == Verdict::Passed && status == "accepted" && matches!(state, State::Accepted | State::Building);
    if !held {
        return verdict;
    }
    match partial.get(adr) {
        Some(reason) => Verdict::Partial { reason: reason.clone() },
        None => Verdict::Fails(format!(
            "{adr}'s gate passes but the ADR reads as not built: add a **Built:** line (hexa adr gates --record-built), or declare what is not built in adr.partial"
        )),
    }
}

/// The verdict once the ADR's status is applied: a `proposed` ADR's failing
/// gate is reported, not failed. Only `Fails` is changed, and only for a
/// proposed ADR whose gate itself did not pass; a passing gate stays a pass.
pub fn hold_to_status(verdict: Verdict, status: &str, outcome: &Outcome) -> Verdict {
    match verdict {
        Verdict::Fails(why) if status == "proposed" && *outcome != Outcome::Passed => Verdict::Proposed { why },
        v => v,
    }
}

/// What is wrong with `adr.partial` itself (ADR-2611302215 §3): one error per
/// bad id, in id order. `gated` maps every ADR id to whether it records a
/// gate; `built` to whether the board reads it as built.
pub fn partial_errors(
    partial: &Partial,
    unbuilt: &Unbuilt,
    gated: &BTreeMap<String, bool>,
    built: &BTreeMap<String, bool>,
) -> Vec<String> {
    partial
        .keys()
        .filter_map(|id| match gated.get(id) {
            None => Some(format!("adr.partial names {id}, which names no ADR in docs/adrs/")),
            Some(false) => Some(format!("adr.partial names {id}, which records no gate")),
            Some(true) if unbuilt.contains_key(id) => {
                Some(format!("adr.partial names {id}, which adr.unbuilt also names: declare it in one"))
            }
            Some(true) if built.get(id) == Some(&true) => Some(format!(
                "adr.partial names {id}, which the board reads as built: the declaration is stale, take it off adr.partial"
            )),
            Some(true) => None,
        })
        .collect()
}

/// The header line `hexa adr gates --record-built` writes (ADR-2611302215 §4).
pub fn built_line(date: &str, commit: &str) -> String {
    format!("**Built:** proven by its recorded gate passing on {date} at `{commit}` (`hexa adr gates --record-built`).")
}

/// `content` with `line` inserted directly below its `**Date:**` line, or
/// `None` when it has no such line, already has a header `**Built:**` line
/// outside a code fence, or has a `## Phases` section (ADR-2611302215 §4).
/// Lines inside a code fence are never read as any of the three, as the
/// board reads them (`adr_board`).
pub fn with_built_line(content: &str, line: &str) -> Option<String> {
    let mut fenced = false;
    let mut date_end: Option<(usize, &str)> = None;
    let mut at = 0;
    for raw in content.split_inclusive('\n') {
        let start = at;
        at += raw.len();
        let text = raw.trim_end_matches(['\n', '\r']);
        let t = text.trim_start();
        if t.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if t.starts_with("**Built:**") || text.trim_end().eq_ignore_ascii_case("## phases") {
            return None;
        }
        if date_end.is_none() && t.starts_with("**Date:**") {
            let ending = &raw[text.len()..];
            date_end = Some((start + raw.len(), ending));
        }
    }
    let (end, ending) = date_end?;
    let mut out = String::with_capacity(content.len() + line.len() + 2);
    out.push_str(&content[..end]);
    if ending.is_empty() {
        // The `**Date:**` line ends the text without a newline.
        out.push('\n');
        out.push_str(line);
    } else {
        out.push_str(line);
        out.push_str(ending);
    }
    out.push_str(&content[end..]);
    Some(out)
}
