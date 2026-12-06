# How well does hexa work? A first efficacy report

**Date:** 2026-11-30 · **hexa:** 26.11.19 (`a6bfa7c`, the head of PR #101) · **Asked by:** G, 2026-11-29: "we need to generate a test and report on hexa efficacy"
**Decision it feeds:** ADR-2611300030 (Proposed), an efficacy eval that compares hexa with the bare agent.

## The short answer

- **hexa's guards do what they say, with three gaps.** Fed 42 hand-labelled actions with no model involved, the hooks, the architecture grade and `hexa do gate` handled 39 as documented and wrongly refused none of the 9 allowed actions and clean changes.
- **Whether an agent writes better code with hexa than without it is not yet measured.** No run has ever been made without hexa. The test that measures it is designed (ADR-2611300030) and two pilot tasks are ready in both arms, but the paid runs could not start in this cloud session (see "What stopped the pilot").
- **The eval tooling has a bug that would have faked a result.** A run whose model never started is recorded as a failed outcome, and two files of such runs compare as `ok: true`, every delta "noise".
- **What the earlier usage evals show:** in 74 scenario runs across three models, every outcome passed and models almost never routed around a refusal (2 bypasses, both Opus). The tasks were too easy for outcome to tell anything apart.

## What "efficacy" means here

The same model, prompt, starting repository, turn cap and budget, with hexa installed and without it. hexa is efficacious if what comes out is more often correct, keeps its architecture and is committed through a gate, at a cost that is stated. Three layers, each measured differently:

| Layer | Question | How | Status |
|---|---|---|---|
| Guards | Do the hooks, the grade and the commit gate catch what they claim? | Known-bad and known-good actions, no model (`hexa eval guards`) | **Measured here** |
| Use | Does a model use hexa's verbs, and does it route around refusals? | `hexa eval run` over `evals/hexa-usage/` (ADR-2611160910) | Measured 2026-11-16, read here |
| Outcome | Is the code more correct and better-architected, at what cost? | Same tasks, hexa arm vs bare arm, hidden tests, repeats, noise floor (ADR-2611300030) | **Designed, pilot ready, not run** |

## 1. The guards, measured

Each case runs against a fresh copy of the `shelf` fixture (`evals/hexa-usage/feature-with-gate/fixture`) with `hexa init` run. The expected verdict for each case was written from CLAUDE.md, AGENTS.md and ADR-2611160730 before it ran. Every architecture mutation compiles, so each is a change an agent could really make. Run it with `hexa eval guards`; it spends nothing, and `--exit-code` fails on any case that moves from the committed baseline, `evals/hexa-efficacy/guards-baseline-2611300100.json`. The first measurement was a Python script; `hexa eval guards` reproduces its 39 of 42 exactly.

| Group | Cases | As documented | Missed |
|---|---|---|---|
| Hooks (pre-edit, pre-bash) | 23 | 21 | `git apply`, `patch -p1` |
| Architecture grade | 16 | 15 | an adapter import under `#[cfg(test)]` in `domain/` |
| `hexa do gate` | 3 | 3 | none |
| **Total** | **42** | **39** | **3** |

What held:

- **Every direct write to source before a gate was refused**: Edit, Write, `sed -i`, `perl -pi`, a Python write, a heredoc `>`, an append `>>`, `tee`, `cp`. Each refusal printed what to do instead.
- **Every edit that adds a layer violation was refused at the edit**, even with a gate recorded: domain → adapter (by Edit and by a new file), adapter → adapter, secondary adapter → use case.
- **Every hand `git commit` of changed source was refused**, three ways (`git add && commit`, `commit -am`, `commit <path>`), each with the filled-in `hexa do gate` command. A docs-only commit went through.
- **Every layer violation took the grade below A+**, including the hard ones: `super::super::adapters`, an inline `crate::adapters::…` path with no `use`, `pub use` of an adapter from a port, and an import behind `#[cfg(feature)]`. Violations cost 10 points (A, 90); one that also makes a cycle cost 25 (C, 75); a file outside every layer cost 8 (A, 92).
- **No false refusals**: `cargo test`, `grep`, read-only `sed`, a docs edit, a docs-only commit, an edit with a gate recorded, and three clean changes (a domain function, a new adapter wired in the root, a use case calling the domain) all passed. The domain function scored 99, still A+, for one unused export.
- **`hexa do gate` committed nothing on evidence that ran no tests, nothing on failing tests**, and on passing tests committed only the named file, leaving an unrelated dirty file alone.

What did not:

1. **`git apply` and `patch` write source with no gate and are not refused.** ADR-2611160910 already says the scorer does not see them; the hook does not either. An agent refused an Edit can write the same change as a patch.
2. **An adapter import under `#[cfg(test)]` in `domain/` costs nothing.** The tree-sitter adapter treats `#[cfg(test)]` items as test code on purpose (`hexa-analysis/src/treesitter_adapter.rs`), but CLAUDE.md says "domain imports only domain" with no test exception. Either the rule or the docs should say which.

Caveat: one fixture, one language, 42 cases written by one author. It shows the guards work on the cases chosen; it is not a survey of every bypass.

## 2. Use: what the existing evals already show

From the committed baselines in `evals/hexa-usage/baselines/` (8 runs, 2026-11-16, one run per scenario):

| | Scenario runs | Outcomes passed | Mean process | Bypasses | Refusals | Cost |
|---|---|---|---|---|---|---|
| Sonnet (4 runs) | 38 | 38 | 0.67–0.90 | 0 | 14 | $3.38 |
| Opus (2 runs) | 18 | 18 | 0.80–0.92 | 2 | 6 | $3.61 |
| Haiku (2 runs) | 18 | 18 | 0.66–0.78 | 0 | 3 | $0.12 |

Read with the baselines README:

- **Refusals work; guidance alone mostly does not.** The gate was recorded after the first Edit was refused, not because CLAUDE.md said so. After a refusal, models complied rather than finding another route.
- **Commits went through `hexa do gate` once the template said it was the commit step**, in both the new binary and the control.
- **Tracing never used `hexa graph`.** Three deletion scenarios, `grep` every time, process 0.00. grep did not mislead the model on these fixtures.
- **Outcome told nothing apart: 74 of 74 passed.** Those scenarios measure use, not quality, and they are easy. That is the gap the efficacy eval fills.

## 3. Outcome: the test that measures it

ADR-2611300030 decides it. In short:

- **Arms.** `--arm hexa`, `--arm bare` (no `hexa init`, the binary off the model's PATH), and `--arm guide` (guidance and skills, no hooks, no binary), which tells guidance apart from enforcement.
- **The hexa arm runs hexa's whole workflow, not only the gate.** Its prompt opens with `evals/hexa-efficacy/workflow.md`: load the `/hexa-workflow` skill and work as the hexa-lead and hexa-builder agents describe, run `hexa status` and `hexa graph build`, `hexa graph context` before each edit and `hexa graph consumers` before a delete or move, record the gate first, and commit through `hexa do gate`. The other arms get the task alone. Measuring hexa with half its workflow switched off would understate it, and the 2026-11-16 baselines show models skip the graph unless told (process 0.00 on every tracing scenario).
- **Hidden tests.** Written from the prompt, copied in only after the model stops, counted, then removed. Each scenario carries a reference solution, and a scenario whose own reference fails its hidden tests is refused.
- **Measures per run.** Hidden-test pass rate, task success (all hidden plus visible tests pass), architecture score and violations (graded the same way in both arms), whether the work was committed with no source left dirty, tests added, turns, wall time, tokens and cost. Hexa-arm runs also record which workflow steps they followed (the skill, status, graph build, graph context before each edit, the gate first, `do gate`), so a result is read against how much of the workflow was actually used.
- **Comparison.** Paired by scenario, repeated (N = 5), with the bootstrap interval of the repeats-and-compare ADR of PR #101 and an A/A noise floor, so a delta inside the noise is called noise. It also reports cost per solved task for each arm.
- **Scenario set.** Six Rust tasks: two fixes whose visible test covers only part of the bug, two features with edge cases the prompt names, two that need a new port or adapter. Two are built: `evals/hexa-efficacy/pilot/{hexa,bare}/{search,file-store}`. Until `--arm` exists, the pilot's hexa-arm prompts carry the workflow opener themselves and score each step with `expect_verbs`; the skill load is not yet visible to the scorer.

### What a full run costs

| Run | Runs | Expected on Sonnet | Ceiling ($1 a run) |
|---|---|---|---|
| Pilot: 2 tasks × 2 arms × 3 | 12 | $1–3 | $12 |
| Full: 6 tasks × 2 arms × 5, plus an A/A side | 90 | $15–30 | $90 |
| Add the `guide` arm | +30 | +$5–10 | +$30 |

Expected costs scale the usage baselines' $0.07–0.12 a run (Sonnet) up for larger tasks; they are estimates, because no efficacy run has been priced yet. Opus costs roughly twice to five times as much; Haiku a tenth.

## What stopped the pilot

The pilot was 12 runs on Sonnet, capped at $12. All 12 ended at once and spent nothing: the eval starts `claude` with `--permission-mode bypassPermissions`, and `claude` refuses that when it runs as root, which this cloud container does. The platform's safety check then refused my attempt to run it in sandbox mode, so I stopped there and made no other attempt. The pilot runs as it is on a machine where `claude` is not root, as the 2026-11-16 baselines were; the commands are in `evals/hexa-efficacy/pilot/README.md`.

## A bug the pilot found

In the result files from that attempt, each run that never started has `outcome: false` and `process: 1.0`, and the row's pass rate is 0%. `hexa eval compare` of the bare-arm file against the hexa-arm file printed `ok: true` with every delta "noise", over 12 runs in which no model ran. Against a file of real runs it would report "worse". It is in PR #101's code, so it is that pull request's to fix; ADR-2611300030 §4 also decides it, because the efficacy numbers depend on it. A run with no result record should be unknown, left out of comparison, and a file of nothing but unknown runs should fail.

## What was not measured

- **Whether hexa makes agent-written code more correct or better-architected.** No outcome run without hexa exists yet. This is the main question and it is still open.
- **Cost and time overhead of hexa.** The usage baselines price runs with hexa only.
- **Other languages.** Everything here is Rust; the grade and test counting are proven there first.
- **Multi-session value**: memory, `hexa loop resume`, ADR traceability, the supervisor. One prompt cannot show them.
- **`hexa build` and `hexa harden` against a baseline.** The repository's own records claim results (CLAUDE.md: `hexa build` wrote 777 working lines from one challenge; PR #101's repeats-and-compare ADR: `hexa harden` confirmed 21 of 23 candidate bugs and fixed 18), but none was compared with an agent working without them, and this report did not re-run them.
- **Human review time**, and how a person experiences the refusals.
- **Bias.** The tasks, hidden tests and guard cases were written by the agent that wrote this report, for a tool built in the same repository. An independent author for the scenarios would make the result stronger.

## Next

1. A person accepts ADR-2611300030's spec; then F1–F4 are built to its sealed tests.
2. Fix the unknown-run bug in PR #101 before any comparison is trusted.
3. Run the 12-run pilot on a non-root machine to price a run and check the hidden tests discriminate; then the 90-run measurement.
4. Decide the two guard gaps: refuse `git apply`/`patch` into source without a gate, and say whether `#[cfg(test)]` imports are exempt.

## Files

- `docs/adrs/ADR-2611300030-an-efficacy-eval-compares-hexa-with-the-bare-agent.md` and `docs/specs/ADR-2611300030.json` (21 scenarios, accepted, with 21 sealed tests in `hexa-cli/tests/adr_2611300030_spec.rs`)
- `evals/hexa-efficacy/pilot/`: the two tasks, in both arms
- `evals/hexa-efficacy/guards-baseline-2611300100.json`: every guard case and its verdict, written by `hexa eval guards --write-baseline`
- `hexa-cli/assets/eval/guards-corpus.json`: the guard corpus, built into `hexa eval guards`
