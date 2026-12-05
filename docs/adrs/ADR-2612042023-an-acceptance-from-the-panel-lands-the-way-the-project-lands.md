# ADR-2612042023: An acceptance from the panel lands the way the project lands

**Status:** Accepted
> 2026-12-04 Accepted: panel acceptances must land the way the project lands (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-04
**Drivers:** The datum lead's analysis, item added 2026-12-04 21:00 (`docs/analysis/2612042030-datum-lead-hexa-drift.md`): the hexa panel's Accept commits on the main checkout's local `main` and never pushes or opens a pull request. In datum, whose `main` is protected and changes only through the merge queue, 8 of the owner's acceptances (7 specs and ADR-2612031900) sat as local commits for hours and could never land as they were; they were moved by hand to datum PR #628. The panel meanwhile read the stale checkout: "No release is open" while 0.10.0 had six ADRs, and an ADR that existed only on a branch was offered as "Accept the decision".

## Context

The panel's accept path (`hexa-cli/assets/claude-mods/hexa-panel/hooks/register.tsx`, `commitRecord`) runs `hexa adr accept`, `hexa spec accept` or `hexa spec amend`, then `git add` and `git commit` of the one record file in the project checkout, on whatever branch is checked out. That is right for a project that lands by committing to `main` (hexa's own repository), and wrong for one that lands through pull requests: the acceptance is a local commit nobody will push, and every later reader on another machine — the supervisor, CI, another session — sees the ADR or spec as not accepted.

The panel's reads (`hexa status --json`, `hexa release status`, the ADR and spec lists) read the checkout's working tree. A checkout that has fallen behind its remote base shows a past state as the present, and a checkout on a feature branch shows that branch's records as the project's.

`hexa pr open` already opens a pull request through the forge port and sends nothing without `--send` (ADR-2611031914); ADR-2612042012 adds `hexa pr queue`.

## Decision

1. **A project says how it lands, and an acceptance follows it.** `.hexa/project.json → land` is `"commit"` (commit on the checked-out base, today's behaviour, the default when the base branch is not protected) or `"pr"` (every change reaches the base through a pull request). `hexa doctor` reports a project whose base branch the forge says is protected and whose `land` is not `"pr"`.

2. **Under `land: "pr"`, an acceptance writes on a branch of its own, pushes it and opens a pull request.** `hexa adr accept`, `hexa spec accept` and `hexa spec amend` gain `--land`: commit the record alone on `accept/<ADR>` cut from the remote base (never from the checked-out branch), push that branch, open its pull request with `hexa pr open --send`, and queue it with `hexa pr queue --send` (ADR-2612042012 §1). Several acceptances in one sitting go on one branch and one pull request. The panel's Accept passes `--land`: pressing Accept is the person's consent to send that record and nothing else. The panel's outcome names the pull request.

3. **An acceptance that has not landed is shown as not landed.** Until its pull request merges, the panel shows the ADR or spec as "accepted, landing in #<n>", with the pull request's CI from `hexa ci status`, never as accepted on the base and never as not accepted. A local acceptance commit that is on no pushed branch is listed under the project's open items with the command that lands it.

4. **The panel's project state is read from the remote base.** `hexa status --json`, `hexa release status` and the ADR and spec lists the panel reads take `--base`: read the records as they stand at `<remote>/<base>` after a fetch, and report separately what the checkout holds that the base does not (a branch's ADRs, unlanded acceptances). The panel passes `--base` for a `land: "pr"` project; a project that lands by commit reads its checkout, as now. A fetch that fails is shown as "remote unreachable, showing the checkout", never silently.

The landing choice is a value in `hexa-core/src/domain/project_floor.rs` (`Land::{Commit, Pr}`), re-exported from `hexa-core/src/ports/project_floor.rs`; the branch name and the "accepted, landing" state are pure functions beside it.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Accept lands through a pull request | Pressing Accept in a project that lands by pull request opens and queues one for the record | P1 |
| Landing state | The panel shows an acceptance as landing in its pull request until it merges | P2 |
| Panel reads the remote base | The panel shows the project as it stands on the remote, and what the checkout adds | P2 |

## Consequences

- An owner's acceptances reach the project the way every other change does; nobody has to find and move them.
- Accept becomes outward-facing in `land: "pr"` projects. It sends only the one record, on the person's press, and prints what it sent.
- A `land: "pr"` acceptance waits on CI before others see it accepted; the panel says so instead of pretending.
- Reading the remote base needs a fetch; the panel does it at most once per refresh and says when it cannot.

## Phases

### P1. Accept lands through a pull request
Decisions 1-2. Gate: this ADR's sealed tests against a stub forge and a bare remote (an accept under `land: "pr"` pushes `accept/<ADR>` from the remote base and opens one pull request; under `land: "commit"` it commits on the base as now; two accepts share one branch), the panel mod's tests, `cargo test --workspace`, `hexa analyze .`.

### P2. Landing state and the remote base
Decisions 3-4. Gate: this ADR's sealed tests (a checkout behind its remote shows the remote's release; a branch-only ADR is listed as the checkout's, not offered as the project's; an unreachable remote is shown as such), the panel mod's tests, `cargo test --workspace`.

## References

- `docs/analysis/2612042030-datum-lead-hexa-drift.md` — the item added 2026-12-04 21:00.
- ADR-2612042012 — `hexa pr queue` and `hexa ci status`, which this uses.
- ADR-2611031914 — the forge port and `hexa pr open`.
- ADR-2612041155 — the panel's accept buttons.
