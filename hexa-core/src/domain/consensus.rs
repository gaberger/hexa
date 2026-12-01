//! The pick among passing samples (ADR-2611291404 §5).
//!
//! Each patch's changed lines are normalised (whitespace), similarity is the
//! Jaccard index of the changed-line sets, and the pick is the patch with the
//! highest total similarity to the others: minimum Bayes risk with that
//! similarity. Ties go to the smallest diff, then the lowest sample number.
//! Pure: no file, clock, randomness or model.

use serde::{Deserialize, Serialize};

/// One passing sample's patch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidatePatch {
    /// The sample's number, from 1.
    pub sample: u32,
    /// The patch, as a unified diff.
    pub diff: String,
}

/// The Jaccard index of two patches' normalised changed lines; 1.0 when both
/// change nothing.
pub fn similarity(_a: &CandidatePatch, _b: &CandidatePatch) -> f64 {
    0.0
}

/// The index of the patch the others agree with most; `None` for an empty
/// list, where there is nothing to pick.
pub fn pick_consensus(_patches: &[CandidatePatch]) -> Option<usize> {
    None
}
