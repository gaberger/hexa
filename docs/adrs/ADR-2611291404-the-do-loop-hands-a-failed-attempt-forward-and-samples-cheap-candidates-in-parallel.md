# ADR-2611291404: The do-loop hands a failed attempt forward, and samples cheap candidates in parallel

**Status:** Accepted
> 2026-11-29 Accepted: the owner asked for it (G, 2026-11-29: "write both ADR and accept" for the first two research techniques, then "Do all of them" for the other seven). Recorded by the agent that wrote it, on their behalf. Its spec is drafted by hand (no completion model was reachable), not accepted: `hexa spec accept` for it is the owner's.
**Date:** 2026-11-29
**Built:** C1 and C2 on 2026-12-01, `dd75ea5`, on `claude/research-adrs-unbuilt` (PR #109). Red at `3a036b6`, sealed at `4b60b9e`; `hexa spec verify --prove` finds each scenario red there. The gated commit ran 216 tests, the 20 scenarios among them. Confined on this container, `hexa spec verify` passes 19: S01 stops at its fixture's first `git commit`, which the container's global git config signs through a helper the confinement cannot reach; it passes unconfined and in the gate. Architecture grade A+ 100/100. No run against a real model has been made yet, and the defaults are unmeasured (decision 7).
**Drivers:** G, 2026-11-29. A review of the AI Research Index against hexa (`hexa-research-review/techniques-for-hexa.md`, in the project's shared files) ranked failure-aware escalation third and parallel sampling with a consensus pick fifth, and said they pair: "sample cheap in parallel first, escalate with a handoff only if none pass." Asked about the seven techniques after the first two, the owner said: "Do all of them". The sources are NeMo Switchyard's stage router (escalate on the agent's recent tool failures), AgentBaton (hand a long task from one model to another, once), AREX-2 (trajectories that keep their failed rounds), NCM's minimum-Bayes-risk pick among many cheap samples, and the QB2 guide's eight agents batched on one box, as the AI Research Index summarises them.
**Supersedes:** none. Changes how `react_execute_best_of_n` walks its candidates; leaves the evidence gate, the tiers and `react_models` as they are.

## Context

- **The cascade restarts each candidate from nothing.** `react_execute_best_of_n` (`hexa-exec/src/direct_react.rs`) walks the configured `react_models` in order. Each candidate starts from a fresh seed (`react_attempts`), so when the local model fails after up to 40 steps, the frontier delegate (`claude_attempts`) starts with none of what it learned: not the evidence output, not the diff it tried, not the files it read.
- **Escalation happens only at the end.** A candidate stops at `max_steps` or at the no-progress guard (`NO_PROGRESS_LIMIT`). A model that has failed the same test four times in a row still spends its remaining steps.
- **The pattern exists one level down.** The single-edit path feeds `prior_error` to its next attempt (`direct_exec.rs`). It does not cross candidates.
- **Best-of-N is sequential, across different models, and stops at the first pass** (`select_best_of_n`). It never samples the same cheap model several times, and when more than one candidate would pass there is no way to prefer the patch most candidates agree on.
- **The pieces for parallel candidates exist.** Each run can have its own worktree (ADR-2606071323), the resource governor (`hexa-exec/src/resource_governor.rs`) knows what the machine can run, and `compress.rs` already makes gists of observations.
- **Neither change can be judged on one run.** ADR-2611291345 (repeated evals) is what lets `hexa bench agentic` say whether either helped.

## Decision

1. **A candidate stops early on a stage signal, and says which.** `react_attempts` ends a candidate, before `max_steps`, on the first of:
   - `failed-calls`: K tool calls in a row that failed (default 4, `inference.escalate.failed_calls`);
   - `same-failure`: the evidence command failed twice with the same failure, compared as a fingerprint of its output with numbers, paths under the run's temporary directory and timings removed;
   - `no-progress`: the existing guard.
   The candidate's result carries `escalated: <signal>`, and the next candidate starts.

2. **The next candidate starts with a handoff from the one that failed.** A `Handoff` holds the evidence command and the tail of its last output, the diff the candidate attempted, the files it read and the files it touched, the signal that stopped it and the steps it used. It is built by a pure function, `handoff_from(attempt, caps) -> Handoff`, in `hexa-core/src/domain/handoff.rs`, reached through `hexa-core/src/ports/handoff.rs`, with a byte cap on each part (defaults: 4 KB of output, 8 KB of diff, 50 paths). The next candidate's first message carries it as a block marked as the previous attempt's record: data to learn from, never instructions. The react candidates and the frontier delegate both receive it.

3. **The tree still starts clean.** The worktree is reset between candidates as it is now. The handoff carries the attempted diff as text; the next candidate is never handed the previous candidate's tree.

4. **`hexa do run --samples <N>` runs N candidates of the first configured model in parallel.** N is 1 to 8, default 1 (today's behaviour). Each sample runs in its own worktree, under the resource governor, which may run fewer at once and says so. Only samples whose evidence gate passes are candidates for the pick. An N outside 1 to 8 is refused with the code `bad-samples`.

5. **Among passing samples, the one most of them agree with is picked.** `pick_consensus(&[CandidatePatch]) -> usize` in `hexa-core/src/domain/consensus.rs`, reached through `hexa-core/src/ports/consensus.rs`: each patch's changed lines are normalised (whitespace, line order within a hunk kept), similarity is the Jaccard index of the changed-line sets, and the pick is the patch with the highest total similarity to the others (minimum Bayes risk with that similarity). Ties go to the smallest diff, then the lowest sample number. One passing sample is picked alone. The function is pure: no file, clock, randomness or model.

6. **Sample first, then escalate with a handoff.** When `--samples` is above 1 and no sample passes, the next model in `react_models` starts with a handoff from the failed sample whose last evidence reported the fewest failed tests (as the test-runner parser counts them), ties to the lowest sample number. With `--samples 1`, decision 2 applies between every pair of candidates.

7. **Every run records what happened, and defaults change only on a measurement.** The run record (`~/.hexa/runs/`) gains `escalated`, `handoff_bytes`, `samples`, `passing_samples` and `picked`. The defaults of decisions 1 and 4 change only when `hexa bench agentic --repeat` (ADR-2611291345) shows a better pass rate or cost per solved task outside the noise floor.

8. **No model is named.** The candidates are `react_models` from `.hexa/project.json`, as now; this decision names none, so founding goal G1 is untouched.

## Phases

### C1. Stage signals and the handoff

Decisions 1, 2, 3, 7 (the escalation fields) and 8.

### C2. Parallel samples and the consensus pick

Decisions 4, 5, 6 and 7 (the sample fields).

## Features

| Feature | What it does | Phase |
|---|---|---|
| Early escalation | Stops a model that keeps failing the same way and moves to the next one instead of spending its whole step budget | C1 |
| Failed-attempt handoff | Gives the next model the last test output, the diff tried and the files touched, so it does not start from nothing | C1 |
| Parallel samples | Runs the cheap local model several times at once and keeps only the attempts whose gate passes | C2 |
| Consensus pick | Picks, among passing attempts, the patch the others agree with most | C2 |

## Consequences

- The frontier model, when it is reached, starts from the local model's evidence, which should raise its pass rate and lower its cost; whether it does is measured, not assumed (decision 7).
- A handoff carries the evidence output into a prompt, which the evidence gate already does for the candidate that produced it. Under ADR-2611291346 that output comes from a confined run with no inherited credentials.
- Parallel samples use more of the machine at once. The resource governor bounds it, and the default stays 1.
- A wrong early stop costs a candidate's remaining steps; K is configurable and measured.

## Impact Analysis

Decision type: modify.

| Artifact | Change | Blast radius |
|---|---|---|
| `hexa-exec/src/direct_react.rs` (`react_attempts`, `react_execute_best_of_n`, `select_best_of_n`, `claude_attempts`) | stage signals, handoff in, samples and pick | HIGH: the do-loop's behaviour; covered by the existing direct_react tests plus the spec |
| `hexa-cli/src/commands/direct.rs` (`hexa do run`) | `--samples` | LOW |
| `hexa-cli/src/commands/run_record.rs` | new fields | MEDIUM: readers of the old shape still read |
| `hexa-core/src/domain/handoff.rs`, `consensus.rs`, their ports | new | LOW |

Build gates for every phase: `cargo check --workspace`, `cargo test --workspace`, `hexa analyze . --grade A+ --exit-code`.

## Not decided here

- Learning when to escalate from past runs (AgentBaton's learned policy). This decision uses fixed signals.
- Sampling inside `hexa harden`'s fixes. The same pick could apply there; that is a later decision.

## Implementation

C1 first: it changes no defaults that cost more, and its effect is measurable on the bench. C2 after ADR-2611291345's repeats exist.

Notes from the build (2026-12-01):

- `pick_consensus` returns `Option<usize>`, not `usize`: with no passing sample it picks nothing (S12).
- `failed-calls` ends a candidate early only when another candidate follows it. ADR-2611300700's sealed S22 expects a lone candidate whose reads fail to run to its step limit and be turn-capped, while S01 here expects four failed calls to hand on to the next model. The signal exists to move on; with no one to move to, the turn cap applies. `same-failure` and `no-progress` end any candidate (S02).
- The picked sample's file passes the evidence again in the operator's tree before it is committed. `--samples` refuses a target file with uncommitted changes, because each sample starts from HEAD and the pick replaces the file.
- Run slugs now carry the process id. Worktrees of every repository under one parent share `.hexa-autoruns/`, and two processes that started runs in the same second collided there.

## References

- ADR-2611291345: repeated evals, the measurement both phases rely on.
- ADR-2611291346: confinement of the evidence output the handoff carries.
- ADR-2606071323: worktree isolation for runs.
- The research review, techniques 3 and 5.

## Gate

`hexa spec verify ADR-2611291404`.
