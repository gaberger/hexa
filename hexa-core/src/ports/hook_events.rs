//! The hook event log (ADR-2611291405): the domain's rules, reached by the
//! hooks and the report here, and the store that keeps the log.

pub use crate::domain::hook_events::{
    expired, markers, rotation_due, summarize, verbs, HookEvent, Marker, Summary, HAND_COMMIT_RULE, KEEP_ROTATED_DAYS, NO_RULE,
    ROTATE_AT_BYTES,
};

/// Where hook decisions are kept (§1, §6, §7). Only the hooks append; every
/// other verb reads.
pub trait HookEventStore: Send + Sync {
    /// Append one decision, rotating the log first when the line would take
    /// it past [`ROTATE_AT_BYTES`]. An error says why the line was not kept.
    fn append(&self, event: &HookEvent) -> Result<(), String>;
    /// The log's files as `(name, text)`, oldest first: the rotated files,
    /// then the live one. Empty when there is no log.
    fn read(&self) -> Result<Vec<(String, String)>, String>;
}
