> **Proposal, not yet an ADR** (2026-11-29). Kept here until the owner accepts it; see the Gate line.

# proposal 2611291530: hexa runs in a hosted agent session as it does on a laptop

**Status:** Proposed
**Date:** 2026-11-29
**Drivers:** the owner, 2026-11-29: "we need to figure out how to run hexa in a duet env". Claude Duet runs each task in a fresh cloud container: 4 CPUs, 16 GB, no GPU, no local model, `claude` on the PATH and signed in, the repository checked out, nothing else kept between tasks.
**Supersedes:** none.
**Gate:** none until accepted. On acceptance: `hexa spec draft`, the owner accepts, sealed tests, `hexa spec verify`.

## Context

Measured in a Duet session at main `d37894d` (hexa 26.11.19), with hexa built from that commit:

- **Every model tier is unreachable.** `.hexa/project.json` names `devstral-small-2:24b` for `t1`, `t2` and `t2.5`, served by a local Ollama. `hexa doctor` fails all three tiers. `hexa spec draft`, `hexa design`, `hexa harden` and the prompt hook's workplan draft have no model. Changing the tiers to `claude-text` in a scratch copy made `hexa doctor` report all three served by `claude`, so the route exists. The only way to pick it is to edit the committed `project.json`, which would also re-point the owner's laptop away from the local model it uses.
- **The prompt hook sizes the host's own messages.** A Duet session receives its work as wrapped messages (`<wake …>`, `A message from this project's coordinator session` with `<coordinator-relay>`, `<cross-session-message …>`). `is_host_notification` in `hexa-cli/src/commands/hook/mod.rs` knows four markers and none of these, so a relayed brief was classified as feature-sized and printed the "no loop gate recorded" advice on a turn that was only a hand-off.
- **Leases and the task ledger are per container.** `hexa agent register` writes `.hexa/tasks.json`, which is ignored by git. Two Duet tasks run in two containers and never see each other's leases, so `hexa agent list` is always empty for the other one.
- **Every fresh session is told to resume a three-week-old loop.** `.hexa/loop.json` is tracked; at `d37894d` it holds a session from 2026-11-07 at stage `gate`. Each new container's session-start banner and `hexa go` say to `hexa loop resume` it.
- **The doctor reads the graph the session start builds.** The session-start hook rebuilds the ignored `.hexa/graph/graph.json` in the background. `hexa adr doctor` then scans it and reports 170 `DanglingCitation` errors from it, against 0 on a clean checkout. CI never has the file, so only a session sees it.

## Decision

1. **A machine may re-point tiers without editing the project.** `hexa-infer/src/tiers.rs` reads `$HEXA_HOME/tiers.json` (`{"t1": "…", "t2": "…", "t2.5": "…", "react_models": ["…"]}`) after managed mode and before `.hexa/project.json`. A tier it names wins; one it leaves out falls through to the project. `hexa doctor` labels each tier it supplied "machine override (`$HEXA_HOME/tiers.json`)". No model id enters source: the file is configuration, as founding goal G1 requires.

2. **A host's wrapped message is a notification.** `is_host_notification` also matches, in the first 400 characters, `<wake `, `<coordinator-relay`, `<cross-session-message` and `A message from this project's coordinator session`. Such a prompt is not sized and starts no workplan draft. The person's own words inside a relay are handled by the session that reads them, not by the hook.

3. **The loop handoff says how old it is.** The session-start banner and `hexa go` give the previous session's age, and when it is older than 7 days they show it as history ("left 22 days ago at stage gate") with `hexa loop resume` as an option, not the next step.

4. **`hexa doctor` knows a hosted session.** When `CLAUDE_CODE_REMOTE` is `true` it adds a "Hosted session" block: whether `hexa` on the PATH matches the checkout, whether every tier is served, that leases in `.hexa/tasks.json` are local to this container, and, when the forge reports `current_user_can_bypass: always` on the default branch for the session's token, a warning that this session can push past the default branch's required checks.

5. **The doctor reads only what git tracks or would track.** `hexa adr doctor`'s citation scan skips paths that `.gitignore` excludes, as `.hexa/graph/graph.json` is.

## Consequences

- A Duet environment sets `$HEXA_HOME/tiers.json` to `claude-text` and `HEXA_REACT_MODEL=claude-code` in its setup script; the committed project keeps its local model.
- Usage of `claude-text` and `claude-code` counts against the owner's Claude plan; hexa's spend log records it at list price as it does today.
- Shared leases across containers are not solved here. A lease that must be seen by another container needs a shared store (a branch, an issue, or a file in a folder both mount); that is a later decision.
