# ADR-2611300700: An agent run is measured by its turns and its cache, capped, and kept cache-safe where hexa runs the loop

**Status:** Accepted
> 2026-11-30 Accepted: G commented `/accept ADR-2611300700` on PR #106, and the spec-accept workflow recorded the spec's acceptance (`3ddd838`). Recorded by the drafting agent on G's behalf. Nothing is built; the spec's tests are not yet sealed.
**Built:** P1, P2 and P3 on 2026-11-30, `c1bcb20`, `3d15d2d` and `61d887a` (fixes from an adversarial review), on `claude/project-thread-lwtkd4`: run records with cache and outcome for `hexa do run`'s delegate, the ReAct loop and `hexa eval run`; `hexa spend --runs` and `--check`; the budget counts each run once; `--max-turns` and `--max-budget-usd` on every `claude -p` run, with `turn-cap` and `run-budget` outcomes that are not retried; the moving cache marker; batch pruning in a kept `Transcript`; one upstream per run. Tests red at `b2a62a3`, sealed at `c399deb`. `hexa spec verify ADR-2611300700`: 45 passed, 0 failed; `--prove`: all 45 red at `b2a62a3`. P4 on 2026-12-01, `3e8c4a0`, on the same branch stacked on PR #97: a capped `hexa do run` is one failed attempt that names its cap; each supervisor pass reads `hexa spend --check` into `person` items for flagged runs and a budget alert, so they reach `wakes.jsonl` and `notify` once. S46-S51 red at `df5fea3`, sealed in `hexa-cli/tests/adr_2611300700_p4_spec.rs`. `hexa spec verify ADR-2611300700`: 51 passed.
**Date:** 2026-11-30
**Drivers:** G, 2026-11-30, on a case study of a production agent loop (iron-mind.ai, "llm-agent-job-cost-prompt-caching-history-pruning", read in full that day): "Draft an ADR for this". The study's jobs went from 60 minutes and $7 to 9 minutes and $1.67, and its figures put the cost of an agent run in two places, the model's price being neither:
- **Cache.** A cache write costs 1.25 times fresh input and a read 0.1 times. A healthy job read 8 to 56 times what it wrote. One job whose cache broke wrote 3.25M tokens and read 2.23M (a ratio of 0.7), cost $14.11 over 130 turns, and $12.18 of that was cache writes. The breaks came from moving cache markers and from history pruning that rewrote earlier messages (85 prune events in one job), and from a router that could serve consecutive requests from different upstreams, whose caches are not shared.
- **Turns.** After the fixes a good job cost $1.65 to $4, "depending almost entirely on turn count". One job ran 357 turns and cost $20.75; it had no turn cap.

hexa runs unattended agents that spend money: `hexa do run` delegates to `claude -p`, `hexa eval run` starts `claude` per scenario, and the supervisor of PR #97 (open) dispatches `hexa do run` against a daily budget. This ADR decides what of the study applies to hexa, and only that.
**Builds on:** ADR-2610281516 (spend is recorded, `cache_read_tokens` included), ADR-2611050000 (the loop's one compression budget), ADR-2611160910 (eval runs carry a turn cap and a budget). Takes over ADR-2611191500 §2 (record cache tokens and turns from a `claude -p` answer) for every `claude -p` call, not only `hexa harden`'s.

## Context

hexa reaches a model in two ways, and they differ in what hexa controls.

**hexa runs the loop.** `hexa-exec/src/direct_react.rs` is a tool loop hexa drives step by step, against whatever endpoint a react model names: a local server, the Anthropic adapter (`hexa-infer/src/adapters/secondary/anthropic.rs`) or an OpenAI-compatible one such as OpenRouter (`openai_compat.rs`). Here hexa builds every request, so the study's techniques apply, and today hexa breaks three of them:
- **Cache markers sit only on static parts.** With caching on, the Anthropic adapter marks the system block and the last tool definition. No marker sits on the conversation, so each step pays fresh input for the whole transcript. Caching is also off unless a request asks for it, and `direct_react` does not ask.
- **History is rewritten every step.** `hexa-exec/src/compress.rs` keeps the last 4 observations whole (`keep_recent: 4`) and collapses the one that falls out of that window into a gist, on every step. A cache prefix ends at the first changed byte, so every step re-writes the last few turns to the cache. When the transcript is still over budget, `prepare_step` summarizes it again on every step, which rewrites all of it.
- **The router may switch upstreams.** For OpenRouter, the adapter sends `allow_fallbacks: true` and `route: fallback`, so two steps of one run can be served by two providers.

hexa's own project routes its loop to a local model first (`react_models` in `.hexa/project.json`). There these breaks cost time rather than dollars: a local server that reuses a prompt prefix (llama.cpp does) gains from a stable prefix the same way.

**hexa delegates the loop.** `hexa-exec/src/frontier.rs` runs `claude -p --output-format json` for `hexa do run` when a react model is `claude-code`, and for `hexa harden`; `hexa-cli/src/commands/eval.rs` runs `claude -p --output-format stream-json`. Claude Code places its own cache markers and compacts its own history, and hexa cannot reach either. Most of hexa's paid runs today are of this kind. What hexa controls here is the run's limits and what it records:
- **No turn or dollar cap on the delegate.** `frontier.rs` passes neither `--max-turns` nor `--max-budget-usd`. Only `hexa eval run` passes both, per scenario.
- **Half the cache is invisible.** `claude_code.rs` and `frontier.rs` record input, output and `cache_read_input_tokens`, and drop `cache_creation_input_tokens` and `num_turns`. The spend log (`hexa-infer/src/spend.rs`) has no field for either. The Anthropic adapter does read cache writes into its response, and `Usage` in `hexa-infer/src/ports.rs` drops them. So the read-to-write ratio the study alerts on cannot be computed for any hexa run.
- **No run, only calls.** The spend log has one row per call and no run id, so a 357-turn run is not distinguishable from 357 short ones. `hexa eval run`'s calls are not in the log at all (`budget_allows` in `eval.rs` adds them back by hand).
- **A budget stop, no alert.** `inference.budget_usd_per_day` refuses further spend once reached. Nothing says the day is close to it, or that one run went wrong.

## Decision

1. **Usage carries cache writes, and every agent run leaves one run record.**
   - `Usage` in `hexa-infer/src/ports.rs` gains `cache_write_tokens`, filled from the provider's cache-creation count: the Anthropic adapter's `cache_creation_input_tokens`, and `usage.cache_creation_input_tokens` of a `claude -p` JSON answer or stream-json result record. Each call row in the spend log gains `cache_write_tokens`, and `run_id` when the call belongs to a run.
   - A run is one agent loop: one `direct_react` task, one `claude -p` delegate call, or one `hexa eval run` scenario run. When it ends, for any reason, it appends one row with `"kind": "run"`: `run_id`, `source`, `model`, `turns`, `input_tokens`, `output_tokens`, `cache_read_tokens`, `cache_write_tokens`, `cost_usd` (decision 2), `outcome` (`success`, `turn-cap`, `run-budget` or `error`) and `flags` (decision 3).
   - A delegate's `turns` is the answer's `num_turns`; a hexa loop's is the number of model calls it made. A count the provider did not report is recorded as absent, never as 0.
   - The run record's arithmetic is pure, in `hexa-core/src/domain/run_cost.rs` (signatures below). The write is best-effort, like every spend row: a failed append never fails a run.

2. **A cost is reported or priced, never guessed.** A cost the provider reports (`total_cost_usd`) is recorded as given. Otherwise the run is priced from a rate table on its endpoint in `~/.hexa/inference-servers.json`: US dollars per million tokens for `input`, `output`, `cache_write` and `cache_read`, with `input` meaning uncached input. With no rate table, `cost_usd` is absent and `hexa spend` counts the run as unpriced. hexa ships no prices in source, so no model name is written outside `hexa-infer` and no price goes stale in code.

3. **Cache health is a ratio, and a run that went wrong is flagged.**
   - A run's cache ratio is `cache_read_tokens / cache_write_tokens`. It is absent when nothing was written.
   - A run is flagged `cache-broken` when it made at least `inference.cache_check_min_turns` turns (default 5), wrote to the cache, and its ratio is below `inference.cache_alert_ratio` (default 2.0). The study's broken job read 0.7 times what it wrote; its healthy ones 8 to 56 times. A run with no cache figures at all (a local model) is never flagged.
   - A run whose outcome is `turn-cap` or `run-budget` carries that outcome as a flag too.
   - `hexa spend --runs` lists runs (today's by default, `--since <date>` for more), each with source, model, turns, tokens, cache ratio, cost and flags, and prints a total per source with its median and largest run.
   - `hexa spend --check` exits non-zero and names every alert: each flagged run since the start of the day, and today's priced spend at or over `inference.budget_alert_fraction` (default 0.8) of `inference.budget_usd_per_day`. With no alert it exits 0. Like every verb, it prints one JSON object when stdout is not a terminal. It sends nothing itself: an operator, a timer or the supervisor reads it.

4. **Every agent run has a turn cap and a dollar cap, and reaching one is its own outcome.**
   - A `claude -p` delegate is started with `--max-turns <inference.max_turns>` (default 50) and `--max-budget-usd <inference.max_run_usd>` (default 5.00). A task may set lower values; it can never set higher ones than the project's.
   - `direct_react` keeps its step cap (default 12, at most 40). Running out of steps is outcome `turn-cap`.
   - A delegate answer whose `subtype` is `error_max_turns` is outcome `turn-cap`; `error_max_budget_usd` is `run-budget`.
   - `hexa do run` reports either as its error `code`, with `retryable: false`, and does not start another attempt within the same invocation: the same prompt in the same tree tends to loop the same way.
   - `hexa eval run` keeps its per-scenario caps. Its runs report the same two outcomes.

5. **In a loop hexa runs, the cache marker moves with the conversation.**
   - `direct_react` sets `cache_control` on every request of a multi-step tool loop.
   - When caching is on, the Anthropic adapter's `build_request_body` removes any cache marker already inside `messages`, then puts one on the last content block of the newest message, beside the static markers on the system block and the last tool definition. That is three of the provider's four allowed markers.
   - The newest message's marker makes the next step's request read the whole earlier transcript from the cache and write only what is new.

6. **History is pruned in batches, and nothing already sent is rewritten between batches.**
   - Each observation is clamped (head and tail, as today) once, when it enters the transcript. The clamp is a pure function, so a clamped observation clamps to itself.
   - Older observations are collapsed only when the whole observations beyond `keep_recent` number at least `prune_batch` (default 16). Then every observation but the newest `keep_recent` is collapsed at once. Between two such points, the transcript the loop hands the adapter at step n+1 begins with exactly the bytes of the transcript it handed it at step n. (The adapter's cache marker of decision 5 is placed after that, and is not part of the transcript: a provider matches a cached prefix on content, not on where the marker sits.)
   - A gist is a pure function of the observation it replaces, and collapsing a gist returns the same gist. A message collapsed at one batch is byte-identical at every later step.
   - The overflow summary of ADR-2611050000 is made at most once per batch point. Once made, it replaces the region it summarizes in the transcript the loop keeps, and later steps send it unchanged. Today it can be made again on every step.

7. **The steps of one run go to one upstream.**
   - A request outside any run keeps today's routing.
   - Within a run, the first request to a routing endpoint (OpenRouter) keeps today's routing. Its response names the upstream that served it, and every later request of the run asks for that upstream alone, with fallbacks off.
   - If that upstream then fails, the run may move once to today's routing, and the run record counts it as `upstream_switches`.

8. **A delegated run is capped and measured; the delegate keeps its own cache.**
   - hexa places no cache marker in, and prunes nothing from, a run Claude Code executes. Its part is decisions 1 to 4.
   - `hexa eval run` reads cache read and cache write tokens from each scenario's result record into its row, and appends each scenario run to the spend log as a run record with source `hexa-eval`, so `hexa spend` and the daily budget see the eval without `budget_allows` patching it in.
   - **Depends on PR #97 (the supervisor ADR, open).** The supervisor dispatches through `hexa do run`, so its runs inherit decision 4's caps and decision 1's record as soon as both are built. Once it merges: an outcome of `turn-cap` or `run-budget` counts as one failed attempt under its backoff (its decision 11); a flagged run is named in its `wakes.jsonl`; and its `notify` fires on a `hexa spend --check` alert as it does on a reached budget. Until PR #97 merges, this bullet is not built.

### Signatures

New, in `hexa-core/src/domain/run_cost.rs`. Pure: no file, clock, process or model.

```rust
pub struct RunUsage {
    pub turns: Option<u32>,
    pub input_tokens: u64,        // uncached input
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub reported_cost_usd: Option<f64>,
}

/// US dollars per million tokens.
pub struct Rates { pub input: f64, pub output: f64, pub cache_write: f64, pub cache_read: f64 }

pub enum Outcome { Success, TurnCap, RunBudget, Error }
pub enum Flag { CacheBroken, TurnCap, RunBudget }
pub struct CacheCheck { pub min_turns: u32, pub alert_ratio: f64 }

/// The reported cost when there is one; else the rate-table price; else None.
pub fn cost(u: &RunUsage, rates: Option<&Rates>) -> Option<f64>;
/// cache_read / cache_write; None when nothing was written.
pub fn cache_ratio(u: &RunUsage) -> Option<f64>;
pub fn flags(u: &RunUsage, outcome: Outcome, check: &CacheCheck) -> Vec<Flag>;
/// A `claude -p` result subtype as an outcome (`success`, `error_max_turns`, `error_max_budget_usd`, anything else).
pub fn outcome_of_subtype(subtype: &str, is_error: bool) -> Outcome;
/// Today's priced spend at or over `fraction` of the daily budget; false with no budget.
pub fn budget_alert(spent_today: f64, budget_per_day: Option<f64>, fraction: f64) -> bool;
/// A task's cap, never above the project's.
pub fn effective_cap(project: u32, task: Option<u32>) -> u32;
/// Whether a batch prune is due: whole observations beyond `keep_recent` reach `batch`.
pub fn prune_due(whole_observations: usize, keep_recent: usize, batch: usize) -> bool;
```

Changed: `Usage` in `hexa-infer/src/ports.rs` gains `pub cache_write_tokens: u64`. `RunResult` in `hexa-core/src/domain/usage_eval.rs` gains `cache_read_tokens: Option<u64>` and `cache_write_tokens: Option<u64>`.

## Phases

### P1. Measure

Decisions 1, 2 and 3, and decision 8's `hexa eval run` bullet: cache writes and run records in the spend log, the rate table, `hexa spend --runs` and `--check`. Nothing a run does changes; only what is recorded and reported. This is first because the other phases are judged by its numbers.

### P2. Cap

Decision 4: the delegate's caps and the two outcomes.

### P3. Keep the cache in hexa's own loop

Decisions 5, 6 and 7: the moving marker, batch pruning and one upstream per run. Judged by P1: on a scripted multi-step run against the Anthropic adapter, the cache ratio before and after.

### P4. The supervisor

Decision 8's supervisor bullet. It is built on the branch of PR #97 (the supervisor, ADR-2611290029) and lands with it or after it.

New, in `hexa-core/src/domain/supervisor.rs`, and reached through `hexa-core/src/ports/supervisor.rs`. Pure, as the rest of that module is:

```rust
/// One run that `hexa spend --check` flagged today.
pub struct FlaggedRun { pub run_id: String, pub source: String, pub flags: Vec<String> }

// `Readings` gains:
pub flagged_runs: Vec<FlaggedRun>,
/// Today's spend has reached the budget-alert fraction, as `hexa spend --check` reports it.
pub budget_alert: bool,

/// Why a dispatched run failed when `hexa do run` reports a cap: Some for the codes
/// `turn-cap` and `run-budget`, naming the cap; None for any other code.
pub fn cap_failure(code: &str) -> Option<String>;
```

- **A capped run is one failed attempt.** When `hexa do run` reports `turn-cap` or `run-budget`, the dispatch fails with `cap_failure`'s text and counts one attempt against its item, under ADR-2611290029's backoff and parking (its decision 11). `retryable: false` means the run is not repeated inside that attempt; it does not park the item early.
- **A flagged run and a budget alert are `person` items.** `classify` returns one `person` item per flagged run, keyed `run:<run_id>`, naming the run, its source and its flags, with the command `hexa spend --runs`; and one keyed `spend:budget-alert` while the alert holds. Every item of a pass goes into `wakes.jsonl`, so a flagged run is named there; `news` says each item once, so `notify` fires once for it, as it does for a reached budget. An alert reports and does not stop dispatch; only a reached budget does.
- Each pass reads `hexa spend --check`; output it cannot read fails the pass's reading and is named in its errors, never taken as nothing flagged. The supervisor's spent-today figure counts each run once, as the budget does (decision 1).

## Features

| Feature | What it does | Phase |
|---|---|---|
| Run cost record | Records each agent run's turns, tokens, cache reads and writes, cost and outcome in the spend log | P1 |
| Rate-table pricing | Prices a run the provider did not price, from rates the operator sets per endpoint | P1 |
| Cache health check | Flags a run whose cache was written more than read, and lists runs with their cache ratio | P1 |
| Spend alert | Names every flagged run and a day close to its budget, for a timer or the supervisor to act on | P1 |
| Run caps | Stops a delegated agent run at a turn cap and a dollar cap, and says which it hit | P2 |
| Cache-safe loop | Keeps hexa's own tool loop reading its history from the provider's cache instead of paying for it again each step | P3 |
| Supervisor run limits | Counts a capped run as a failed attempt and reports flagged runs in the supervisor's wakes | P4 |

## Consequences

- For the first time hexa can say what one agent run cost, in turns and dollars, and whether its cache held. ADR-2611191500's open questions about harden's context cost become readable from the log.
- A delegated run can no longer spend a whole day's budget. A `hexa do run` that would have run 357 turns stops at 50, by default, and says so.
- In hexa's own loop on the Anthropic API or OpenRouter, a step pays fresh input only for what is new since the last step, and pruning costs a cache write once per batch instead of every step. Batching keeps more history in the transcript between batch points; the per-observation clamp and the overflow summary still bound it.
- The defaults (50 turns, $5 a run, ratio 2.0 after 5 turns, alert at 80% of the day) are first guesses from one case study and hexa's own task sizes. They are settings; P1's numbers are what should move them.
- Claude Code's own caching stays outside hexa. If a delegated run's ratio is low, hexa can see it and report it, not fix it.

## Not decided here

- A cache time-to-live of an hour instead of five minutes. It writes at a higher price and pays only when runs pause for longer than five minutes between steps; P1's numbers will show whether hexa's do.
- Pricing the inference log's past rows. Only rows written after P1 carry cache writes.
- Caching across separate `claude-text` completions beyond what ADR-2610281516 already does.

## Gate

`hexa spec verify ADR-2611300700`: the 45 sealed tests in `hexa-cli/tests/adr_2611300700_spec.rs`, recorded red at `b2a62a3`. (While the ADR was proposed its gate was `hexa spec check ADR-2611300700`, uncounted.)
