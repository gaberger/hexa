//! A `**Built:**` line is read whatever characters it holds (ADR-2611250845
//! decision 6). A section sign or any other character outside ASCII just
//! before a word was sliced through, and `hexa adr features` panicked on
//! a Built line naming "ADR-2611160730 §1".

use hexa_core::ports::adr_features::built_commits;

fn adr(built: &str) -> String {
    format!("# ADR-x: t\n\n**Status:** Accepted\n**Date:** 2026-12-01\n{built}\n\n## Decision\n\n1. **It holds.**\n")
}

/// A word right after a two-byte character is read, not sliced through.
#[test]
fn a_section_sign_before_a_word_is_read() {
    let c = built_commits(&adr("**Built:** at `91d1e80`, held by §1, and §2, too."), &[]);
    assert_eq!(c, Some(vec!["91d1e80".to_string()]));
}

/// A commit right after a multi-byte character is still found.
#[test]
fn a_commit_after_a_wide_character_is_found() {
    let c = built_commits(&adr("**Built:** é1, 91d1e80, then ab12cd3."), &[]);
    assert_eq!(c, Some(vec!["91d1e80".to_string(), "ab12cd3".to_string()]));
}
