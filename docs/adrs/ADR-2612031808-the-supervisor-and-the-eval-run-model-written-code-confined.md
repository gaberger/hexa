# ADR-2612031808: The supervisor and the eval run model-written code confined

**Status:** Proposed
**Date:** 2026-12-03
**Drivers:** On 2026-12-03 the operator chose to close out ADR-2611291346 by splitting it ("Split and close", in the hexa panel). Its phases S1, S2 and S4 are built. This ADR takes over the one that is not: S3 (the supervisor and the eval).
**Splits from:** ADR-2611291346 (its phase S3, as written there on 2026-12-03).

## Context

ADR-2611291346 put a gate's model-written code inside a confinement: the port, the policy, Linux confinement, and the heavier and other-platform adapters. `hexa do gate` runs confined (its JSON reports `"confined":"landlock"`).

Two runners of model-written code are not covered. The eval and `hexa bench` run candidates' code, and the supervisor's dispatch and merge guards do not check that the agent step ran confined.

## Decision

1. **The eval and `hexa bench` run each candidate's code under the same confinement as a gate** (ADR-2611291346 decisions 6 and 7). A run that cannot be confined on this platform is reported as unconfined and is never counted as a pass.

2. **The supervisor's dispatch guard refuses an agent step that would run unconfined**, and its merge guard refuses a pull request whose gate evidence does not say it ran confined. Both refusals name the person's command.

## Gate

`hexa spec verify ADR-2612031808`

## References

- ADR-2611291346: confinement; this ADR takes its phase S3.
