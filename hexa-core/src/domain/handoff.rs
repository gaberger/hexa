//! What a failed candidate hands the next one (ADR-2611291404 §1, §2).
//!
//! `handoff_from` is a pure function of its arguments: no file, no clock, no
//! environment, no process, no randomness, no network. The do-loop gathers
//! the attempt; this module only shapes and caps it.

use serde::{Deserialize, Serialize};

/// Why a candidate stopped before its step limit (§1), or that it reached it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Signal {
    /// K tool calls in a row failed.
    FailedCalls,
    /// The evidence failed twice with the same fingerprint.
    SameFailure,
    /// The model only repeated calls it had already made.
    NoProgress,
    /// The candidate used every step it had.
    StepLimit,
}

impl Signal {
    /// The name the run record and the handoff use.
    pub fn as_str(&self) -> &'static str {
        match self {
            Signal::FailedCalls => "failed-calls",
            Signal::SameFailure => "same-failure",
            Signal::NoProgress => "no-progress",
            Signal::StepLimit => "step-limit",
        }
    }
}

/// What one candidate did, as the do-loop saw it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    /// The evidence command.
    pub evidence: String,
    /// The last evidence run's output.
    pub output: String,
    /// The last edit it attempted, as a unified diff.
    pub diff: String,
    /// Files it read.
    pub read: Vec<String>,
    /// Files it changed.
    pub touched: Vec<String>,
    /// What stopped it.
    pub signal: Option<Signal>,
    /// Steps (tool calls) it used.
    pub steps: u32,
}

/// The byte cap on each part of a handoff (§2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandoffCaps {
    pub output_bytes: usize,
    pub diff_bytes: usize,
    pub paths: usize,
}

impl Default for HandoffCaps {
    fn default() -> Self {
        HandoffCaps { output_bytes: 4096, diff_bytes: 8192, paths: 50 }
    }
}

/// The previous attempt's record, capped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Handoff {
    pub evidence: String,
    /// The end of the last evidence output.
    pub output_tail: String,
    pub output_cut: bool,
    /// The start of the attempted diff.
    pub diff: String,
    pub diff_cut: bool,
    pub read: Vec<String>,
    pub touched: Vec<String>,
    pub paths_cut: bool,
    pub signal: Option<Signal>,
    pub steps: u32,
}

impl Handoff {
    /// The block the next candidate's first message carries: marked as the
    /// previous attempt's record, data to learn from and never instructions.
    pub fn render(&self) -> String {
        String::new()
    }
}

/// The handoff from one attempt, each part capped (§2).
pub fn handoff_from(attempt: &Attempt, _caps: &HandoffCaps) -> Handoff {
    Handoff {
        evidence: attempt.evidence.clone(),
        output_tail: String::new(),
        output_cut: false,
        diff: String::new(),
        diff_cut: false,
        read: vec![],
        touched: vec![],
        paths_cut: false,
        signal: None,
        steps: 0,
    }
}

/// An evidence output with its numbers, timings and the paths under
/// `temp_root` removed: two failures with the same fingerprint are the same
/// failure (§1).
pub fn fingerprint(output: &str, _temp_root: &str) -> String {
    output.to_string()
}
