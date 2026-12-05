//! ADR-2612031730: the supervisor removes stale worktrees, and asks the
//! person about the rest. Written from the accepted scenarios and the ADR's
//! signatures, before the code: the classification (S01-S03) and the
//! supervisor's step (S07, S08). The verb and the service end to end are in
//! `adr_2612031730_e2e.rs`; the panel's scenarios are in its own tests.

use hexa_core::ports::supervisor::{classify as classify_pass, Action, Class, Config, Delegation, History, Readings};
use hexa_core::ports::worktree_staleness::{classify, Owner, Staleness, WorktreeFacts};

fn merged_clean() -> WorktreeFacts {
    WorktreeFacts {
        path: "/w/merged".into(),
        branch: Some("supervise/ADR-1".into()),
        branch_exists: true,
        head_on_main: true,
        ahead_of_main: 0,
        dirty: 0,
        ..Default::default()
    }
}

/// S01: A worktree with a merged branch and no uncommitted changes is Remove.
#[test]
fn s01_a_merged_clean_worktree_is_removed() {
    match classify(&merged_clean(), 0, 7) {
        Staleness::Remove { why } => assert!(!why.trim().is_empty(), "says why"),
        other => panic!("{other:?}"),
    }
}

/// S02: A worktree with uncommitted changes is never Remove.
#[test]
fn s02_a_worktree_with_uncommitted_changes_is_kept() {
    let w = WorktreeFacts { dirty: 1, ..merged_clean() };
    match classify(&w, 0, 7) {
        Staleness::Keep { why } => assert!(why.contains("uncommitted"), "says why: {why}"),
        other => panic!("{other:?}"),
    }
}

/// S03: Remove exactly when clean and nothing is lost: commits all on main,
/// or a supervisor checkout of a branch that no longer exists. Dirty is never
/// Remove or Prune. Every combination of the facts that decide it.
#[test]
fn s03_remove_exactly_when_clean_and_nothing_is_lost() {
    let mut checked = 0;
    for head_on_main in [false, true] {
        for branch_exists in [false, true] {
            for ahead_of_main in [0u32, 2] {
                for dirty in [0u32, 1] {
                    for owner in [Owner::Supervisor, Owner::Other] {
                        for last_commit_days in [0i64, 30] {
                            let w = WorktreeFacts {
                                path: "/w/x".into(),
                                branch: Some("b".into()),
                                branch_exists,
                                head_on_main,
                                ahead_of_main,
                                dirty,
                                last_commit_days,
                                owner,
                                ..Default::default()
                            };
                            let want = dirty == 0
                                && (head_on_main
                                    || (branch_exists && ahead_of_main == 0)
                                    || (owner == Owner::Supervisor && !branch_exists));
                            let got = classify(&w, 100, 7);
                            assert_eq!(matches!(got, Staleness::Remove { .. }), want, "{w:?} -> {got:?}");
                            if dirty > 0 {
                                assert!(!matches!(got, Staleness::Remove { .. } | Staleness::Prune), "{w:?} -> {got:?}");
                            }
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    assert_eq!(checked, 64);
}

fn pass(cfg: &Config) -> Vec<Action> {
    classify_pass(&Readings::default(), &History::default(), cfg).into_iter().filter(|i| i.class == Class::Record || i.class == Class::Agent).map(|i| i.action).collect()
}

/// S07: With prune_worktrees on, a pass takes the cleanup step: a fixed step
/// of every pass, taken whatever the readings, not an item of the pass.
#[test]
fn s07_with_the_switch_on_a_pass_prunes_worktrees() {
    let cfg = Config { budget_usd_per_day: Some(5.0), ..Config::default() };
    assert!(cfg.delegate.prune_worktrees, "on by default");
    let steps = hexa_core::ports::supervisor::pass_steps(&cfg);
    assert!(steps.iter().any(|a| matches!(a, Action::PruneWorktrees)), "{steps:?}");
    let acts = pass(&cfg);
    assert!(!acts.iter().any(|a| matches!(a, Action::PruneWorktrees)), "a step, not an item: {acts:?}");
}

/// S08: With prune_worktrees off, no pass takes it.
#[test]
fn s08_with_the_switch_off_no_pass_prunes_worktrees() {
    let cfg = Config {
        budget_usd_per_day: Some(5.0),
        delegate: Delegation { prune_worktrees: false, ..Delegation::default() },
        ..Config::default()
    };
    let steps = hexa_core::ports::supervisor::pass_steps(&cfg);
    assert!(!steps.iter().any(|a| matches!(a, Action::PruneWorktrees)), "{steps:?}");
    let acts = pass(&cfg);
    assert!(!acts.iter().any(|a| matches!(a, Action::PruneWorktrees)), "{acts:?}");
    // The switch is what decides: the same pass with it on takes the step.
    let on = Config { delegate: Delegation { prune_worktrees: true, ..cfg.delegate.clone() }, ..cfg };
    assert!(
        hexa_core::ports::supervisor::pass_steps(&on).iter().any(|a| matches!(a, Action::PruneWorktrees)),
        "with the switch on it does"
    );
}
