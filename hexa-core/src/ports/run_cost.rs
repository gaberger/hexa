//! What a run cost and how it ended (ADR-2611300700): the domain's rules,
//! reached by adapters and use cases here.

pub use crate::domain::run_cost::{
    budget_alert, cache_ratio, cost, effective_cap, flags, outcome_of_subtype, prune_due,
    CacheCheck, Flag, Outcome, Rates, RunCaps, RunRecord, RunUsage, UpstreamPin,
};
