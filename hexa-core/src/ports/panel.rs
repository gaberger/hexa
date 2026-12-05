//! What the panel's HTML view reads through (ADR-2612051106 §2).
//!
//! `PanelSource` is the read of hexa's JSON: the server's adapter runs the
//! verbs, a test hands over fixtures. `PanelClock` is the time the idle exit
//! counts (§1), so a test can let thirty minutes pass. The state and its
//! rules are the domain's (`domain::panel`); an adapter reaches them here.

pub use crate::domain::panel::{
    accept_target, allow_list_text, blocked_reason, build_state, has_placeholder, is_adr_id,
    read_only_argv, split_args, Accepts, Action, Activity, AdrRef, Button, Chip, FinishItem, Gap,
    Header, Lane, LaneStep, LoopView, Need, OtherLoop, PanelFacts, PanelState, Part, Phase,
    Release, Running, Segment, Step, ALLOW_LIST, DEFAULT_RATIONALE, LAYOUT, NO_PERSON, SOURCE_ASKS,
    SOURCE_BOARD, SOURCE_FINISH, SOURCE_RELEASE, SOURCE_SPECS, SOURCE_STATUS, SOURCE_SUPERVISOR,
};

/// Reads hexa's JSON for the panel. A source that fails, or whose output does
/// not parse, is returned as its `Err`: never as an empty value.
pub trait PanelSource: Send + Sync {
    fn read(&self) -> PanelFacts;
}

/// The time, in milliseconds. Only differences are used.
pub trait PanelClock: Send + Sync {
    fn now_ms(&self) -> u64;
}
