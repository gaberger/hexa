# ADR-2612042013: A session holds several workstreams, and its loop stays in its own checkout

**Status:** Accepted
> 2026-12-04 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-04
**Drivers:** The datum lead's analysis (`docs/analysis/2612042030-datum-lead-hexa-drift.md`, 2026-12-04) names one loop per session against about ten streams of work in that session, and a loop file "taken over by a builder worktree, so the panel showed a builder's gate". The same day in hexa's own repository, a lead session's loop (ADR, gate, ten-step checklist) vanished from `hexa loop` after a builder subagent ran `hexa loop adr` in its worktree (gap `loop-record-lost`), and `hexa memory store` run in one worktree wrote into another (gap `memory-store-wrong-worktree`).
**Amends:** ADR-2612011643 §2

## Context

ADR-2612011643 §2 put a session's loop in its work checkout: the checkout where `hexa loop adr` or `hexa loop gate` was last run, recorded in the entry as `worktree`, with every entry also listed in the repository's loop index. That fits one person in one checkout. It breaks two ways under a lead:

- **A builder is the same session.** Claude Code's subagents run under their parent's session id. A builder in `.claude/worktrees/agent-…` that runs `hexa loop adr` (as the builder role is told to) moves the parent's loop into the builder's worktree. The parent's `hexa loop` then reads nothing, or the builder's gate, and the edit hook checks the parent's edits against the builder's gate. When the worktree is removed, the record goes with it.
- **A lead runs many streams.** One ADR, one gate and one checklist per session cannot say that three ADRs are building, two pull requests are waiting on CI and a release is being cut. So the lead stops recording, and the panel shows one stream of ten.

Memory has the same fault: the project store is resolved from the checkout that holds the session's loop, not from the command's own repository.

Consumers of the loop file and index (from a workspace grep): `hexa-cli/src/commands/loop_cmd.rs` (writes), `hexa-cli/src/commands/hook/mod.rs` and `hook/source_gate.rs` (the edit gate, session start), `hexa-cli/src/commands/status.rs`, `hexa-cli/src/commands/pr.rs`, the panel mod (`hexa status --json`), the `hexa-git-effects` skill, and the sealed tests of ADR-2610281552, -2610301330, -2611221610, -2611231400, -2611240900, -2611291346 and -2612011643 among others. The memory store: `hexa-cli/src/commands/memory/mod.rs`, `hexa-exec/src/tools/memory_search.rs`, and `hexa-cli/tests/memory_is_project_scoped.rs`.

## Decision

1. **A session's loop is a list of workstreams.** Each stream has an id (its ADR, or a short name), a gate and a fast gate, a stage, a checklist, and the worktree its work is in. `hexa loop` shows every stream of the session. `hexa loop adr`, `gate`, `stage` and `task` act on the session's current stream, or on `--stream <id>`; `hexa loop stream <id>` makes a stream current (creating it), and `hexa loop stream --close <id>` ends one, keeping its record.

2. **A session's loop lives in its home checkout, and nothing moves it.** The home checkout is the main working tree of the repository the session started in (its common git dir's work tree), recorded once, at the session's first loop write. A loop command run in another worktree of the same repository reads and writes the home loop; the stream's `worktree` field records where that stream's work is. This replaces ADR-2612011643 §2's "the checkout the command was last run in".

3. **A command run in a worktree other than a stream's own gets a stream of its own.** When `hexa loop adr` or `gate` runs in a worktree that no stream of the session names, it creates a stream keyed by that worktree (the builder's) instead of rewriting the current stream. A builder therefore never replaces its lead's stream, and removing its worktree closes only its own stream.

4. **The edit hook checks an edit against the stream that owns the edited path.** The owner is the stream whose `worktree` holds the path; failing that, the session's current stream. "No gate recorded" means none for that stream.

5. **Project memory belongs to the repository, not a worktree.** `hexa memory store` and `search` resolve the project store from the command's own repository (its common git dir's main work tree), so every worktree of one repository shares one `.hexa/memory.jsonl`, and no command writes into another repository's or another worktree's file.

6. **The panel shows every stream.** `hexa status --json` lists the session's streams; the panel draws a stream on an ADR in that ADR's lane (ADR-2612041155 §3), and any other stream with the running work.

The loop's values (`Stream`, `StreamId`, the stream list and its pure operations) go in `hexa-core/src/domain/workflow.rs` beside `LoopStage`, re-exported through a port; the store stays in `hexa-cli/src/commands/loop_cmd.rs`.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Several workstreams | One session records each ADR or task it is driving, each with its own gate and checklist | P1 |
| A builder's own stream | A builder in a worktree gets its own stream and never replaces its lead's | P1 |
| Loop stays home | A session's loop stays in the checkout it started in, whatever worktree a command runs in | P1 |
| Shared project memory | Every worktree of a repository stores and finds the same lessons | P2 |
| Every stream in the panel | The panel shows each stream in its ADR's lane or with the running work | P2 |

## Consequences

- A lead's record survives its builders; the panel shows the work as it is.
- `.hexa/loop.json` changes shape (streams). The reader keeps reading the one-loop shape as a session with one stream, so a session started on an older binary is not lost; the writer writes only the new shape.
- Seven sealed specs test the loop as one entry per session. Where a sealed test asserts the old placement (§2), it changes through `hexa spec amend` with this ADR as the reason, never by editing it in place; the spec for this ADR lists them.
- The edit hook does more work per edit (find the stream owning the path); it reads one file it already reads.

## Phases

### P1. Streams, home checkout, builder streams
Decisions 1-4. Gate: this ADR's sealed tests (a builder's `loop adr` in a worktree leaves the lead's stream intact; a loop command in a worktree writes the home loop; the hook checks an edit against its stream), the amended sealed loop tests, `cargo test --workspace`, `hexa analyze .`.

### P2. Memory and the panel
Decisions 5-6. Gate: `memory_is_project_scoped` and this ADR's sealed tests (a store in a worktree is found from the main checkout), the panel mod's tests, `cargo test --workspace`.

## References

- `docs/analysis/2612042030-datum-lead-hexa-drift.md` — asks 2 and 3.
- ADR-2612011643 — §2 is amended here.
- ADR-2612041155 — the lanes the panel draws streams in.
- Gaps `loop-record-lost`, `memory-store-wrong-worktree`.
