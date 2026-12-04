# ADR-2612031602: A release is the set of ADRs that name it, and it ships when they are done

**Status:** Accepted
> 2026-12-03 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-03
**Release:** 26.12.2
**Built:** on 2026-12-04 at `90d0af3`: `hexa spec verify ADR-2612031602` gives 24 passed, 0 failed, 0 pending (S16 bound as a guard).
> 2026-12-03 Scoped to 26.12.2 by Gary, in the hexa panel ("Scope 26.12.2 as proposed").
**Drivers:** On 2026-12-03 the operator asked "how do we finish hexa", then: "we need to decide what ADRs belong to which release so we have some stopping point; this has to be built into hexa framework". Earlier the same day: "Why are we creating new ADRs when we haven't finished the ones we have?" At the time, 13 accepted ADRs were unbuilt or part-built, none was tied to a release, and v26.12.0 and v26.12.1 were cut with no record of what either was meant to hold.

## Context

hexa records which release first *held* a feature (`hexa adr features`, ADR-2611250845), read backwards from tags. Nothing records which release an ADR is *for*. So:

- **There is no stopping point.** A release is cut whenever someone runs `scripts/release.sh`. "Is 26.12.2 done?" has no answer, because 26.12.2 has no contents.
- **New work enters with nothing in its way.** A new ADR is as eligible for work as an old one. `hexa go`, `hexa finish` and the supervisor rank every accepted ADR together, so the list of open decisions only grows.
- **The supervisor drives everything at once.** ADR-2611290029 has it work every accepted ADR it can. With no scope, it has no finish line either.

## Decision

1. **An ADR names its release in one header line, and a release is exactly the ADRs that name it.**
   - The line is `**Release:** <YY.M.N>`, the version `scripts/release.sh` tags.
   - An ADR with no such line is *unscheduled*.
   - There is no separate release file. The ADRs are the release plan, so the plan cannot drift from them.
   - `hexa-core/src/domain/release_scope.rs` reads it: `pub fn release_of(adr_text: &str) -> Option<Version>`.

2. **The open release is the lowest version, above the newest release tag, that any ADR names.**
   - `pub fn open_release(named: &[Version], latest_tag: Option<&Version>) -> Option<Version>`.
   - A release's state comes from evidence, not status: `pub fn scope(release: &Version, adrs: &[ScopedAdr]) -> ReleaseScope`.
   - `ReleaseScope { release, done: Vec<String>, open: Vec<OpenItem>, deferred: Vec<String> }`.
   - Each `OpenItem` names the ADR, what is missing (spec, sealed tests, scenarios passing, Completed status), and the one command that closes it.
   - An ADR counts as done when it is Completed, or when it is built by the board's evidence and its spec verifies with nothing pending.
   - `hexa-core/src/ports/release_scope.rs` re-exports these for the adapters.

3. **A person scopes and defers; hexa never does.**
   - `hexa release scope <ADR> <YY.M.N>` writes the line.
   - `hexa release defer <ADR> <YY.M.N> --reason "<why>"` moves the ADR to a later release and adds a dated note under the line naming the person, as `hexa adr accept` does.
   - Both refuse a version at or below the newest release tag.
   - A new ADR (`hexa design adr`, the ADR skills) starts unscheduled. It joins a release only when a person scopes it, so new work enters the open release only by a person's choice.
   - The supervisor never scopes or defers. It is not a delegated step.

4. **`hexa release status [<YY.M.N>]` shows where a release stands; with no version, the open one.**
   - It lists done, open (each with the command that closes it) and deferred.
   - It counts the unscheduled accepted ADRs, and `--unscheduled` lists them.
   - `--json` gives the `ReleaseScope`.
   - It writes nothing.

5. **The release is the stopping point: `hexa release check <YY.M.N>` exits non-zero while anything in scope is open.**
   - It prints each open item with the command that closes or defers it.
   - `scripts/release.sh` runs it first and refuses to tag on a failure.
   - A release with an empty scope fails too: a release that holds nothing is not a stopping point.
   - `scripts/release.sh` stays build tooling. The rule is in the verb, not in the script.

6. **The supervisor works only on the open release once any ADR names one.**
   - An accepted ADR outside the open release is classified `Record`, with why `scheduled for <v>` or `unscheduled`, and gets no agent step.
   - With no ADR naming a release, it behaves as before (ADR-2611290029 §6).
   - `supervise.release_scoped` turns this off. It defaults to on.
   - When `hexa release check` passes for the open release, the supervisor reports it once, as a `Person` item: `release <v> is complete: scripts/release.sh <v>`. It never tags or publishes; that stays outward-facing and the person's.

7. **`hexa go`, `hexa finish`, `hexa status` and the hexa panel rank the open release first.**
   - `hexa go` suggests the open release's next open item before anything else.
   - `hexa finish` and `hexa status` say `<v>: <done>/<total> done`.
   - The panel shows a Release section with that count and the open items. Each item has its closing command as a button, plus scope and defer actions for the person.
8. **A workplan takes its release from its ADR and has none of its own.**
   - A workplan names its ADR (`"adr"` in `docs/workplans/*.json`), and that ADR's `**Release:**` is the workplan's release. A second field could disagree with the ADR, so there is none: scoping or deferring the ADR moves its workplan with it.
   - In `scope`, an ADR whose workplan has a phase not done is open, and its `OpenItem` names the phase and the command that reconciles it (`hexa plan reconcile`).
   - A workplan whose ADR names no release, or that names no ADR, is unscheduled: it never holds a release open, and `hexa release status --unscheduled` lists it.
   - Work that must ship in two releases is two ADRs, each scoped to its own release; one ADR is never split across releases.

> 2026-12-03 Decision 8 added at Gary's answer in the hexa panel ("Add it"); the spec waits on his re-acceptance.

## Features

| Feature | What it is |
|---|---|
| Release scope | `**Release:**` on an ADR; `hexa release scope`, `hexa release defer` |
| Release status | `hexa release status`: done, open and deferred for a release |
| Release check | `hexa release check`: the stopping point `scripts/release.sh` obeys |
| Release-scoped supervisor | the supervisor works only on the open release |

## Consequences

- **"How do we finish" has an answer per release:** `hexa release status` lists what is left, and `hexa release check` says when it is done.
- **Adding work to a release is a visible choice.** Pushing work out of it is a dated, attributed note.
- **The supervisor gets a finish line.** It stops at the release boundary instead of working through every accepted ADR.
- **Cost: the operator now scopes ADRs.** Until something is scoped, nothing changes (decision 6's fallback), so adoption can be gradual. The first act is to scope the 13 unfinished ADRs into 26.12.2 or later, and defer what is not needed now.
- **The ADR header gains a line.** `hexa adr doctor` must accept it, and must refuse a malformed version.

## Gate

`hexa spec verify ADR-2612031602`

## References

- ADR-2611250845: the release that first held a feature (backward-looking; this ADR adds the forward-looking target).
- ADR-2611290029: the supervisor service, §6 (its steps) and §9 (budget).
- ADR-2612031508: the supervisor's seal step, which this ADR limits to the open release like every other step.
