//! ADR-2611291405: every hook decision is recorded. The scenario the domain
//! decides on its own (§4, verb extraction), through the port
//! `hexa-core/src/ports/hook_events.rs`. Written from the accepted spec
//! `docs/specs/ADR-2611291405.json` before the code.

use hexa_core::ports::hook_events::verbs;

/// S09: the verb is the first two words of each command.
#[test]
fn s09_the_verb_is_the_first_two_words_of_each_command() {
    assert_eq!(
        verbs("cd x && git commit -m y; cargo test --lib"),
        vec!["cd x".to_string(), "git commit".to_string(), "cargo test".to_string()]
    );
    // A separator inside quotes does not split, and an argument is never more
    // than the second word.
    assert_eq!(verbs("git commit -m 'a; b && c'"), vec!["git commit".to_string()]);
    assert_eq!(verbs("ls"), vec!["ls".to_string()]);
    assert!(verbs("   ").is_empty());
}
