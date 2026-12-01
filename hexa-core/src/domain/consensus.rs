//! The pick among passing samples (ADR-2611291404 §5).
//!
//! Each patch's changed lines are normalised (whitespace), similarity is the
//! Jaccard index of the changed-line sets, and the pick is the patch with the
//! highest total similarity to the others: minimum Bayes risk with that
//! similarity. Ties go to the smallest diff, then the lowest sample number.
//! Pure: no file, clock, randomness or model.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// One passing sample's patch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandidatePatch {
    /// The sample's number, from 1.
    pub sample: u32,
    /// The patch, as a unified diff.
    pub diff: String,
}

/// A patch's changed lines, each with its sign and its whitespace normalised:
/// leading and trailing whitespace dropped, inner runs collapsed to one space.
fn changed_lines(diff: &str) -> BTreeSet<String> {
    diff.lines()
        .filter(|l| (l.starts_with('+') && !l.starts_with("+++")) || (l.starts_with('-') && !l.starts_with("---")))
        .map(|l| {
            let (sign, rest) = l.split_at(1);
            format!("{sign}{}", rest.split_whitespace().collect::<Vec<_>>().join(" "))
        })
        .collect()
}

/// The Jaccard index of two patches' normalised changed lines; 1.0 when both
/// change nothing.
pub fn similarity(a: &CandidatePatch, b: &CandidatePatch) -> f64 {
    jaccard(&changed_lines(&a.diff), &changed_lines(&b.diff))
}

fn jaccard(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f64 {
    let union = a.union(b).count();
    if union == 0 {
        return 1.0;
    }
    a.intersection(b).count() as f64 / union as f64
}

/// The index of the patch the others agree with most; `None` for an empty
/// list, where there is nothing to pick.
pub fn pick_consensus(patches: &[CandidatePatch]) -> Option<usize> {
    let lines: Vec<BTreeSet<String>> = patches.iter().map(|p| changed_lines(&p.diff)).collect();
    let score = |i: usize| -> f64 { (0..lines.len()).filter(|&j| j != i).map(|j| jaccard(&lines[i], &lines[j])).sum() };
    let mut best: Option<(usize, f64)> = None;
    for i in 0..patches.len() {
        let s = score(i);
        best = match best {
            None => Some((i, s)),
            Some((b, bs)) => {
                let better = if (s - bs).abs() > 1e-9 {
                    s > bs
                } else if lines[i].len() != lines[b].len() {
                    lines[i].len() < lines[b].len()
                } else if patches[i].diff.len() != patches[b].diff.len() {
                    patches[i].diff.len() < patches[b].diff.len()
                } else {
                    patches[i].sample < patches[b].sample
                };
                if better { Some((i, s)) } else { Some((b, bs)) }
            }
        };
    }
    best.map(|(i, _)| i)
}
