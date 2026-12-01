//! Which hexa verb a plain-English request names (ADR-2610271308).
//!
//! The routing table is the domain's (`domain::intent`). `hexa hey` is bound
//! by it, so it is part of that adapter's contract, reached here.

pub use crate::domain::intent::{
    band_in, hexa_commands, rank, route, unsure, Band, Route, Routed, ScoredRoute, CLEAR, DEFAULT_MIN_MARGIN,
    DEFAULT_MIN_SCORE, FAINT, STRONG, WEAK,
};
