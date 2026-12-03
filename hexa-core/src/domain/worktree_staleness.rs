//! Whether a worktree is stale, and what may be done about it
//! (ADR-2612031730 §1). Pure: the facts are read by the adapter.

use serde::{Deserialize, Serialize};

/// Who made the worktree: the supervisor (under its state directory), or anyone else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Supervisor,
    #[default]
    Other,
}

/// What the adapter reads about one worktree.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WorktreeFacts {
    pub path: String,
    pub branch: Option<String>,
    /// The branch still exists (false for a detached checkout of a deleted branch).
    pub branch_exists: bool,
    /// Its HEAD is an ancestor of main.
    pub head_on_main: bool,
    /// Commits on its branch that are not on main.
    pub ahead_of_main: u32,
    /// Uncommitted files.
    pub dirty: u32,
    /// Days since its last commit.
    pub last_commit_days: i64,
    /// Its directory is gone.
    pub missing_dir: bool,
    /// The main checkout.
    pub is_main: bool,
    pub owner: Owner,
}

/// What may be done with a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "class", rename_all = "snake_case")]
pub enum Staleness {
    /// Its directory is gone: `git worktree prune` removes the entry.
    Prune,
    /// Nothing would be lost by removing it.
    Remove { why: String },
    /// It holds commits not on main and is idle: the person decides.
    Ask { why: String },
    /// Left alone.
    Keep { why: String },
}

/// The signature, decided with the ADR; it keeps everything until built.
pub fn classify(_w: &WorktreeFacts, _now_days: i64, _grace_days: i64) -> Staleness {
    Staleness::Keep { why: "worktree staleness is not built yet (ADR-2612031730)".into() }
}
