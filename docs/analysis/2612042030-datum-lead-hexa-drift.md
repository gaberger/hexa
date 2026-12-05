# Why the datum lead stopped driving with hexa (2026-12-04)

From the datum lead session, at the owner's request ("we have to analyze why we stopped executing hexa workflows").
Counts over the session transcript: 283 hexa commands, mostly early (spec amend/check/draft, loop task, gap add);
later, delivery work went around hexa: 72 raw curl calls to the forge, 71 `git commit` against 16 `hexa do gate`,
0 `hexa pr open`, 0 `hexa agent register` for 6 builders.

## Causes
1. No verbs for delivery: queue a PR, read a CI lane and its first failure, wait until merged / delivered / red.
2. Verb failures pushed work around hexa: do gate refused a staged rename (gap do-gate-rename) and python unittest
   output (do-gate-python-unittest); do gate's remote runner failed at job setup (used --local); release scope wrote
   `**Release:**` inside YAML front matter (release-scope-frontmatter); adr accept's flags changed; memory store and
   loop wrote to a builder's worktree, not the session's checkout; builders' `agent report` failed with a usage error.
3. One loop per session, ~10 streams in the session; the loop file was taken over by a builder worktree, so the panel
   showed a builder's gate.
4. The spec pipeline was skipped under "accept the ADR and build it" (no spec → `hexa spec verify` cannot pass).
5. Nothing enforced: the edit hook accepts any recorded gate; git commit of docs/ci is allowed; the stop hook's
   repeated "Land on main" became noise.

## Asks
- `hexa pr queue <n>`, `hexa ci status <n>` / `hexa ci log <n>` (first failure), `hexa wait pr <n> --until merged|delivered`.
- Several workstreams per session in the loop, each with ADR, gate and checklist, all in the panel.
- The loop and memory belong to the session's checkout, never to a worktree a builder last wrote.
- A check that names an accepted ADR with no accepted spec when a PR for it is opened.

## Added 2026-12-04 21:00: the panel's accepts never leave the disk
The hexa panel's Accept writes a commit on the main checkout's local `main` (and once left the acceptance uncommitted)
and never pushes or opens a pull request. In datum, 8 acceptances (7 specs and ADR-2612031900) sat as local commits for
hours; datum's main is protected and changes land only through the merge queue, so the panel's commits can never land
as they are. The panel then also read a stale checkout ("No release is open" while 0.10.0 had six ADRs; an ADR only on
a branch shown as "Accept the decision"). Ask: an accept from the panel writes on a branch of its own, pushes it and
opens a pull request (or hands that to the lead), and the panel reads origin/main, not the checkout's working tree.
