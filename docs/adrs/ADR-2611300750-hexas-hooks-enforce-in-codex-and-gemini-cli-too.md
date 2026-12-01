# ADR-2611300750: hexa's hooks enforce in Codex and Gemini CLI too

**Status:** Proposed
**Date:** 2026-11-30
**Drivers:** G, 2026-11-30. A review of arXiv 2609.00006 ("Harness Engineering", a source-code study of eleven coding-agent harnesses, July 2026) found that by July 2026 Codex had adopted Claude Code's hook vocabulary, and that Gemini CLI has lifecycle hooks that can veto the loop. hexa writes AGENTS.md for Codex, Cursor and Gemini, but installs its refusals only for Claude Code. Asked whether to write it up, the owner answered "go".
**Supersedes:** none. Builds on the hook layer in `hexa-cli/src/commands/hook/` and the settings template `hexa-cli/assets/templates/hexa-claude-settings.json`.

## Context

- **hexa's rules are enforced by hooks, and the hooks are installed for one harness.** `hexa init` writes `.claude/settings.json` from `hexa-claude-settings.json`: `hexa hook pre-bash` refuses a `git commit` of project source, `hexa hook pre-edit` refuses a feature-sized edit with no gate and an edit to a leased or sealed path, `hexa hook stop` holds a session that has open items, and `hexa hook route` tiers each prompt. AGENTS.md says "Codex, Cursor and Gemini read AGENTS.md", so in those harnesses the same rules are text an agent may follow or not.
- **The handlers read Claude Code's payload shape directly.** `hook_payload()` and `tool_input_json()` in `hexa-cli/src/commands/hook/mod.rs` parse stdin and read `tool_input.file_path` for an edit and `tool_input.command` for a shell call.
- **Codex's hooks, from its hook reference as of 2026-11-30** (learn.chatgpt.com/docs/hooks):
  - Configured in `.codex/hooks.json` (trusted project layers), `$CODEX_HOME/hooks.json`, or `[hooks]` in `config.toml`, with the same `{"hooks": {"<Event>": [{"matcher", "hooks": [{"type": "command", "command", "timeout"}]}]}}` shape as Claude Code. Timeouts are in seconds. Hooks are on by default.
  - Events include `SessionStart`, `SessionEnd`, `PreToolUse`, `PostToolUse`, `UserPromptSubmit`, `Stop`, `SubagentStart` and `SubagentStop`, under the same names as Claude Code's.
  - The stdin payload carries `session_id`, `cwd`, `hook_event_name`, `tool_name` and `tool_input`. The shell tool is `Bash` with `tool_input.command`. **File edits are `apply_patch`, and the patch text is in `tool_input.command`: there is no `file_path`.** The matchers `Edit` and `Write` are aliases for `apply_patch`, so hexa's current `Write|Edit|MultiEdit` matcher would route Codex edits to `pre-edit`.
  - A hook blocks with exit 2 and the reason on stderr, or `hookSpecificOutput.permissionDecision: "deny"`; `Stop` takes `{"decision": "block", "reason"}` and continues the turn with the reason as a new prompt. Plain stdout is ignored on `PreToolUse` and added as context on `UserPromptSubmit`.
  - Project hooks run only once the operator trusts them in `/hooks`; trust is recorded against the hook's hash, so a changed hook is skipped until trusted again. The reference itself calls tool hooks "a useful guardrail, not a complete enforcement boundary".
- **Gemini CLI's hooks, from its hook and tool references as of 2026-11-30** (geminicli.com/docs/hooks/reference, /docs/reference/tools):
  - Configured under `hooks` in `.gemini/settings.json`, same group shape, timeouts in milliseconds.
  - Different event names: `BeforeTool`, `AfterTool`, `BeforeAgent` (after a prompt is submitted), `AfterAgent` (after the final response), `SessionStart`, `SessionEnd`. No subagent events.
  - Different tool names: `run_shell_command` with `tool_input.command`; `write_file` and `replace` with `tool_input.file_path`.
  - Exit 2 blocks with stderr as the reason. On exit 0, **stdout must be only a JSON object**: any other text fails parsing and the call is allowed. `AfterAgent` with `decision: "deny"` (alias `"block"`) sends the reason back as a correction prompt.
  - Project hooks are fingerprinted, and a new or changed hook warns before it runs. Gemini CLI's own page notes it was replaced for unpaid users on 2026-06-18, which makes it the second harness here, not the first.
- **The silent failure this invites.** Installing today's handlers into Codex unchanged would route every `apply_patch` to `pre-edit`, which finds no `file_path` and allows the edit. Every refusal would print nothing and permit everything: a gate that degrades silently, which this repository's lessons rank worse than no gate.
- **The paper is a source reading, not a measurement.** It shows the vocabulary converged; the field-level facts above come from each harness's own reference, and decision 7's fixtures are what hold hexa to them.

## Decision

1. **A harness-neutral hook call in `hexa-core/src/domain/hook_call.rs`, reached through `hexa-core/src/ports/hook_call.rs`.** A pure function turns one harness's stdin payload into the call hexa's handlers read:

   ```rust
   pub enum Harness { Claude, Codex, Gemini }

   pub enum ToolKind { Shell, Edit, Agent, Other(String) }

   pub struct HookCall {
       pub harness: Harness,
       pub event: HookEvent,          // SessionStart, SessionEnd, PreTool, PostTool, PromptSubmit, Stop, SubagentStart, SubagentStop
       pub tool: Option<ToolKind>,
       pub command: Option<String>,   // a shell call's command line
       pub paths: Vec<String>,        // every file an edit touches, as the harness wrote them
       pub prompt: Option<String>,
       pub session_id: Option<String>,
       pub cwd: Option<String>,
   }

   pub fn normalize(harness: Harness, raw: &serde_json::Value) -> Result<HookCall, PayloadError>;
   pub fn patch_paths(patch: &str) -> Vec<String>;
   ```

   The mapping: Claude Code's `Bash` and Codex's `Bash` are `Shell`; Gemini's `run_shell_command` is `Shell`. Claude Code's `Write`, `Edit` and `MultiEdit` and Gemini's `write_file` and `replace` are `Edit` with `tool_input.file_path`. Codex's `apply_patch` is `Edit` with the paths `patch_paths` reads from the patch's `*** Add File:`, `*** Update File:`, `*** Delete File:` and `*** Move to:` lines. Gemini's `BeforeTool`, `AfterTool`, `BeforeAgent` and `AfterAgent` are `PreTool`, `PostTool`, `PromptSubmit` and `Stop`.

2. **An edit or shell call hexa cannot read is refused, never allowed.** When `normalize` meets a `PreTool` call whose tool is `Shell` with no command, or `Edit` with no path it can read (an `apply_patch` whose patch names no file, a missing `file_path`, an unknown payload shape for a known tool name), the hook refuses the call with the code `hook-payload-unreadable`, naming the harness, the tool and the missing field. Calls to other tools pass through, as today.

3. **What a hook prints is rendered for the harness that called it.** `render(harness, event, verdict) -> HookOutput { exit: i32, stdout: String, stderr: String }` in the same module:
   - a refusal is exit 2 with the reason on stderr, for all three;
   - context for the model (the edit context `pre-edit` prints, the session banner, the route hints) is `{"hookSpecificOutput": {"hookEventName": <event as the harness names it>, "additionalContext": <text>}}` on stdout for Codex and Gemini, and stays as Claude Code takes it today;
   - holding a stop is `{"decision": "block", "reason": <text>}` for all three;
   - nothing else is written to stdout under Gemini, whose parser allows the call on any stray text.

4. **Every `hexa hook` subcommand takes `--harness claude|codex|gemini`, default `claude`, and reads only the `HookCall`.** The installed command names the harness (`hexa hook pre-edit --harness codex`), so a hook never guesses who called it. A guard test fails on any handler that reads `tool_input` or `tool_name` from the raw payload instead of the `HookCall`.

5. **`hexa init` and `hexa hook install --harness <h>` write that harness's configuration.** From templates beside `hexa-claude-settings.json`: `.codex/hooks.json` for Codex and the `hooks` section of `.gemini/settings.json` for Gemini, merged into what is there, never replacing another tool's hooks. The events map one to one for Codex. For Gemini, `PreToolUse` becomes `BeforeTool` with matchers `run_shell_command` and `write_file|replace`, `PostToolUse` becomes `AfterTool`, `Stop` becomes `AfterAgent`, `UserPromptSubmit` becomes `BeforeAgent`, timeouts are written in milliseconds, and the subagent hooks are not installed because Gemini has no such event; `hexa doctor` says so.

6. **A hook the harness has not trusted is reported, not assumed.** Both harnesses skip a project hook until the operator trusts it. Install prints the step that trusts them (`/hooks` in Codex; the warning Gemini shows on first run). Each `session-start` hook records, per harness, that hexa's hooks ran in this repository. `hexa doctor` and `hexa status` report each harness as `enforcing` (installed and seen running), `installed, never seen running` (with the step to trust them), or `not installed`. Advice in AGENTS.md is never reported as enforcement.

7. **Each harness is proven by its own documented payloads.** Guard tests feed recorded payloads, written from each harness's reference as of 2026-11-30, through the real `hexa hook` commands and check that: a `git commit` of project source is refused; a feature-sized edit with no gate is refused; an edit to a sealed test is refused, including through a Codex `apply_patch` that names the file only in its patch; an unreadable edit payload is refused (decision 2); and under Gemini, stdout parses as one JSON object or is empty. When a harness changes its payload, decision 2 refuses loudly and these fixtures are where the change is made.

## Phases

### H1. The neutral call and Codex

Decisions 1 to 4, decision 5 and 6 for Codex, and decision 7's Claude Code and Codex fixtures. The Claude Code path must behave exactly as before; its existing hook tests are the check.

### H2. Gemini CLI

Decision 5 and 6 for Gemini, and its fixtures.

## Features

| Feature | What it does | Phase |
|---|---|---|
| hexa's refusals in Codex | Codex sessions get the same commit, gate, lease and stop checks Claude Code sessions get | H1 |
| No silent pass on an unreadable payload | A hook that cannot read an edit's path or a shell command refuses it and says why | H1 |
| Enforcement status per harness | `hexa doctor` says, for each harness, whether hexa's hooks are installed and have actually run | H1 |
| hexa's refusals in Gemini CLI | The same checks in Gemini CLI sessions, under its own event and tool names | H2 |

## Consequences

- hexa's rules hold in Codex, and later Gemini CLI, as they do in Claude Code, once the operator trusts the hooks. Until then `hexa doctor` says they are installed but not running.
- A payload shape hexa does not recognise now blocks edits and shell calls in that harness. That is deliberate: a harness update that renames a field shows up as refusals with a named field, not as rules that quietly stopped applying.
- The handlers stop reading stdin themselves. Every hook test that builds a raw payload keeps working through `normalize` for Claude Code; tests for the other harnesses are added, not changed.
- Codex's reference says hooks are not a complete enforcement boundary, and neither are hexa's. The evidence gate, the sealed-test check at commit and the grade still decide what lands; hooks only refuse earlier.
- The efficacy eval proposed in PR #105 measures with-hexa in Claude Code only. With this built, a Codex arm becomes possible; that is the eval's decision, not this one.

## Impact Analysis

Decision type: modify and add. The hook layer's input and output change shape; nothing is deleted.

| Impact | What | When fixed |
|---|---|---|
| HIGH | Every handler in `hexa-cli/src/commands/hook/` reads the `HookCall` instead of the raw payload | H1 |
| MEDIUM | `hexa init` writes up to two more configuration files | H1, H2 |
| MEDIUM | AGENTS.md and the `/hexa-maintain` skill describe enforcement per harness | H1 |
| LOW | `hexa doctor` and `hexa status` gain a per-harness line | H1 |

Build gates for every phase: `cargo check --workspace`, `cargo test --workspace`, `hexa analyze . --grade A+ --exit-code`.

## Not decided here

- Cursor, OpenCode and other harnesses. Each needs its own reference read and its own fixtures; this ADR's neutral call is where they would plug in.
- Rewriting a tool call (Codex's `updatedInput`, Gemini's `hookSpecificOutput.tool_input`). hexa's hooks refuse or advise; they do not edit what the agent sends.
- A user-level install (`~/.codex/hooks.json`, `~/.gemini/settings.json`). Project-level only, as for Claude Code today.

## References

- arXiv 2609.00006, "Harness Engineering: Anatomy, Architecture, and Evolution of Coding Agents", Sections 6 and 8 and the April-to-July comparison: Codex adopting Claude Code's hook vocabulary, and Gemini CLI's veto hooks. The review is in the project's shared docs, "Review: Harness Engineering (arXiv 2609.00006) for hexa".
- Codex hook reference, learn.chatgpt.com/docs/hooks, read 2026-11-30.
- Gemini CLI hook reference and tool reference, geminicli.com/docs/hooks/reference and geminicli.com/docs/reference/tools, read 2026-11-30.
- PR #105: the efficacy eval, Proposed, not yet on this branch.

## Gate

`hexa spec verify ADR-2611300750`.
