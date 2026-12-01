//! The hook event log's rules (ADR-2611291405 §4).
//!
//! Pure functions of their arguments: no file, no clock, no environment, no
//! process, no network. The hooks gather a decision; this module shapes it.

/// The verb of each command in a Bash command line: its first two words.
pub fn verbs(command: &str) -> Vec<String> {
    let _ = command;
    Vec::new()
}
