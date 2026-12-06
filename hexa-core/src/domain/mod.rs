//! Value objects shared across the workspace. Pure data, no I/O.

pub mod adr_board;
pub mod ask;
pub mod release_scope;
pub mod worktree_staleness;
pub mod adr_features;
// AG-UI events and the rules a producer keeps (ADR-2611161830).
pub mod agui;
pub mod api_optimization;
// Which steps install hexa's Claude Code mods (ADR-2610301129).
pub mod claude_mods;
pub mod build_keys;
pub mod forge;
pub mod gate_ledger;
pub mod guide;
pub mod intent;
pub mod design;
// What a gate's run proved, read by one fail-closed reader (ADR-2611081151).
pub mod evidence;
pub mod ledger;
pub mod messages;
pub mod orientation;
pub mod project_floor;
pub mod provenance;
pub mod spec;
pub mod test_runner;
pub mod tools;
pub mod workflow;
pub mod validation;
// How a model used hexa, scored from a transcript (ADR-2611160910).
pub mod usage_eval;
pub mod supervisor;
// What the panel's HTML view shows, and what may be run from it (ADR-2612051106).
pub mod panel;
// Repeated evals compared against a measured noise floor (ADR-2611291345).
pub mod eval_stats;
// What an efficacy run came to, and how two arms compare (ADR-2611300030).
pub mod efficacy;
// What a gate command may reach, and what it ran under (ADR-2611291346).
pub mod confinement;
pub mod run_cost;
// What a failed candidate hands the next one, and the pick among samples (ADR-2611291404).
pub mod handoff;
// ADR-2611291405: the hook event log.
pub mod hook_events;
pub mod symbol_read;
pub mod adr_decisions;
pub mod canary;
pub mod consensus;
