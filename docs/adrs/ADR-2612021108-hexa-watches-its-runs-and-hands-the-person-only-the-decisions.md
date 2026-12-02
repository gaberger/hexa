# ADR-2612021108: hexa watches its runs for silence and repetition, hands the person only the decisions, and counts every failure it parks

**Status:** Proposed
**Date:** 2026-12-02
**Drivers:** The operator, 2026-12-02, after a comparison of hexa with icons8/hub (Apache-2.0, usehub.dev), a
dispatcher that runs many Claude Code and Codex sessions: "i would rather assimilate features into hexa". Hub and hexa
answer different questions. Hub keeps many sessions alive and brings the person "only the decisions". hexa decides whether
the work counts. Where Hub does something hexa's own path lacks, this ADR takes it. Where Hub's way breaks one of hexa's
founding rules (no dashboard, no network peer, no daemon that any verb depends on), this ADR says no and gives the
reason.
**Supersedes:** none. Builds on ADR-2611051850 (the run record; hexa keeps the record and does not spawn agents),
ADR-2611290029 (the supervisor, its `notify` template, `Class::Person` and `Class::Parked`), ADR-2611300700 §4 (turn and
dollar caps) and ADR-2612011643 §4 (acceptance records the person).

## Context

### What hexa already has, measured against Hub

| Hub | hexa today |
|---|---|
| A watchdog for loops, silent sessions and repeated errors | Inside one run, the do-loop stops on no progress and at its turn cap (`hexa-exec/src/direct_react.rs`, ADR-2611300700 §4). Across runs, a run record still `running` whose process died is reported `abandoned` (`hexa-cli/src/commands/run_record.rs`). |
| Restarts that wait for every session to be free | The supervisor stops between steps on SIGTERM (ADR-2611290029 §2). |
| The decisions, in a browser or in Telegram | `hexa finish` lists every open item with the command that closes it, but mixes the agent's items with the person's. The supervisor reports `person` items once through the person's `notify` template (ADR-2611290029 §8). |
| A scheduler | The supervisor's interval and wake-on-change (ADR-2611290029 §2). |
| "Every known failure became a replay test" | `hexa gap add` counts a route-around a person or agent records by hand. A run the supervisor parks after its retries (ADR-2611290029 §11) is reported once and then forgotten. |

### The three gaps

1. **A live run that has gone quiet is not seen.** A run whose process is alive but whose log has not grown for an hour
   is reported `running` by `hexa status` and `hexa agent list`, and it holds its leases. It is not `abandoned`, because
   its process is alive. Nothing says it is stuck.
2. **The same failure across runs is not seen.** The do-loop stops one run on an identical failure. A runner (the
   supervisor, a lead, a person) that starts the same task again gets the same failure again, and nothing counts how many
   times. The supervisor's retries with backoff (ADR-2611290029 §11) count attempts, not whether the failures were the
   same.
3. **The person's decisions are buried.** The steps only a person may take (accept an ADR, accept a spec, review a
   person-only refusal) sit in `hexa finish` among uncommitted files and unpushed branches, which an agent can close. A
   person who opens `hexa finish` from a phone, or who reads a `notify` message, has to find them.

## Decision

1. **A run whose log stops growing is `silent`, and a task whose runs keep failing the same way is `looping`.** The
   classification is a pure function in `hexa-core/src/domain/watchdog.rs`, reached through the port
   `hexa-core/src/ports/watchdog.rs`:
   - `classify_run(run: &RunReading, now: DateTime<Utc>, cfg: &WatchdogConfig) -> RunHealth` returns `Healthy`,
     `Silent { quiet_for }` or `Abandoned`. A run is `Silent` when its process is alive and its log's last write is
     older than `cfg.silent_after` (default 30 minutes, `.hexa/project.json → watchdog.silent_after_minutes`). A run with
     no log is never `Silent`; it is `Healthy` or `Abandoned`, as now.
   - `failure_fingerprint(outcome: &str, gate_tail: &str) -> String` hashes the outcome code and the last 40 lines of
     the gate output after removing timestamps, durations, hex ids of 7 or more characters, paths under a temporary
     directory, and port numbers. Two failures that differ only in those give one fingerprint.
   - `classify_task(runs: &[FinishedRun], cfg: &WatchdogConfig) -> TaskHealth` returns `Looping { fingerprint, times }`
     when the newest `cfg.loop_after` (default 3, `watchdog.loop_after`) finished runs of one task all failed with one
     fingerprint, else `Ok`.
   `hexa status`, `hexa agent list` and `hexa supervise status` show `silent` and `looping` beside `running` and
   `abandoned`, each with the command that ends it: `hexa agent release <task>` for a silent run, and for a looping task
   its fingerprint, the gate's last line, and `hexa gap add`.

2. **The supervisor does not start a looping task again.** A task whose `classify_task` is `Looping` becomes a
   `Class::Parked` item at once, naming the fingerprint and the number of times, without spending the rest of its retry
   budget (ADR-2611290029 §11). A silent run that the supervisor itself started is stopped (SIGTERM, then SIGKILL after
   60 seconds), its record closed `killed (silent)`, and its leases released. A silent run that the supervisor did not
   start is reported and left alone: hexa does not kill an agent it did not spawn (ADR-2611051850 §8).

3. **`hexa finish --person` lists only what a person must decide.** It prints the items whose closing command an agent
   may not run: an ADR to accept, a spec to accept (unless the supervisor holds `supervise.delegate.accept_spec` and the
   spec is complete and committed), a supervisor `Class::Person` item, and a `founding-goals.md` change. Each item has a
   stable `id` (the hash of its kind and subject), what to read first (the ADR or spec path and, for a spec, its
   scenario count), and the one command that decides it. With `--json` it is the same list. The supervisor's `notify`
   message carries this list and only this list under `person`, and it sends an item's `id` once until the item
   changes, so a person reading `notify` on a phone sees each decision once.

4. **Every run the watchdog parks is counted as a gap.** When decision 2 parks a looping task, hexa records a gap with
   id `loop-<fingerprint first 12>` through the same writer as `hexa gap add`: `what` is the task, its gate and the
   gate's last line; `around` is empty; `fix` is empty until a person or agent fills it. A second park with the same
   fingerprint adds one to that gap's count and does not write a second gap. `hexa gap list` then ranks repeated
   failures with the hand-recorded route-arounds, so the most common failure is the first one fixed.

5. **Every new output is agent-first** (ADR-2611051850 §7): JSON when stdout is not a terminal, errors with `code`,
   `hint`, `field` and `retryable`, `--dry-run` on the supervisor's stop and on the gap write, and a `describe` entry for
   `hexa finish --person`. The `hexa-workflow` skill says how a runner reads `silent` and `looping`.

## What hexa does not take from Hub, and why

- **A web page or a chat bot as the way in.** CLAUDE.md: hexa has no dashboard and no network peer. A person's phone
  reaches hexa through the `notify` template they write (decision 3), which is outgoing only. An answer comes back as a
  command the person runs, which is how acceptance can record a person (ADR-2612011643 §4). A button that runs
  `hexa spec accept` for whoever pressed it could not.
- **Sessions in `bypassPermissions` mode with no prompt per action.** hexa's hooks refuse an edit with no recorded gate
  and a `git commit` of source; a session that bypasses them bypasses the gate, which is the whole of hexa.
- **An event journal with one writer.** hexa's state is many files, each with its own writer and lock. Hub's design is
  sound, and it would remove the "two files disagree" class of bug. It is a rewrite of every store, and it is not
  decided here.
- **A sealed secret store with `secret exec`.** An agent that uses a key without seeing it is worth having, and Hub's
  AES-256-GCM store on Keychain, DPAPI or a file is a working design. It is a security change of its own, with its own
  threat model. It is left for a separate ADR.

## Phases

| Phase | What | Files | Gate |
|---|---|---|---|
| P1 | `RunHealth`, `TaskHealth`, `failure_fingerprint`, `WatchdogConfig` (decision 1, the pure part) | `hexa-core/src/ports/watchdog.rs`, `hexa-core/src/domain/watchdog.rs` | `hexa spec verify ADR-2612021108` |
| P2 | `silent` and `looping` in `hexa status`, `hexa agent list`, `hexa supervise status` | `hexa-cli/src/commands/run_record.rs`, `status.rs`, `agent.rs` | as P1 |
| P3 | The supervisor parks a looping task and stops its own silent runs (decision 2), and counts the gap (decision 4) | `hexa-cli/src/commands/supervise.rs`, `gap.rs`, `hexa-core/src/domain/supervisor.rs` | as P1 |
| P4 | `hexa finish --person` and the `notify` payload (decision 3), and the `describe` entry and skill text (decision 5) | `hexa-cli/src/commands/finish.rs`, `supervise.rs`, `describe.rs`, `hexa-cli/assets/skills/hexa-workflow/` | as P1 |

## Consequences

- A run that hangs stops holding its leases once a person or the supervisor acts on `silent`, and the supervisor stops
  spending budget on a task that fails the same way three times.
- The fingerprint's normalisation will sometimes join two different failures, or split one failure into two. Splitting
  costs one more retry; joining parks a task early, with its gate's last line shown, so a person can tell. The rules
  for what to remove are in decision 1 so a spec scenario can hold them.
- `notify` messages get shorter: only the person's items, each once.

## Not decided here

- The secret store, the event journal, and an inbound channel (above).
- Whether `silent_after` should scale with the gate's measured duration rather than being a fixed number.

## Gate

`hexa spec verify ADR-2612021108`, once the spec is drafted, accepted by a person, and sealed.
