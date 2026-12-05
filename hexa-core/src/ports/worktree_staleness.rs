//! Worktree staleness (ADR-2612031730): `hexa dev worktree cleanup` and the
//! supervisor classify each worktree through it.

pub use crate::domain::worktree_staleness::{
    ask_id, asked_at, classify, question, Owner, Staleness, WorktreeFacts,
};
