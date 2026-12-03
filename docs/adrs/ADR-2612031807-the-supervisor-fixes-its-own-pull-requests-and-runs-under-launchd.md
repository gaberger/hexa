# ADR-2612031807: The supervisor fixes its own pull requests, and runs under launchd

**Status:** Accepted
> 2026-12-03 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-03
**Drivers:** On 2026-12-03 the operator chose to close out ADR-2611290029 by splitting it ("Split and close", in the hexa panel). Phases S1 to S4 of that ADR are built. This ADR takes over the two phases that are not: S5 (driving its pull requests) and S6 (managed mode and launchd).
**Splits from:** ADR-2611290029 (its phases S5 and S6, as written there on 2026-12-03).

## Context

ADR-2611290029's supervisor already reads its pull requests. It merges its own green ones (S26, S27, S38), and reports red CI and change requests to the person (S25). It does not fix red CI, and it does not answer change requests.

Managed mode passes that ADR's S53 to S55. The launchd agent of its decision 7, the macOS counterpart of the systemd unit, is not built and has no scenario.

## Decision

1. **Red CI on the supervisor's own pull request is an `agent` item.** The supervisor dispatches a fix on the pull request's `supervise/<ADR>` branch, with the failing job's log as evidence, under the same guards, budget and attempt limits as any agent step (ADR-2611290029 §9, §11). A fix commits only on a green gate. After `max_attempts` the item is the person's, with the log.

2. **A change request on its own pull request is an `agent` item.** The review comments are the task. A reply that changes code commits on the branch under the gate. One that changes nothing answers on the pull request with why. The person approves or not; the supervisor never resolves a reviewer's thread itself.

3. **On macOS the supervisor runs as a launchd agent.** `hexa supervise install` writes a `~/Library/LaunchAgents` plist equivalent to the systemd unit: same command, restart on failure, logs to the state directory. `hexa supervise uninstall` removes it.

4. **Managed mode stays as ADR-2611290029 decision 10 decided it.** It is listed here only so that its open work, the launchd agent, has a home.

## Gate

`hexa spec verify ADR-2612031807`

## References

- ADR-2611290029: the supervisor service; this ADR takes its phases S5 and S6.
