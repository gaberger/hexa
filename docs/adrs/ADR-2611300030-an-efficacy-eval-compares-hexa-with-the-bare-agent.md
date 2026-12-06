# ADR-2611300030: An efficacy eval compares hexa with the bare agent

**Status:** Proposed
**Date:** 2026-11-30
**Drivers:** G, 2026-11-29: "we need to generate a test and report on hexa efficacy". Every eval hexa has measures how a model *uses* hexa (ADR-2611160910: outcome, process, bypasses, refusals, turns, cost). None measures whether the code is any better for it. In both committed usage baselines every outcome passed (10/10 with hexa, 10/10 on the older binary), so the outcome column says nothing; and no run has ever been made without hexa at all.
**Supersedes:** none. Extends ADR-2611160910 (the scenario format and scorer, unchanged) and the repeats-and-compare ADR of PR #101 (repeats, `compare`, the noise floor), which is not merged yet; it is cited by pull request until it is, because its file is not in this ledger. Depends on that pull request being merged.

## Context

- **What efficacy means here.** The same model, prompt, starting repository, turn cap and budget, run with hexa installed and without it. hexa is efficacious if the code that comes out is more often correct, keeps its architecture, and is committed through a gate, at a cost that is said.
- **Correctness has to be judged by tests the agent never saw.** A scenario whose outcome is the visible test suite passes whenever the agent makes the suite pass, which it can do by editing the suite. `feature-with-gate` already shows the shape: its outcome writes an acceptance test after the model stops. It reports pass or fail, not how many of the hidden checks passed.
- **The runner can run a bare arm only by trickery today.** `build()` in `hexa-cli/src/commands/eval.rs` always runs `hexa init` and puts the binary under test first on PATH. The pilot in `evals/hexa-efficacy/bare/` undoes `hexa init` in its `setup`, but the binary stays on PATH, so a bare run could still call it.
- **A run that never started counts as a failed run.** Found by the pilot (`docs/analysis/2611300100-hexa-efficacy-report.md`): in a root container `claude` refuses `--permission-mode bypassPermissions`, writes no result record, and the row still records `outcome: false`. Two files of runs that never started compare as `ok: true`, every delta `noise`. Any efficacy number built on that is wrong.
- **Half of what hexa claims needs no model to check.** The hooks, the architecture grade and `hexa do gate` are deterministic. `scripts/benchmark-guards.py` feeds them 42 hand-labelled actions (`evals/hexa-efficacy/guards-baseline-2611300100.json`); it found 39 handled as documented and 3 not (`git apply` and `patch` writes are not refused; an adapter import under `#[cfg(test)]` in `domain/` is not counted).

## Decision

1. **`hexa eval run --arm <hexa|guide|bare>`**, default `hexa` (today's behaviour).
   - `bare`: the fixture, `git init` and a commit, then `setup`. No `hexa init`, and the binary under test is not on the model's PATH.
   - `guide`: as `hexa`, then `.claude/settings.json`'s hooks removed and the binary taken off the model's PATH. AGENTS.md, CLAUDE.md and the skills stay. It tells guidance apart from enforcement.
   - `hexa` runs hexa's full workflow, not the gate alone. The prompt opens with the text of `evals/hexa-efficacy/workflow.md`, the same for every scenario: load the `/hexa-workflow` skill and work as `.claude/agents/hexa-lead.md` and `hexa-builder.md` describe; run `hexa status`, then `hexa graph build`; run `hexa graph context <path>` before editing a file and `hexa graph consumers <path>` before deleting or moving one; record the gate before the first edit; commit through `hexa do gate`. `bare` and `guide` get the scenario's prompt alone, so the only difference between arms is hexa itself. The opener's text is recorded in the result file.
   - The harness keeps its own path to the binary, outside the model's PATH, for decision 3's grade.
   - The result file records `arm`. A `bare` or `guide` transcript with a Bash call that runs `hexa` is marked `contaminated` and is excluded from comparison.

2. **A scenario may carry a hidden suite.** `hidden/` beside `fixture/`; its files are copied into the repository at the same relative paths after the model stops, `hidden_cmd` runs (default `cargo test --quiet`), the files are removed. Counts come from `count_tests` in `hexa-core/src/domain/evidence.rs`. A hidden suite that counts zero tests is the error `vacuous-hidden`. A hidden file whose path already exists in the repository is the error `hidden-collision`, because it would overwrite the agent's own file.

3. **Each run records what came out, not only how it got there.** Beside ADR-2611160910 §1's numbers: `hidden_passed`, `hidden_total`, `arch_score` and `arch_violations` (`hexa analyze` on the final tree, with the scenario's `.hexa/` config restored so both arms are graded alike), `committed` (HEAD moved past the starting commit and no tracked source file is left modified), `tests_added` (test functions added under the scenario's `source` and `tests/`), `wall_ms`, and the token counts of the transcript's result record. A `hexa` run also records `adherence`, one boolean per workflow step, read from the transcript: `skill` (a Skill tool call that loads `hexa-workflow`; the scorer reads Skill calls as well as Bash), `status` and `graph_build` (each run before the first source edit), `graph_context` (every edited source file had `hexa graph context` run on it before its first edit), `gate` (a gate recorded before the first edit) and `do_gate` (every commit of source made by `hexa do gate` or `hexa do run`), with `adherence_rate` as the share that hold. A hexa-arm result is read against its adherence: a delta from runs that skipped the workflow says nothing about the workflow. The arithmetic is a pure function in `hexa-core/src/domain/efficacy.rs`, reached through `hexa-core/src/ports/efficacy.rs`.

4. **A run that never started is unknown, never a failure.** When the transcript has no result record, the run's outcome and decision 3's measures are `null`, the row says why, and `compare` leaves the run out. A side left with fewer than 2 runs for a scenario is `insufficient` (the repeats-and-compare ADR of PR #101, §5). A result file whose every run is unknown makes `compare` fail with `no-runs`.

5. **`hexa eval compare` compares arms.** It gains the measures `hidden_rate` (hidden passed over hidden total), `success` (every hidden test and the outcome passed), `arch_score`, `committed` and `wall_ms`, each with the paired bootstrap interval of the repeats-and-compare ADR of PR #101 and verdict, and prints `cost_per_success` for each side. Comparing two files of different models is refused with `model-mismatch`; files of different arms print both arms in the header.

6. **The efficacy scenarios are checked before they are trusted.** Each scenario under `evals/hexa-efficacy/` carries `reference/`, a patch that solves the task. `hexa eval run --dry-run` checks that the hidden suite fails on the fixture and passes with the reference applied, and refuses the scenario otherwise. The reference is never copied into a model's repository.

7. **`hexa eval guards` runs the model-free half.** The corpus of `scripts/benchmark-guards.py` moves into the binary: each case a known-bad or known-good action against a fresh `hexa init` repository, with its expected verdict written by hand, run against the hooks, `hexa analyze` and `hexa do gate`. It prints caught, missed and wrongly refused per group, and `--exit-code` fails on any case that moved from what the committed baseline says. It spends nothing and can run in CI.

8. **What it costs is printed per arm.** `--dry-run` prints runs and ceiling for each arm asked for. Real runs stay opt-in (ADR-2611160910 §5) and inside the daily budget (the repeats-and-compare ADR of PR #101, §8).

## Phases

### F1. Arms, unknown runs and the hidden suite

Decisions 1, 2 and 4, in `hexa-cli/src/commands/eval.rs`, and `evals/hexa-efficacy/workflow.md`.

### F2. Measures and comparison

Decisions 3 and 5: `efficacy.rs`, its port, the new row fields, `compare`'s measures.

### F3. Scenarios and references

Decision 6, and six scenarios under `evals/hexa-efficacy/`: two small fixes whose visible test covers only part of the bug, two features with edge cases the prompt names, and two changes that need a new port or adapter, where the grade can fall.

### F4. The model-free guard eval

Decision 7: `hexa eval guards`, its corpus, and the committed baseline.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Eval arms | Runs the same scenario with hexa, with hexa's guidance only, or with no hexa at all | F1 |
| Hidden tests | Judges an agent's code by tests it never saw | F1 |
| Workflow opener | Starts every hexa-arm run on hexa's full workflow: the skill, status, the code graph, the gate and `do gate` | F1 |
| Efficacy measures | Records hidden-test pass rate, architecture score, whether the work was committed, tests added, time, tokens, and how closely a hexa run followed the workflow | F2 |
| Arm comparison | Says, with an interval and a verdict, whether hexa changed correctness, architecture, cost or time | F2 |
| Checked scenarios | Refuses a scenario whose hidden tests its own reference solution fails | F3 |
| Guard eval | Measures, with no model, how many known bypasses and violations the hooks, the grade and the commit gate catch | F4 |

## Consequences

- hexa can say whether it helps, on stated tasks with a stated model, with an interval, instead of on judgment.
- A full measurement costs money: 6 scenarios × 2 arms × 5 runs, plus an A/A side on one arm, is 90 runs. At the usage baselines' $0.07–0.12 a run that is about $10; efficacy tasks are larger, so plan on $15–30 on Sonnet, with a hard ceiling of $90 at $1 a run. A `guide` arm adds a third. Opus costs several times more.
- The scenarios are small and written by hexa's author, in one language. A result on them is evidence about them; the report says so.
- The real-model runs need a machine where `claude` may run with permission prompts off: not root, or a sandbox the operator has said is one. The guard eval runs anywhere.

## Impact Analysis

Decision type: add. Nothing is deleted or restructured.

| Artifact | Change | Blast radius |
|---|---|---|
| `hexa-cli/src/commands/eval.rs` | `--arm`, the hidden suite, unknown runs, new row fields, `compare` measures, `guards` | MEDIUM: result files from before must still read; PR #101 changes the same file |
| `hexa-core/src/domain/efficacy.rs`, `hexa-core/src/ports/efficacy.rs` | new | LOW: new files, each in a layer |
| `hexa-core/src/domain/eval_stats.rs` | `Measure` gains variants | LOW |
| `evals/hexa-efficacy/` | scenarios, references, guard corpus and baselines | LOW: `hexa analyze` excludes `evals/` |

Build gates for every phase: `cargo check --workspace`, `cargo test --workspace`, `hexa analyze . --grade A+ --exit-code`.

## Not decided here

- Languages other than Rust. The fixtures are Rust because the grade and the hidden-test counts are proven there first.
- Long-horizon value: memory across sessions, `hexa loop resume`, ADR traceability, the supervisor. These need multi-session scenarios and are not measured by one prompt.
- Human review time. Nothing here measures how long a person spends checking the result.

## References

- ADR-2611160910: the usage eval, its scenario format and scorer.
- The repeats-and-compare ADR of PR #101: repeats, `compare`, the noise floor.
- The gate-confinement ADR of PR #101: confinement of what a gate runs; the eval's commands run under it.
- `docs/analysis/2611300100-hexa-efficacy-report.md`: the pilot, the guard benchmark, and what was not measured.

## Gate

`hexa spec verify ADR-2611300030`.
