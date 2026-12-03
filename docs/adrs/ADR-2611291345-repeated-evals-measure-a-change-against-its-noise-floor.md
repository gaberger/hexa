# ADR-2611291345: Repeated evals measure a change against its noise floor

**Status:** Accepted
> 2026-11-29 Accepted: the owner asked for it (G, 2026-11-29, replying to the research review that ranked repeated evals and sandboxed gates first and second: "write both ADR and accept"). Recorded by the agent that wrote it, on their behalf. Its spec is drafted by hand (no completion model was reachable), not accepted: `hexa spec accept` for it is the owner's.
> 2026-11-29 The spec was accepted on the owner's order (`fdfeea8`). Its 22 scenarios are 22 tests, written by hand from the scenarios, red at `80c6f6b` on their assertions and sealed at `d377220`.
**Date:** 2026-11-29
**Built:** E1, E2 and E3 on 2026-11-29, `6ac9a0e`, on `claude/project-thread-q2ttrm`: `eval_stats.rs` and its port, `hexa eval compare` with `--exit-code` and `--noise-floor`, `--repeat` on `hexa eval run` and `hexa bench agentic`, the cost ceiling in `--dry-run`, and `hexa eval baseline --aa`. `hexa spec verify ADR-2611291345 --prove`: 22 passed, each red at `80c6f6b`.
**Built:** hardened on 2026-11-29, `cf94a3f` to `f45708c`: `hexa harden` confirmed 21 of 23 candidate bugs across `eval_stats.rs` and `eval.rs`, and fixed 18 under the gate (the other 3 were duplicates). The fixes add 24 tests, which pass in a full workspace run. The proof so far uses a stub `claude`; no paid run against a real model has been made yet.
**Drivers:** G, 2026-11-29. A review of the AI Research Index against hexa (`hexa-research-review/techniques-for-hexa.md`, in the project's shared files) ranked this first of nine techniques: "`hexa eval` runs each scenario once, so guidance changes get merged on judgment. Running each scenario several times would show which changes really help." The owner's answer to that list: "write both ADR and accept". The technique is harness-eval's (paired, repeated, isolated runs, per-task deltas, a bootstrap interval, an A/A run for the noise floor, CI exit codes); AREX-2's ablation, where the harness added 39 points against 13.6 from training, is why hexa, whose product is largely a harness, needs it.
**Supersedes:** none. Extends ADR-2611160910 (an eval of how models use hexa) and `hexa bench agentic`; leaves ADR-2611160910's scenario format and scoring rules unchanged.

## Context

- **hexa's product is largely a harness.** AGENTS.md, the CLAUDE.md template (`hexa-cli/assets/templates/claude-md-hexa-section.md`), the embedded skills under `hexa-cli/assets/skills/`, and the hook text in `hexa-cli/src/commands/hook/` decide how a model uses hexa. A change to any of them changes the product, and today nothing says whether it helped.
- **The instrument exists and takes a sample of one.** `hexa eval run` runs each scenario in `evals/hexa-usage/` once and scores the transcript for outcome, process, bypasses, refusals, turns and cost (ADR-2611160910; `hexa-exec/src/usage_eval.rs`, `hexa-core/src/domain/usage_eval.rs`). `hexa eval report --against` prints raw deltas (`delta_f` and `delta_i` in `hexa-cli/src/commands/eval.rs`). ADR-2611160910's own consequences, and `evals/hexa-usage/baselines/README.md`, say it: "One run per scenario, so a difference of one scenario is noise until it repeats."
- **So a guidance change lands on judgment.** PR #98 (AGENTS.md wording) is one.
- **`hexa bench agentic` has no repeat either.** CLAUDE.md says to choose `react_models` "empirically with `hexa bench agentic`, never from a leaderboard", and a single run per fixture cannot separate two models that are close.
- **A model's run is not deterministic.** The same binary, model and scenario give different transcripts. The only way to tell a change from that variation is to measure the variation: run the unchanged harness against itself (an A/A run) and treat any delta inside that band as noise.
- **Real runs cost money and are opt-in** (ADR-2611160910 §5). The first baseline cost $0.69 for 8 scenarios on one model, so five runs each is about $3.50 per model per side of a comparison.

## Decision

1. **`hexa eval run --repeat <N>` runs each scenario N times.** N defaults to 1, which is today's behaviour. Each run starts from a fresh temporary repository built from the fixture, as a single run does now. The result file keeps every run: each scenario's row gains `runs`, a list of the per-run numbers ADR-2611160910 §1 defines, and the row's own numbers become the aggregate (outcome as a pass rate, process as the mean, bypasses and refusals as totals, turns and cost as means). A result file written before this decision reads as N = 1. An N below 1 or above 20 is refused with the code `bad-repeat`.

2. **`hexa bench agentic --repeat <N>` does the same for each fixture and arm**, with the same result shape, so a model choice made with it is a comparison of distributions, not of two single runs.

3. **`hexa eval compare <a> <b>` compares two result files scenario by scenario.**
   - Runs are paired by scenario name. A scenario in only one file is listed as `unpaired` and is not compared.
   - For each paired scenario it reports the delta of the pass rate, the mean process score, the mean turns and the mean cost, each with a 95% bootstrap interval made by resampling each side's runs with replacement (2,000 resamples by default, `--resamples`).
   - The overall row does the same over every paired scenario, resampling scenarios and then runs.
   - The bootstrap is seeded from the two files' contents, so the same two files always give the same numbers.
   - It prints JSON when stdout is not a terminal or `--json` is given, and a table otherwise. Errors carry `code`, `message`, `hint`, `field` and `retryable`.

4. **The noise floor is measured, not assumed.** `hexa eval baseline --aa --repeat <N>` runs the same binary and model twice, compares the two runs as decision 3 does, and writes the result as `evals/hexa-usage/baselines/noise-floor-<model>.json`: for each scenario and overall, the band for each measure, which is the larger of the two ends of the A/A interval in absolute value. A noise floor names the binary, the model, N and the date it was measured, and is committed beside the baselines.

5. **Each delta gets one verdict.** `compare` reads the noise floor for the model of `<b>` when one exists, or the one `--noise-floor <file>` names.
   - `noise`: the interval includes zero, or the delta's absolute value is inside the band.
   - `better` or `worse`: the interval excludes zero and the delta is outside the band. For turns and cost, lower is better.
   - `insufficient`: either side has fewer than 2 runs for the scenario. An interval from one run is not an interval.
   - With no noise floor, the band is zero and the output says `no-noise-floor`, so a reader knows the interval alone decided.

6. **`compare --exit-code` is a gate, and a vacuous one fails.** It exits 1 when any paired scenario's outcome or process is `worse`, or the overall process is `worse`; and 1 with the code `too-few-runs` when every paired scenario is `insufficient` or no scenario is paired. A comparison that could not have found a regression is not a pass.

7. **The statistics are a pure function in `hexa-core/src/domain/eval_stats.rs`, reached through `hexa-core/src/ports/eval_stats.rs`.** `compare(a: &[ScenarioRuns], b: &[ScenarioRuns], floor: Option<&NoiseFloor>, resamples: u32, seed: u64) -> Comparison`, with its own small seeded generator. Nothing in it reads a file, the clock, the operating system's randomness or a model. `hexa-cli/src/commands/eval.rs` and `hexa-cli/src/commands/bench.rs` read the files and call it.

8. **What it costs is said before it is spent.** `hexa eval run --repeat N --dry-run` prints the number of runs and the ceiling (`N × scenarios × budget_usd`), and a real run checks hexa's daily budget (`inference.budget_usd_per_day`) before every run, not every scenario, counting what the run has already spent. Nothing in CI runs a model: a pull request that changes AGENTS.md, the CLAUDE.md template, a skill or hook text may carry a `hexa eval compare --exit-code` result as its evidence, and the person decides whether it must.

## Phases

### E1. The statistics and the comparison

Decisions 3, 5, 6 and 7: `eval_stats.rs`, its port, and `hexa eval compare` over result files, with old one-run files read as N = 1.

### E2. Repeats

Decisions 1, 2 and 8: `--repeat` on `hexa eval run` and `hexa bench agentic`, the result shape with `runs`, and the cost ceiling in `--dry-run`.

### E3. The noise floor

Decision 4: `hexa eval baseline --aa`, the committed noise-floor files, and `compare` reading them.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Repeated eval runs | Runs each eval scenario or bench fixture several times and keeps every run | E2 |
| Eval comparison | Says, scenario by scenario, whether a change made hexa better, worse or made no difference beyond noise | E1 |
| Noise floor | Measures how much results move when nothing changed, so a smaller move is called noise | E3 |
| Eval regression gate | Fails when a change makes any scenario measurably worse, and when too few runs were made to tell | E1 |

## Consequences

- A change to hexa's guidance can show it helped. The verdict is only as good as the scenarios (ADR-2611160910's consequence stands), and a scenario where every run passes says nothing about outcome; process, turns and cost still move.
- A comparison costs N times a single run. N = 5 on the current eight scenarios is about $3.50 per side per model, and an A/A floor costs two sides. The cost is printed first and bounded by the daily budget.
- The noise floor goes stale as hexa changes. It names the binary it was measured with, and remeasuring it is a person's call.
- `hexa bench agentic` results become comparable across models, which is what CLAUDE.md's "choose empirically" rule needed.
- Technique 3 of the research review (handing a failed attempt forward to the next model) and later changes to the do-loop can be measured with this, on pass rate and cost per solved task.

## Impact Analysis

Decision type: add. No artifact is deleted or restructured.

| Artifact | Change | Blast radius |
|---|---|---|
| `hexa-cli/src/commands/eval.rs` | `--repeat`, `compare`, `baseline --aa`; the result file gains `runs` | MEDIUM: old result files must still read (decision 1) |
| `hexa-cli/src/commands/bench.rs` | `--repeat` on `agentic` | LOW |
| `hexa-core/src/domain/eval_stats.rs`, `hexa-core/src/ports/eval_stats.rs` | new | LOW: new files, each in a layer |
| `evals/hexa-usage/baselines/` | noise-floor files and a README section | LOW |

Build gates for every phase: `cargo check --workspace`, `cargo test --workspace`, `hexa analyze . --grade A+ --exit-code`.

## Not decided here

- Running a model in CI. Real runs stay a person's choice (ADR-2611160910 §5).
- Which scenarios to add. More scenarios make the verdict better; that is work on `evals/hexa-usage/`, not on this verb.
- Optimising prompts against the score (DSPy and the like). This decision makes a trustworthy score exist; using it to search is later.

## Implementation

The three phases above, in order: E1 can be built and tested on the committed baselines with no model run, E2 needs one paid run to prove, E3 needs two.

## References

- ADR-2611160910: the eval, its scenario format, scoring and the opt-in rule this builds on.
- `evals/hexa-usage/baselines/README.md`: the one-run caveat.
- The research review, technique 1: harness-eval, AREX-2 and Together's Hurdle, as summarised in the AI Research Index (as of 2026-11-27).
- ADR-2611291346: confinement of the code a gate runs; an eval run is one of the paths it covers.

## Gate

`hexa spec verify ADR-2611291345`.
