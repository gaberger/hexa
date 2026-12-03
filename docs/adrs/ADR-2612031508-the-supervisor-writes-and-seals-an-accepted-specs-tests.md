# ADR-2612031508: The supervisor writes and seals an accepted spec's tests

**Status:** Completed
> 2026-12-03 Completed: spec verifies 8 of 8, 0 pending
> 2026-12-03 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-03
**Drivers:** On 2026-12-03 the supervisor listed 31 items as needing the operator. Most were "its spec is accepted and has no sealed tests", each naming `hexa spec tests <ADR> --crate <dir>`. The operator asked "these all say accepted why does it need me", then: "have the supervisor write and seal spec tests".
**Built:** on 2026-12-03 on main: `1690003` (§1, §2, §5: the guard and the classifier), `bd3e866` (§3: the service step), `c3b61c2` (spec tests unwraps a self-wrapped answer, found by S06). Tests: `hexa-cli/tests/adr_2612031508_spec.rs` (S01-S05, S11) and `adr_2612031508_e2e.rs` (S06, S07), red at `23c0798` and `13d6a3e`, sealed; `hexa spec verify ADR-2612031508`: 8 passed, 0 pending. §4 and §6 are constraints.
**Amends:** ADR-2611290029 §6 (the steps the supervisor takes: six become seven).

## Context

The gate-first pipeline is: an ADR, a spec drafted from it, a person's acceptance, sealed tests generated from the accepted spec that fail, then the code. ADR-2611290029 gave the supervisor two of those steps that were the person's: accepting a spec (`accept_specs`) and amending a sealed test (`amend_sealed`). It did not give it step 4, `hexa spec tests`, which is not a person's step at all. A model writes the tests from the accepted scenarios, and the verb itself refuses tests that do not fail.

So every ADR whose spec is accepted and unsealed stops there. The supervisor classifies it as `person` (`refusal("seal", "its spec is accepted and has no sealed tests", ...)` in `hexa-core/src/domain/supervisor.rs`), and nothing moves until someone runs the command by hand. It also has to choose `--crate <dir>`, which the supervisor has no rule for.

## Decision

1. **Sealing an accepted spec is the supervisor's seventh delegated step, behind its own switch.** The switch is `seal_spec` in `.hexa/project.json → supervise.delegate`, on by default like the other six. `Delegation` in `hexa-core/src/domain/supervisor.rs` gains `seal_spec: bool`. When an ADR's spec is accepted, whoever accepted it, and has no sealed tests, the pass yields `Action::SealSpec { adr, krate }` when the guard allows. When the guard refuses, the item stays `person` and names the refusal, as today.

2. **The guard is a pure function that also picks the crate.** `guard_seal_spec(cfg: &Config, a: &AdrReading) -> Result<String, Refusal>` in `hexa-core/src/domain/supervisor.rs`, re-exported by `hexa-core/src/ports/supervisor.rs`, returns the crate directory or the refusal. It allows the step only when:
   - the switch is on;
   - the spec is accepted and holds no sealed test (`SpecState::Accepted`), and not drafted, sealed or absent;
   - the ADR records a gate, and the gate names a crate as `cargo test -p <crate>`, with the first such crate taken. The crate's directory is its name, as in this workspace. A gate that names no crate, or no gate, is refused, and the refusal names `hexa spec tests <ADR> --crate <dir>`, so the person can still do it;
   - no task holds the ADR and no budget refuses the run (ADR-2611290029 §9), as for every agent step.

3. **It runs the existing verb on its own branch and adds no checks of its own.** In its `supervise/<ADR>` worktree it runs `hexa spec tests <ADR> --crate <dir>`. That verb already requires every generated test to fail before the code exists, records the red commit and seals the files. A refusal from it (a test that passes, a compile error, zero tests) commits and pushes nothing. It is reported as a failed attempt under ADR-2611290029 §11: backoff, then parked.

4. **The sealed tests and the code that passes them land in one pull request (constraint).** The red commit is pushed to `supervise/<ADR>`, as the supervisor's other work is (ADR-2611290029 §5). It is never pushed to the default branch. The merge guard already requires green CI, so the pull request cannot merge on red tests. It merges only after the supervisor's agent step (`Dispatch`) has built to the sealed tests on the same branch and CI is green.

5. **A pass with no budget left takes no seal step.** The budget refusal is the one every agent step meets (ADR-2611290029 §9), and the item stays the person's, naming the budget.

6. **What it spends is counted (constraint).** `hexa spec tests` calls a model through hexa's inference layer, which already adds each call's cost to the daily spend the supervisor reads.

> 2026-12-03 Amended by Gary, in the hexa panel: §4 and §6 (split from §5) are constraints. Their scenarios (S08, S09, S10) held through existing code before this ADR, so no test could fail first; they are dropped from the spec as prose.

## Consequences

- An ADR whose spec is accepted, by the person or by the supervisor's delegation, moves on to sealed tests and then to the build without anyone running a command. The person's remaining steps are accepting an ADR or spec where the delegations are off or refuse, reviewing pull requests, and what ADR-2611290029 §6 keeps with the person.
- The tests are still written from the accepted scenarios, never from code, by the same verb a person would run. The person who disagrees with a test reads it in the pull request, before it reaches the default branch.
- An ADR whose gate does not name a crate (prose, a non-Rust gate, `hexa spec verify` alone) still needs the person. That is visible: its refusal names the command and the missing crate.
- `hexa supervise status` lists fewer `person` items. The panel's Supervisor section shows the same.

## Implementation

- Domain: `Delegation.seal_spec`, `guard_seal_spec`, `Action::SealSpec` and the change in `classify` for `SpecState::Accepted`, in `hexa-core/src/domain/supervisor.rs`; the port re-exports `guard_seal_spec`.
- Adapter: `hexa-cli/src/commands/supervise.rs` runs `hexa spec tests` for `Action::SealSpec` through `on_branch`, as it runs the other actions, and records the spend.
- Docs: ADR-2611290029 §6's table gains the row in the same change, and `CLAUDE.md` names the seventh step where it names the supervisor's six.

## Gate

`hexa spec verify ADR-2612031508`

## References

- ADR-2611290029: the supervisor; §5 its branches, §6 its delegated steps, §9 budgets, §11 failure.
- ADR-2610221540: the gate-first pipeline; §4 acceptance, §6 sealing.
- `hexa-core/src/domain/supervisor.rs`: `Delegation`, `guard_accept_spec`, `classify`.
