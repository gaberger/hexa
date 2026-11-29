> **Proposal, not yet an ADR** (2026-11-29). Kept here until the owner accepts it; see the Gate line.

# proposal 2611290136: A stale Proposed ADR warns everyone and blocks only the change that touches it

**Status:** Proposed
**Date:** 2026-11-29
**Drivers:** gaberger/hexa#99, 2026-11-29. The PR adds a `workflow_dispatch` "Accept a spec" button so the owner can accept specs from a phone. Its `gates` check is red, and not for anything it changed: ADR-2610281500 and ADR-2610281700 are `Proposed` with `Date: 2026-10-28`, and on 2026-11-28 they crossed the doctor's 30-day line. Every PR opened since then fails the same way, including the one whose button would let the owner move them out of `Proposed`. Nothing broke on `main`; the calendar moved. Only an owner bypass of branch protection breaks the deadlock.
**Supersedes:** none. Would amend how CI and one test read `hexa adr doctor` (the doctor's checks are ADR-2026-04-27-0800 and ADR-012, both stubs whose text did not survive; see Context), and would re-record the gate of ADR-2609151930 below its old one.

## Context

**What fails, exactly.** CI run 46208571474 on #99, job `gates`, step `Test`:

```
test the_repository_itself_is_consistent ... FAILED
hexa's own registry must pass the check CI now runs:
  [B] WARN ADR-2610281500 (StaleProposed) — Proposed since 2026-10-28 (32 days ago, threshold 30)
  [B] WARN ADR-2610281700 (StaleProposed) — Proposed since 2026-10-28 (32 days ago, threshold 30)
  0 error(s), 2 warning(s) · tier A:0 B:2 C:0
  left: 1
 right: 0
```

The same two warnings fail three separate places, each of which would stop the job on its own:

1. **The test.** `the_repository_itself_is_consistent` in `hexa-cli/tests/an_id_is_not_a_prefix_of_another.rs` runs `hexa adr doctor` on the repository and asserts exit 0. It runs in `cargo test --workspace`, so it also fails on every developer's machine and in any `hexa do gate` whose evidence is the workspace suite.
2. **The CI step** "Decision registry is consistent" in `.github/workflows/ci.yml` runs `hexa adr doctor`. Any non-zero exit fails a step.
3. **ADR-2609151930's recorded gate** ends in `hexa adr doctor --strict`, and the "Every ADR's gate" step (`hexa adr gates --ci`) runs it. `--strict` turns every warning into exit 2.

**The doctor already says this is not an error.** `detect_stale_proposed` in `hexa-cli/src/commands/adr/doctor.rs` files `StaleProposed` with `Severity::Warning` in `RULE_TABLE`, and `exit_code` keeps the two apart: 0 clean, 1 warnings only, 2 any error. The flag help calls `--strict` "(CI gate)", which implies that plain `doctor` was not meant to be one. The test and the CI step collapse 1 and 2 into "failed", so the distinction the doctor draws is lost exactly where it matters.

**It is the only finding that depends on the date.** Every other `FindingKind` (`UnparseableStatus`, `DuplicateId`, `IdFormatMismatch`, `MissingRequiredField`, `DanglingDependency`, `SupersededUnlinked`, `DanglingCitation`, `DanglingDesign`) is a function of the tree: a commit that passes today passes tomorrow, and a PR that fails introduced or kept the defect. `StaleProposed` is a function of the tree and the wall clock. Re-running CI on an unchanged commit can turn it red. A merge gate built on it blames whichever PR happens to run next.

**The fix PR cannot fix it.** The ways out of `Proposed` are to accept the decision (`hexa adr accept`), to reject or abandon it, or to move it out of `docs/adrs/` as a proposal (the convention since `b400ab8`, below). Each is the owner's call, not something an unrelated PR should carry. When the PR that is blocked is the tool the owner uses to make that call, as #99 is, the gate stops the owner from clearing the gate.

**It will recur.** ADR-2611191500 is `Proposed` with `Date: 2026-11-19` and crosses the line on 2026-12-20, whether or not the two above are cleared. Since `b400ab8` (2026-11-23) new proposals wait in `docs/analysis/` until accepted, because `docs/adrs/` requires a gate on every ADR and `adr.unbuilt` holds at most two (ADR-2610271110). So the stale check now mostly fires on older `Proposed` ADRs that already sit in `docs/adrs/`, and on any proposal put there with a gate. It fires rarely, which is why each occurrence surprises.

**What the 30-day rule is for.** The doctor's own comment cites ADR-012 ("proposed ADRs decay after 30 days without acceptance") and the detector set cites ADR-2026-04-27-0800. Both are stubs made by ADR-2609151930 §2 so their citations resolve; their decision text was not carried into this repository. What survives is the intent in the code: a `Proposed` ADR that nobody decides is drift, and someone should be told. Telling someone is the point. Failing an unrelated PR tells the wrong person at the wrong time.

## Options

**A. Keep it, and clear stale ADRs when they trip.** No code change. The owner accepts, rejects or moves each ADR as it crosses the line, or bypasses protection. This is today's behaviour: every 30 days after an undecided proposal lands, every open PR goes red at once, and a PR like #99 can deadlock. Rejected.

**B. Lengthen the threshold or add a grace period** (60 days, or 30 plus 7 days of warning before it fails). It moves the date and keeps the cliff. A grace period also needs somewhere a person sees the warning during the grace, which is option E's work anyway. Rejected.

**C. Exempt PRs that only change workflows or tooling.** It would have let #99 through. The next deadlocked fix will be code. A path list beside the check is a second rule that has to be kept in step with the first, and it rots. Rejected.

**D. Fail on `main`, warn on PRs.** PRs stop failing, but the push to `main` runs after the merge, so a red there is not a gate: it only paints `main` red on a date. The test still fails `cargo test --workspace` locally, so every branch cut from that `main` inherits a red suite. Rejected as stated; its useful half is in E.

**E. A merge gate fails only on what the change did.** Read the doctor's exit codes as it defines them, so warnings never fail a merge gate. Make `StaleProposed` an error only for a change that edits the stale ADR, because that change is about the decision and is the right moment to settle it. Surface every stale ADR where the owner already looks for open work, `hexa finish` and `hexa status`. **Recommended.**

**F. A scheduled, non-required job that opens an issue for each stale ADR.** It puts a time-driven finding on a time-driven trigger, which is right. But it needs an `issues: write` token in a repository whose workflows are read-only (`permissions: contents: read` in `ci.yml`), and it makes CI an outward-facing writer when hexa's own outward verbs (`hexa issue file`) send only on a person's `--send`. It also adds a second place to look. Not now; it can be added on top of E later if `hexa finish` turns out not to be read.

## Decision

1. **A merge gate never fails on a finding that only the date produced.** Of the doctor's findings today that is `StaleProposed` alone. Any future finding that reads the wall clock is filed as a warning, never an error, and the rule table in `hexa-cli/src/commands/adr/doctor.rs` says why beside it.

2. **`hexa adr doctor --fail-on <error|warning>`.** `warning` is the default and keeps today's contract (exit 1 on warnings only). With `error`, warnings are printed and exit 0; any error still exits 2. `--strict` is unchanged. A flag rather than a shell idiom such as `|| [ $? -eq 1 ]` in CI, so the test, the CI step and a recorded gate all say the same thing in the same words.

3. **`hexa adr doctor --since <base>` makes a stale ADR an error for the change that touches it.** A `StaleProposed` finding on an ADR whose file changed between the merge base of `<base>` and `HEAD` (read through `hexa-git`) is reported as an error, with the detail "this change edits a Proposed ADR older than 30 days: accept it, reject it, or move it to docs/analysis/". Every other `StaleProposed` finding stays a warning. Without `--since`, nothing is promoted.

4. **CI and the test read the doctor that way.**
   - The CI step "Decision registry is consistent" runs `hexa adr doctor --fail-on error`, and on `pull_request` adds `--since origin/<base_ref>`.
   - `the_repository_itself_is_consistent` runs `hexa adr doctor --fail-on error` and asserts exit 0. That file is not sealed by any spec, so it changes with the code.
   - ADR-2609151930's gate is re-recorded below the old one (its body is append-only, and the last recorded gate is the current one) with `hexa adr doctor --fail-on error` in place of `--strict`. That decision is about citations and an accepted body that does not change, which are errors; it never meant to fail on a date.

5. **`hexa finish` and `hexa status` list every stale `Proposed` ADR as an open item**, each with the commands that close it: `hexa adr accept <id>`, or a docs commit that sets `**Status:**` to `Rejected` or `Abandoned` with a reason, or moving it to `docs/analysis/` as a proposal. The doctor still prints the warning in every CI log; `finish` is where a person acts on it.

## Features

| Feature | What it does | Phase |
|---|---|---|
| `hexa adr doctor --fail-on` | Lets a gate fail on errors only, so a warning prints without blocking a merge | R1 |
| `hexa adr doctor --since` | Makes a stale Proposed ADR block the change that edits it, and no other | R1 |
| Stale decisions in `hexa finish` | Lists each Proposed ADR past 30 days with the command that settles it | R2 |

## Phases

### R1. The doctor's gate reads its own exit codes

Decisions 1 to 4: the two flags in `doctor.rs` and its command definition in `hexa-cli/src/commands/adr/mod.rs`, the CI step, the test, and ADR-2609151930's re-recorded gate.

### R2. Stale decisions are open work

Decision 5: `hexa-cli/src/commands/finish.rs` and `hexa-cli/src/commands/status.rs` read the doctor's `StaleProposed` findings.

## Consequences

- An undecided proposal no longer turns every PR red on a date. #99, and any PR like it, merges on what it changed.
- A stale `Proposed` ADR can sit longer, because nothing forces it. It is listed in `hexa finish` on every run and in each CI log, and any change that edits it has to settle it first. If that proves too quiet, option F can be added without undoing anything here.
- A PR that edits a stale ADR, even to fix a typo, must accept, reject or move it in the same change. That is deliberate: editing a decision nobody has decided is the moment to decide it.
- `--fail-on` is one more flag on a command that already has `--strict`. They compose: `--strict` promotes warnings to errors, `--fail-on` chooses which level fails.
- `hexa adr` has a verb to accept (`accept`), finish (`complete`) and replace (`supersede`) a decision, but none to reject or abandon one. Decision 5 names the docs edit until such a verb exists; adding it is a separate change.
- This does not unblock #99 today. Clearing ADR-2610281500 and ADR-2610281700 (accept, reject, or move to `docs/analysis/`; 14 and 5 files cite them, so moving needs those citations kept resolvable) or an owner bypass is still needed once. After R1 merges, it is not needed again.

## Implementation

R1 is a small change under one gate: the unit tests beside `exit_code` in `doctor.rs` for `--fail-on`, a test that `--since` promotes only the touched ADR (a temp repo with two stale ADRs and a commit that edits one), and the existing `an_id_is_not_a_prefix_of_another` suite. R2 adds a test that `hexa finish` lists a stale ADR with its closing commands.

When accepted, this moves into `docs/adrs/` with its spec (`hexa spec draft`, then the owner's `hexa spec accept`) as its gate.

**Gate:** none yet. This is a proposal, not an ADR: it moves into `docs/adrs/` when the owner accepts it, with its spec as its gate (`hexa spec verify`). It is kept out of `docs/adrs/` until then because every ADR there must record a gate and `adr.unbuilt` holds at most two (ADR-2610271110), and because a `Proposed` ADR there would itself go stale in 30 days.

## References

- gaberger/hexa#99 and its CI run 46208571474 (the deadlock).
- `hexa-cli/src/commands/adr/doctor.rs`: `detect_stale_proposed`, `RULE_TABLE`, `exit_code`.
- `hexa-cli/tests/an_id_is_not_a_prefix_of_another.rs`: `the_repository_itself_is_consistent`, `ci_runs_the_decision_checker`.
- `.github/workflows/ci.yml`: "Decision registry is consistent", "Every ADR's gate".
- ADR-012 and ADR-2026-04-27-0800 (the stale rule and the doctor; stubs).
- ADR-2609151930 (append-only accepted bodies, the citation stubs, the `--strict` gate).
- ADR-2609221830 (CI runs the doctor so a dangling citation fails the build; still true under this proposal).
- ADR-2610271110 (why proposals wait in `docs/analysis/`), commit `b400ab8`.
- ADR-2611191500 (the next to go stale, on 2026-12-20).
