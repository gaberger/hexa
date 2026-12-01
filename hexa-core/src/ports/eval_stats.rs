//! Whether a change made hexa better, worse or moved nothing beyond noise (ADR-2611291345).
//!
//! The statistics are the domain's (`domain::eval_stats`); `hexa eval` and
//! `hexa bench` reach them here.

pub use crate::domain::eval_stats::{
    compare, noise_floor, seed_of, verdict, Bands, Comparison, Delta, Measure, NoiseFloor, Paired, Run, ScenarioRuns,
    Verdict,
};
