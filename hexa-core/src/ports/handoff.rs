//! What a failed candidate hands the next one (ADR-2611291404 §1, §2): the
//! domain's rules, reached by the do-loop here.

pub use crate::domain::handoff::{fingerprint, handoff_from, Attempt, Handoff, HandoffCaps, Signal};
