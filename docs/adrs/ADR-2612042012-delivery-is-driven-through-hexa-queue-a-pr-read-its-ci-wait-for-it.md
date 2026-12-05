# ADR-2612042012: Delivery is driven through hexa: queue a pull request, read its CI, wait for it

**Status:** Accepted
> 2026-12-04 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-04
**Drivers:** On 2026-12-04 the datum owner asked why the datum lead session stopped driving its work through hexa. The lead's count over its own transcript (`docs/analysis/2612042030-datum-lead-hexa-drift.md`): 283 hexa commands, mostly early, then delivery went around hexa — 72 raw `curl` calls to the forge, 0 `hexa pr open`. The first cause it names is that hexa has no verb for the delivery half of the work: put a pull request in the merge queue, read a CI lane and its first failure, and wait until a pull request is merged, delivered or red.

## Context

hexa covers the work up to a commit: ADR, spec, sealed tests, `do gate`, `harden`. It stops at `hexa pr open`, which prints a pull request and sends it with `--send`. Everything after — merging when checks pass, finding which job failed and why, waiting for the merge and for main to stay green — has no verb. A lead running ten streams does that part dozens of times a day, so it falls back to `curl` against the forge's API and `gh`, and from then on the session's record of the work is in shell history, not in hexa: no ask in the panel, no lesson, no counts.

The forge is already behind a port. `Forge` in `hexa-exec/src/ports.rs` has `find_pr`, `open_pr`, `pr_state` (state, checks rolled up, reviews, head) and `merge_pr` (only if the head is unchanged), with a GitHub adapter (the `gh` CLI) and a Forgejo adapter (the Gitea-compatible REST API v1). Its value types are in `hexa-core/src/domain/forge.rs`, re-exported from `hexa-core/src/ports/forge.rs` (`PrRef`, `PrState`, `CheckRollup`, `rollup`). What it cannot do is name a CI run's jobs, read a job's log, or ask the forge to merge later.

`hexa ci` exists as a hidden alias of `hexa dev ci` (the enforcement gates). The new reads are subcommands of it; `hexa ci` with no subcommand keeps that alias.

## Decision

1. **`hexa pr queue <n>` puts pull request `n` in the merge queue.** It asks the forge to merge `n` once its checks pass and only while its head is the head it saw (Forgejo's "merge when checks succeed", GitHub's auto-merge). It refuses a draft, a pull request whose checks already failed, and one whose head moved since it was read, each with the reason and the command that deals with it. Like every outward-facing verb it prints what it would do and sends nothing without `--send`.

2. **`hexa ci status <target>` says how a pull request's, branch's or commit's CI stands, in one read.** One line per run: its name, its state, and for a failed run the first failed job and step. `<target>` is a pull request number, a branch or a sha. It prints JSON when piped. A forge that cannot answer is an error that says so, never an empty list: a CI read that degrades to "nothing is running" is the silent-gate failure.

3. **`hexa ci log <target> [--job <name>]` prints the first failure, not the whole log.** By default it takes the first failed job of the latest run for `<target>` and prints its failing step's output, cut to the lines around the first error, with the job's URL. `--job` picks another job; `--full` prints the whole log.

4. **`hexa wait pr <n> --until merged|delivered|red` waits on the forge and exits with what happened.** It polls `pr_state` and the base's CI with backoff, up to `--timeout` (default 60 minutes). It exits 0 when the condition holds and non-zero on the opposite end: the pull request closed unmerged, or its checks or (for `delivered`) the base's checks failed — naming the run and the first failure, as `ci status` does. `delivered` means merged and the merge commit's CI on the base branch passed. `red` exits 0 on the first failure, for a session that only wants to hear about trouble.

5. **The forge port gains three operations, and the domain their values.** In `hexa-exec/src/ports.rs`, `Forge` gains:
   ```rust
   /// Ask the forge to merge `number` once its checks pass, while its head is `head_sha`.
   fn queue_pr(&self, number: u64, head_sha: &str) -> Result<(), ForgeError>;
   /// The CI runs for a pull request, branch or commit, newest first, each with its jobs.
   fn ci_runs(&self, target: &CiTarget) -> Result<Vec<CiRun>, ForgeError>;
   /// One job's log.
   fn ci_log(&self, run: &CiRun, job: &CiJob) -> Result<String, ForgeError>;
   ```
   `CiTarget`, `CiRun` (id, name, state, url, head sha, jobs) and `CiJob` (name, state, failed step, url) are values in `hexa-core/src/domain/forge.rs`, with a pure `first_failure(&[CiRun]) -> Option<(…)>` and `failure_excerpt(log: &str) -> String`, re-exported from `hexa-core/src/ports/forge.rs`. Both adapters implement them; an operation a forge has no API for returns `ForgeError` naming it.

6. **Every delivery verb leaves a record the panel reads.** `pr queue`, `ci status`, `ci log` and `wait pr` print one JSON object as their last line when piped (`ok`, the pull request or run, the state, the first failure, `hint`), as `do gate` does, and a `wait pr` that ends red files nothing by itself but its JSON names the `hexa ci log` that shows why.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Queue a pull request | Merges a pull request when its checks pass, from one command | P1 |
| CI status | Says which run and job failed for a pull request, branch or commit | P1 |
| First failure | Prints the failing step's output, not the whole log | P1 |
| Wait on a pull request | Waits until a pull request is merged, delivered or red, and says which | P2 |

## Consequences

- A session can take a change from commit to delivered without leaving hexa; the panel can show a lane's pull request, its CI and its first failure from the same reads.
- Two adapters to keep in step, and Forgejo's auto-merge API differs across versions: the Forgejo adapter checks the server version and refuses where the endpoint is missing, rather than merging at once.
- `hexa wait` holds a process for up to an hour. It is a foreground verb a person or agent chooses; nothing in hexa starts it on its own.

## Phases

### P1. Queue, status and first failure
`Forge::queue_pr`, `ci_runs`, `ci_log` in both adapters; `hexa pr queue`, `hexa ci status`, `hexa ci log`. Gate: the spec's sealed tests against a stub forge, then `cargo test --workspace` and `hexa analyze .` (A+).

### P2. Wait
`hexa wait pr --until merged|delivered|red`. Gate: the spec's sealed tests against a stub forge whose states advance on each read, including a forge that stops answering (an error, never a silent pass); `cargo test --workspace`.

## References

- `docs/analysis/2612042030-datum-lead-hexa-drift.md` — the analysis this answers (asks 1).
- ADR-2611031914 — the forge port and its adapters.
- ADR-2611290029 — `pr_state` and `merge_pr`, the supervisor's reads.
- ADR-2612042014 — the spec check `pr open` and `pr queue` make.
