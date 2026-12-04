# ADR-2612031808: The supervisor refuses model-written work that would run unconfined

**Status:** Accepted
> 2026-12-03 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-03
**Drivers:** On 2026-12-03 the operator chose to close out ADR-2611291346 by splitting it ("Split and close", in the hexa panel). Its phases S1, S2 and S4 are built. This ADR takes over the one that is not: S3 (the supervisor and the eval).
**Splits from:** ADR-2611291346 (its phase S3, as written there on 2026-12-03).
**Built:** on 2026-12-04, red `106f3d0`, green `f46126b`, on `claude/project-thread-c0n7ic`: `hexa spec verify ADR-2612031808` gives 2 passed, 0 failed, 2 pending. S02 and S04 passed before the code, so they are guards, and they stay pending until the person vouches for binding them. The supervisor's CLI reads the adapter from the probe worktree (a project on `test.remote` counts as confined) and reads each pull request's evidence from its head commit's `Gate:` trailer.

## Context

ADR-2611291346 put a gate's model-written code inside a confinement. Its phase S3 named two runners. The eval and `hexa bench` (decision 6) already run confined: its scenarios S16 and S17 pass. The supervisor's guards (decision 7) are not built: S18 to S21 have no test.

## Decision

1. **The supervisor never runs model-written work unconfined unless the person allowed it.**
   - Its dispatch guard refuses an agent item when the confinement adapter is `none`. The person's `allow_unconfined` is the one exception.
   - Its merge guard refuses a pull request whose gate evidence ran unconfined.
   - Report mode and `record` items are unaffected.
   - Each refusal names the person's command.
   - These are ADR-2611291346 decision 7, moved here with its scenarios.

## Gate

`hexa spec verify ADR-2612031808`

## References

- ADR-2611291346: confinement; this ADR takes its phase S3.
