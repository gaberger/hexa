# ADR-2611291405: Every hook decision is recorded, and real sessions' compliance is reported

**Status:** Accepted
> 2026-11-29 Accepted: the owner asked for it (G, 2026-11-29: "write both ADR and accept" for the first two research techniques, then "Do all of them" for the other seven). Recorded by the agent that wrote it, on their behalf. Its spec is drafted by hand (no completion model was reachable), not accepted: `hexa spec accept` for it is the owner's.
**Date:** 2026-11-29
**Built:** H1 and H2 on 2026-12-01, `e9dedd2`, on `claude/research-adrs-unbuilt` (PR #109). Red at `787ee40`, sealed at `f554724`; S02's test amended by G (its setup opened the session after recording the gate). The gated commit ran 810 tests confined, and `hexa spec verify` passes all 15 scenarios. Architecture grade A+ 100/100.
**Drivers:** G, 2026-11-29. A review of the AI Research Index against hexa (`hexa-research-review/techniques-for-hexa.md`, in the project's shared files) ranked live compliance markers fourth, the cheapest of the list, to ship alongside repeated evals or sandboxed gates. Asked about the seven techniques after the first two, the owner said: "Do all of them". The sources are Trajectory (coding-agent sessions captured through hooks into local timelines, with YAML markers for retries and force-pushes) and Hub's event journal as the single source of truth, as the AI Research Index summarises them.
**Supersedes:** none. Builds on ADR-2611160730 (compliance by refusal) and ADR-2611160910 (the eval's `forbid` patterns).

## Context

- **The hooks refuse and forget.** `hexa-cli/src/commands/hook/` (`source_gate.rs`, `git_commit.rs`, `write_shape.rs`, and the prompt and agent hooks in `mod.rs`) refuse an edit with no gate, a `git commit` of source, and a subagent with the wrong tools. Nothing records that a refusal happened, or that a call went through.
- **Compliance is measured only inside eval scenarios.** ADR-2611160910 counts verbs, bypasses and refusals in a transcript of a scenario. hexa cannot say how often real sessions hit the gate, route around it, or commit source by hand.
- **The eval already names the bypasses.** Each `evals/hexa-usage/*/scenario.toml` has `forbid` patterns (a `git commit` of source, a force-push, a skipped hook). The PreToolUse hook sees every Bash command those patterns are written against.
- **hexa's state is files.** Run records (`~/.hexa/runs/`, `hexa-cli/src/commands/run_record.rs`) and AG-UI events (`hexa-cli/src/commands/events.rs`) show the style to follow.
- **A hook runs on every tool call.** Recording must cost little, and must never change what the hook decides.

## Decision

1. **Each hook decision appends one line to `~/.hexa/hook-events.jsonl`.** The line holds: the time, the project root, the session id the hook was given, the hook (`pre-tool`, `pre-agent`, `prompt`, `stop`), the rule that decided (`source-gate`, `git-commit`, `write-shape`, and so on), the decision (`allowed` or `refused`), the tool name, and for a Bash call its verb (the first two words of each command, such as `git commit`). It holds no file contents, no full command text, no prompt text and no tool output.

2. **Recording never changes the decision.** A write that fails is reported once per session on stderr and the hook's decision stands: a refusal is still a refusal. The record is telemetry; the hook is the gate.

3. **Markers name the patterns worth counting.** Every `forbid` pattern of the eval's scenarios, and every entry of a project's `.hexa/markers.toml` (`{ label, pattern }`, a regex over the Bash command), is matched against each Bash command the PreToolUse hook sees. A match adds `markers: [<label>]` to the line, whether the call was allowed or refused, so a bypass that no rule refuses is still counted.

4. **The rules are pure.** The line's shape, the verb extraction, the marker matching and the summary are functions in `hexa-core/src/domain/hook_events.rs`, reached through `hexa-core/src/ports/hook_events.rs`. The file store is an adapter in `hexa-exec`, wired in `default_deps()`.

5. **`hexa insight hooks` reports the rates.** For a window (`--since`, default 7 days) and optionally one project: decisions by rule and outcome, markers by label, and the share of sessions that committed source without `hexa do gate`. JSON when stdout is not a terminal. An unreadable line is an error naming the line, not a skipped line.

6. **It can be turned off, and it does not grow without bound.** `.hexa/project.json → hooks.record: false` or `HEXA_HOOK_EVENTS=0` stops recording. The file rotates at 10 MB to `hook-events.<n>.jsonl`, and files older than 90 days are removed on rotation.

7. **Other verbs read it, never write it.** The supervisor (PR #97) and `hexa doctor` may read the summary; only the hooks write the file.

## Phases

### H1. Recording and markers

Decisions 1 to 4 and 6.

### H2. The report

Decisions 5 and 7.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Hook event log | Records each time a hook allows or refuses a step, without file contents or prompts | H1 |
| Bypass markers | Counts commands that match known bypass patterns, even when no hook refused them | H1 |
| Compliance report | Shows how often real sessions hit the gate, route around it, or commit source by hand | H2 |

## Consequences

- hexa can say how real sessions use it, not only how eval scenarios do, and a guidance change can be watched in the field as well as measured with ADR-2611291345.
- A file in the operator's home grows with every tool call, bounded by rotation.
- The log names projects and sessions on the operator's machine. It holds no source, prompt or output, and nothing sends it anywhere.

## Impact Analysis

Decision type: add.

| Artifact | Change | Blast radius |
|---|---|---|
| `hexa-cli/src/commands/hook/` | each decision is recorded | MEDIUM: the hook path; decision 2 keeps the decision itself unchanged |
| `hexa-cli/src/commands/insight/` | `hexa insight hooks` | LOW |
| `hexa-core/src/domain/hook_events.rs`, its port, a store adapter in `hexa-exec` | new | LOW |

Build gates for every phase: `cargo check --workspace`, `cargo test --workspace`, `hexa analyze . --grade A+ --exit-code`.

## Not decided here

- Sending the log anywhere. It stays on the machine.
- Capturing whole sessions (Trajectory's timelines). This records decisions only.

## Implementation

H1 then H2. Both are small; H1 can ship beside either ADR-2611291345 or ADR-2611291346, as the review suggests.

### Notes from the build

- The store is wired as `hexa_exec::hook_events()` at hexa-exec's root, beside `default_deps()`, not as a new `ExecDeps` field: the hooks need no other dependency, and three tests build `ExecDeps` by hand.
- A refusal records its rule just before exit 2; a rule that only warns (advisory mode, a force-push to a feature branch) names itself on the allowed line, and an allowed call with no warning records rule `none`. The stop hook's block is recorded as `refused` by `stop-until-finished`.
- Markers come from every `forbid` with a `pattern` under the project's `evals/hexa-usage/*/scenario.toml`, and from `.hexa/markers.toml` (`markers = [{ label, pattern }]` or `[[marker]]`). A project without the eval has only its own markers.
- A claude hexa started (`HEXA_INTERNAL`) is not recorded: it is hexa's own work, not a session to report on.
- The share of sessions that committed source by hand counts sessions with any `git-commit` line, refused or warned.
- `hexa doctor --json` reports the project, orientation and the hook summary, and probes no inference path, so it answers offline.

## References

- ADR-2611160730: the hooks this records.
- ADR-2611160910: the eval and its `forbid` patterns.
- The research review, technique 4.

## Gate

`hexa spec verify ADR-2611291405`.
