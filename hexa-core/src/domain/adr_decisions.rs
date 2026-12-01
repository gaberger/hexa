//! The numbered decisions of an ADR (ADR-2611291407 §4).
//!
//! Pure functions of their arguments: no file, no clock, no environment, no
//! process, no network. The board, the spec author and the graph extractor
//! all read decisions here, so the three never disagree on what one is.

use serde::{Deserialize, Serialize};

/// One numbered decision at the left margin of an ADR's `## Decision`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionRef {
    /// The ADR's id, `ADR-2611291407`.
    pub adr: String,
    /// `§n`.
    pub section: String,
    /// `<ADR id>§<n>`.
    pub id: String,
    /// The bold lead sentence, or the first sentence when there is none.
    pub label: String,
    /// 1-based line of the decision's first line in the ADR.
    pub line: usize,
    /// The ADR's status word, lower case.
    pub status: String,
    /// The ADR is Superseded, Rejected, Deprecated or Abandoned (§3).
    pub retired: bool,
    /// The decision's own text, from its number to the next decision.
    pub text: String,
    /// The backquoted paths in the decision's own text, in order, once each.
    pub paths: Vec<String>,
}

/// The numbered decisions of the ADR `id` whose status is `status`.
pub fn decisions_of(id: &str, status: &str, content: &str) -> Vec<DecisionRef> {
    let _ = (id, status, content);
    Vec::new()
}
