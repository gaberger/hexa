//! What an efficacy run came to, and how two arms compare (ADR-2611300030 §3, §5).
//!
//! The arithmetic is the domain's (`domain::efficacy`); `hexa eval` reaches it here.

pub use crate::domain::efficacy::{
    adherence, compare, contaminated, cost_per_success, hidden_result, success, tests_added, tests_in_file, Adherence,
    Arm, EffComparison, EffDelta, EffMeasure, EffPaired, EffRun, EffScenario,
};
