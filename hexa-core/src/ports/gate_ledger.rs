//! Whether a run of every ADR's gate passes, given what a project declares
//! not yet built (ADR-2610271110), and held to the board (ADR-2611302215).
//!
//! The judgement is the domain's (`domain::gate_ledger`). `hexa adr gates` is
//! bound by it, so it is part of that adapter's contract, reached here.

pub use crate::domain::gate_ledger::{
    built_line, declaration_errors, hold_to_board, hold_to_status, judge, partial_errors, with_built_line, Outcome, Partial, Unbuilt,
    Verdict,
};
/// The board's state for an ADR, which `hold_to_board` takes (ADR-2611302215 §1).
pub use crate::domain::adr_board::State;
