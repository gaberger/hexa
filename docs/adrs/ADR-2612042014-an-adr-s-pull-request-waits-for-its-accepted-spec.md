# ADR-2612042014: An ADR's pull request waits for its accepted spec

**Status:** Accepted
> 2026-12-04 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-04
**Drivers:** The datum lead's analysis (`docs/analysis/2612042030-datum-lead-hexa-drift.md`, 2026-12-04): under "accept the ADR and build it", the spec step was skipped — no spec was drafted or accepted, so `hexa spec verify` could never pass and the build had no gate written before it. Nothing stopped it. The lead asks for "a check that names an accepted ADR with no accepted spec when a PR for it is opened".

## Context

Since ADR-2610221540 every ADR must have a spec: drafted from the ADR, accepted by a person (or the supervisor where delegated), compiled to sealed tests that fail before the code exists. `hexa spec check` fails an ADR with no spec, but only when someone runs it, and the hooks gate edits on a recorded gate, any gate — so a session can accept an ADR, record `cargo test` as its gate, build, and open a pull request without the spec ever existing. The pull request is the last point where the whole change is in view and nothing has merged; it is where the missing step is cheapest to catch.

Which ADRs a pull request carries: the ADR ids its commits cite (subjects and bodies) and its branch's loop streams name. ADRs accepted before ADR-2610221540 are legacy, without a spec, and their count is ratcheted (CLAUDE.md, "Development pipeline").

## Decision

1. **`hexa pr open` names every ADR the pull request carries that needs a spec and has no accepted one, and refuses.** For each ADR id cited by the branch's commits since its base, or named by the session's streams for that branch, that is Accepted and not legacy, it reads `docs/specs/<ADR>.json`. With no spec, or a spec not accepted, it refuses before sending, naming each ADR and the command that moves it on (`hexa spec draft <ADR>`, or that a person runs `hexa spec accept <ADR>`). An accepted spec with scenarios still pending is reported, not refused: building to sealed tests in stages is allowed.

2. **A person can open it anyway, and the pull request says so.** `--without-spec "<why>"`, given by a person, opens the pull request and puts the reason and the ADRs under a "Spec skipped" heading in its body. An agent other than the supervisor never passes it; the supervisor passes it only where `supervise.delegate` allows, recording itself.

3. **`hexa pr queue` makes the same check** (ADR-2612042012 §1), so a pull request opened before this rule, or by hand on the forge, does not merge past it.

4. **The check is one pure function.** `spec_gate(adr: &AdrHeader, spec: Option<&SpecRecord>) -> SpecGate` in `hexa-core/src/domain/spec.rs`, returning `Legacy`, `Ready`, `Pending(n)`, `NotAccepted` or `Missing`, re-exported from `hexa-core/src/ports/spec.rs`; `hexa-cli/src/commands/pr.rs` gathers the ADRs and calls it.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Spec check on a pull request | Opening or queueing a pull request for an ADR with no accepted spec is refused, naming the ADR and the next command | P1 |
| Open anyway, on the record | A person can open it without the spec, and the pull request says why | P1 |

## Consequences

- The spec step can no longer be skipped silently: it is skipped only on a person's word, in writing, on the pull request.
- A pull request whose commits cite an ADR in passing (a reference, not the work) is refused too. The refusal names the ADR, and citing it with `Refs:` instead of in the subject, or `--without-spec`, settles it; the spec for this ADR decides which citations count.
- Cause 5 of the analysis (the edit hook accepts any recorded gate; `git commit` of docs and CI files is allowed; the stop hook repeats "Land on main") is not decided here; it is recorded as a workplan.

## Phases

### P1. The check in pr open and pr queue
Decisions 1-4. Gate: this ADR's sealed tests (an Accepted ADR with no spec is refused with its command; a legacy ADR passes; an accepted spec with pending scenarios is reported, not refused; `--without-spec` puts the reason in the body), `cargo test --workspace`, `hexa analyze .`.

## References

- `docs/analysis/2612042030-datum-lead-hexa-drift.md` — cause 4 and the last ask.
- ADR-2610221540 — every ADR from it on has a spec.
- ADR-2612042012 — `hexa pr queue`.
