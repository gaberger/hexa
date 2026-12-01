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
/// (ADR-2611302215 §1, §2, §5). Only a `Verdict::Passed` is changed.
pub fn hold_to_board(adr: &str, verdict: Verdict, status: &str, state: State, partial: &Partial) -> Verdict {
    let _ = (adr, verdict, status, state, partial);
    unimplemented!("ADR-2611302215 §1")
}

/// What is wrong with `adr.partial` itself (ADR-2611302215 §3): one error per
/// bad id, in id order.
pub fn partial_errors(
    partial: &Partial,
    unbuilt: &Unbuilt,
    gated: &BTreeMap<String, bool>,
    built: &BTreeMap<String, bool>,
) -> Vec<String> {
    let _ = (partial, unbuilt, gated, built);
    unimplemented!("ADR-2611302215 §3")
}

/// The header line `hexa adr gates --record-built` writes (ADR-2611302215 §4).
pub fn built_line(date: &str, commit: &str) -> String {
    let _ = (date, commit);
    unimplemented!("ADR-2611302215 §4")
}

/// `content` with `line` inserted directly below its `**Date:**` line, or
/// `None` when it has no such line, already has a header `**Built:**` line
/// outside a code fence, or has a `## Phases` section (ADR-2611302215 §4).
pub fn with_built_line(content: &str, line: &str) -> Option<String> {
    let _ = (content, line);
    unimplemented!("ADR-2611302215 §4")
}
