# ADR-2612031730: The supervisor removes stale worktrees, and asks the person about the rest

**Status:** Accepted

**Built:** on 2026-12-04 at `5521c9b`: `hexa spec verify ADR-2612031730 --built` gave 15 passed, 0 failed, 0 pending.
> 2026-12-03 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-03
**Release:** 26.12.3
> 2026-12-03 Scoped to 26.12.2 by Gary, in the hexa panel ("Scope 26.12.2 as proposed").
> 2026-12-04 Deferred from 26.12.2 to 26.12.3 by Gary: mostly unbuilt; ship 26.12.2 today
**Drivers:** On 2026-12-03 the operator asked: "we need a hexa agent that cleans up stale worktrees". That day the supervisor's two duplicate-acceptance branches were dropped by hand from the panel. The read-only `view-<ADR>` worktrees it had made for them stayed behind, detached at commits no branch holds. `hexa dev worktree cleanup` could not see them, because it removes only worktrees whose branch is merged, and these have no branch.

## Context

Worktrees accumulate from three sources:
- the supervisor's `work-<ADR>` and `view-<ADR>` checkouts under its state directory;
- builder agents' worktrees (`hexa dev worktree`, `isolation: "worktree"`);
- a person's own.

Each one holds a checkout, and its branch shows up in `hexa finish` and the panel as work not on main. Today a worktree goes away only through one of three routes:
- `hexa dev worktree cleanup` (merged branches only);
- `hexa dev worktree remove`, which refuses anything not on main without `--discard`;
- the supervisor's `DeleteBranch` step, after `branch_grace_days`, which deletes the branch but not every checkout of it.

So a stale worktree is cleaned up only when someone notices it.

## Decision

1. **A worktree's staleness is a pure classification.**
   - It lives in `hexa-core/src/domain/worktree_staleness.rs`:
     `pub fn classify(w: &WorktreeFacts, now_days: i64, grace_days: i64) -> Staleness`.
   - `WorktreeFacts { path, branch: Option<String>, branch_exists: bool, head_on_main: bool, ahead_of_main: u32, dirty: u32, last_commit_days: i64, missing_dir: bool, is_main: bool, owner: Owner }`.
   - `Owner` is `Supervisor` (under its state directory) or `Other`.
   - `Staleness` is one of:
     - `Prune`: the directory is gone. `git worktree prune` removes the entry.
     - `Remove { why }`: nothing would be lost. It is clean (`dirty == 0`), and its commits are all on main: either `head_on_main`, or a branch merged with `ahead_of_main == 0`. Also when it is a supervisor checkout whose branch no longer exists.
     - `Ask { why }`: it holds commits not on main, and has had no commit for `grace_days` or more. Only the person may discard commits.
     - `Keep { why }`: anything else, including any worktree with uncommitted files, the main checkout, and work younger than the grace period.

2. **`hexa dev worktree cleanup` uses that classification. It still removes nothing without `--force`.**
   - The dry run lists every worktree with its class and why.
   - `--force` prunes `Prune` entries and removes `Remove` worktrees. A worktree with a branch loses the branch only when the branch is merged. For a supervisor checkout of a deleted branch, there is no branch left to delete.
   - It never removes `Ask` or `Keep`.
   - `--json` gives the list.
   - The existing `--stale` flag is retired: removing unmerged worktrees by age alone is what `Ask` hands to the person instead.

3. **The supervisor runs it every pass, behind its own switch.**
   - The switch is `supervise.delegate.prune_worktrees`, on by default like the other delegated steps.
   - `Delegation` in `hexa-core/src/domain/supervisor.rs` gains `prune_worktrees: bool`.
   - `Action::PruneWorktrees` runs `hexa dev worktree cleanup --force`.
   - It is a `Record` item: it changes no source, and nothing is pushed. Removing a worktree whose commits are on main loses nothing, so it needs no budget and no person.

4. **What only the person may decide becomes a question in the hexa panel.**
   - For each `Ask` worktree, the supervisor files a `hexa ask` with id `worktree-<branch>`.
   - The question names the branch, how many commits are not on main, and the days since the last one.
   - The options are `Drop it` (`hexa dev worktree remove <branch> --discard`, which prints the restore command), `Merge it` (`hexa dev worktree merge <branch>`) and `Keep it` (no command).
   - It asks once per branch and head. A new commit on the branch makes it a new question.

5. **The panel shows the outcome.** The Worktrees section marks each worktree with its class. A pass that removed something is reported once in the Inbox, with what was removed and why.

## Consequences

- **Leftovers stop lingering.** Checkouts like `view-ADR-2612031508`, left after a branch was dropped, are removed on the next pass. The person never sees a stale branch that has nothing to keep.
- **Losing work still takes the person.** Anything with commits not on main goes through `Ask`, and uncommitted files are never touched by anything here.
- **`--stale` goes away.** Its rule (unmerged, no commit in 24 hours, delete the worktree) could discard work without asking. Callers get `Ask` instead.

## Gate

`hexa spec verify ADR-2612031730`

## References

- ADR-2611290029: the supervisor service; its delegated steps and `branch_grace_days`.
- ADR-2612031508: the supervisor's seal step, the most recent delegated step and the pattern this one follows.
