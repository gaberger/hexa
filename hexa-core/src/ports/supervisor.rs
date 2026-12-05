//! What `hexa supervise` is bound by (ADR-2611290029).
//!
//! The rules are the domain's (`domain::supervisor`); the adapter reaches them here.

pub use crate::domain::supervisor::{
    branch_for, cap_failure, classify, classify_release_scoped, guard_accept_adr,
    guard_accept_spec, guard_amend, guard_complete, guard_delete_branch, guard_dispatch,
    guard_merge, guard_merge_confined, guard_seal_spec, is_own_branch, may_push, may_write, news,
    owner_quote, pass_steps, refuse_person_only, unit_file, Action, AdrReading, Attempts, Ci,
    Class, Config, Delegation, FlaggedRun, History, Item, Mode, PersonOnly, PrReading, Readings,
    Refusal, ReleaseView, SealDrift, SpecState, Workplan, BRANCH_PREFIX,
    DEFAULT_BUDGET_USD_PER_DAY,
};
