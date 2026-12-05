//! Whether a worktree is stale, and what may be done about it
//! (ADR-2612031730 §1). Pure: the facts are read by the adapter.

use serde::{Deserialize, Serialize};

use crate::domain::ask::{Ask, AskEvent, AskOption};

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
    /// The day of its last commit, in days since the Unix epoch.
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

/// What may be done with a worktree, by the rules of ADR-2612031730 §1, in
/// order: the main checkout is kept; a missing directory is pruned;
/// uncommitted files keep it; nothing lost removes it; idle commits not on
/// main are the person's to decide; anything else is kept.
///
/// `now_days` and `w.last_commit_days` are days since the Unix epoch: the
/// worktree has been idle for `now_days - last_commit_days` days.
pub fn classify(w: &WorktreeFacts, now_days: i64, grace_days: i64) -> Staleness {
    if w.is_main {
        return Staleness::Keep {
            why: "the main checkout".into(),
        };
    }
    if w.missing_dir {
        return Staleness::Prune;
    }
    if w.dirty > 0 {
        return Staleness::Keep {
            why: format!(
                "{} uncommitted file(s): only the person may discard them",
                w.dirty
            ),
        };
    }
    if w.head_on_main {
        return Staleness::Remove {
            why: "clean, and its head is on main: nothing would be lost".into(),
        };
    }
    if w.branch_exists && w.ahead_of_main == 0 {
        return Staleness::Remove {
            why: "clean, and its branch is merged into main: nothing would be lost".into(),
        };
    }
    if w.owner == Owner::Supervisor && !w.branch_exists {
        return Staleness::Remove {
            why:
                "clean, a supervisor checkout whose branch no longer exists: nothing would be lost"
                    .into(),
        };
    }
    let idle = now_days - w.last_commit_days;
    let n = w.ahead_of_main;
    match &w.branch {
        Some(b) if w.branch_exists && idle >= grace_days => Staleness::Ask {
            why: format!("{n} commit(s) on {b} not on main, the last {idle} day(s) ago: only the person may discard them"),
        },
        Some(_) if w.branch_exists => Staleness::Keep {
            why: format!("{n} commit(s) not on main, the last {idle} day(s) ago: younger than the {grace_days}-day grace"),
        },
        _ => Staleness::Keep {
            why: format!("detached at {n} commit(s) not on main, with no branch to ask about"),
        },
    }
}

/// The id of the question about the worktree on `branch` (ADR-2612031730 §4).
pub fn ask_id(branch: &str) -> String {
    format!("worktree-{branch}")
}

/// The question the supervisor puts to the person about an `Ask` worktree:
/// the branch, its commits not on main, the days since the last one, and the
/// head it is about. Asked once per branch and head ([`asked_at`]).
pub fn question(branch: &str, ahead_of_main: u32, idle_days: i64, head: &str) -> Ask {
    let short = &head[..head.len().min(12)];
    Ask {
        id: ask_id(branch),
        question: format!(
            "The worktree on {branch} holds {ahead_of_main} commit(s) not on main, the last one {idle_days} day(s) ago (head {short}). Drop it, merge it, or keep it?"
        ),
        options: vec![
            AskOption { label: "Drop it".into(), command: format!("hexa dev worktree remove {branch} --discard") },
            AskOption { label: "Merge it".into(), command: format!("hexa dev worktree merge {branch}") },
            AskOption { label: "Keep it".into(), command: String::new() },
        ],
        at: String::new(),
    }
}

/// Whether the record already holds a question about `branch` at `head`,
/// open or not: a person who answered it is not asked again until the branch
/// gets a new commit.
pub fn asked_at(events: &[AskEvent], branch: &str, head: &str) -> bool {
    let id = ask_id(branch);
    let short = &head[..head.len().min(12)];
    let marker = format!("(head {short})");
    events
        .iter()
        .any(|e| matches!(e, AskEvent::Ask(a) if a.id == id && a.question.contains(&marker)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle(ahead: u32, days_ago: i64) -> WorktreeFacts {
        WorktreeFacts {
            path: "/w/x".into(),
            branch: Some("agent/x".into()),
            branch_exists: true,
            ahead_of_main: ahead,
            last_commit_days: 100 - days_ago,
            ..Default::default()
        }
    }

    #[test]
    fn commits_not_on_main_are_asked_about_only_after_the_grace() {
        assert!(matches!(
            classify(&idle(2, 7), 100, 7),
            Staleness::Ask { .. }
        ));
        assert!(matches!(
            classify(&idle(2, 6), 100, 7),
            Staleness::Keep { .. }
        ));
        let detached = WorktreeFacts {
            branch: None,
            ..idle(2, 60)
        };
        assert!(
            matches!(classify(&detached, 100, 7), Staleness::Keep { .. }),
            "no branch to ask about"
        );
    }

    #[test]
    fn the_main_checkout_and_a_missing_directory() {
        let main = WorktreeFacts {
            is_main: true,
            head_on_main: true,
            ..Default::default()
        };
        assert!(matches!(classify(&main, 0, 7), Staleness::Keep { .. }));
        let gone = WorktreeFacts {
            missing_dir: true,
            ..idle(2, 60)
        };
        assert_eq!(classify(&gone, 100, 7), Staleness::Prune);
    }

    #[test]
    fn a_question_is_asked_once_per_branch_and_head() {
        let q = question("agent/x", 3, 60, "0123456789abcdef");
        assert_eq!(q.id, "worktree-agent/x");
        assert_eq!(q.options.len(), 3);
        let ev = vec![AskEvent::Ask(q)];
        assert!(asked_at(&ev, "agent/x", "0123456789abcdef"));
        assert!(
            !asked_at(&ev, "agent/x", "fedcba9876543210"),
            "a new head is a new question"
        );
        assert!(!asked_at(&ev, "agent/y", "0123456789abcdef"));
    }
}
