# ADR-2612030826: Setup also installs the hexa-panel mod, which opens itself only in a hexa project

**Status:** Completed
> 2026-12-03 Completed: landed on main at 2b644c5; gate `cargo test -p hexa-cli --test adr_2610301129_spec` passed (hexa loop stage done)
> 2026-12-03 Accepted: Reviewed and approved (by Gary via other, recorded by Gary)
**Date:** 2026-12-03
**Built:** §1-§3 on 2026-12-03 at `07feeb4`: `hexa spec verify ADR-2612030826` 9 of 9 (§1-§2 in `hexa-cli/tests/adr_2612030826_spec.rs`, red at `c7bd17c` and rewritten through `hexa spec amend` at `edb236a`; §3 in the pane's own `tests/adr_2612030826.test.tsx`, red at `5744b8e`, run one test at a time by `scripts/test-mod-one.sh`). §3's tests need the `claude` binary, so they run on a machine with Claude Code, not in CI.
**Drivers:** On 2026-12-03 the operator built `hexa-panel`, a Claude Code mod that shows hexa's state beside the chat and drives its verbs, and asked for it to ship with hexa. It was committed to the embedded marketplace (`1a7b605`), so `claude plugin install hexa-panel@hexa` installs it by hand. The operator then asked that setup install it, as setup installs `question-alert`. ADR-2610301129 §4 fixes setup's list of mods to `["question-alert"]`.
**Amends:** ADR-2610301129 §4 (which mods setup installs).

## Context

ADR-2610301129 decided how hexa ships Claude Code mods: an embedded marketplace named `hexa` in `hexa-cli/assets/claude-mods/`, extracted by `hexa bootstrap` and `hexa dev init` to `~/.hexa/claude-mods/`, and installed at user scope through the `ClaudePlugins` port by `apply` in `hexa-core/src/ports/claude_mods.rs`. Setup passes `apply` one list of mods, the constant `MODS` in `hexa-cli/src/commands/claude_mods.rs`, which holds `question-alert` alone.

`hexa-panel` now sits beside it in the marketplace. It opens a pane on its own at session start, and every 10 seconds runs `hexa status --json`, `hexa adr board`, `hexa adr features`, `hexa finish --json`, `git worktree list` and `ps`. A user-scope install loads it in every Claude Code session on the machine, including sessions in projects that do not use hexa. There `hexa status` has no project to read, so the pane would open unasked and show an error, and the polling would run for nothing.

## Decision

1. **Setup installs `question-alert` and then `hexa-panel`.** `hexa bootstrap` and `hexa dev init` call `apply` with the extracted folder and `["question-alert", "hexa-panel"]`, in that order, and print one line per step as before. `--dry-run` names `question-alert@hexa, hexa-panel@hexa`. This replaces the list in ADR-2610301129 §4; the rest of §4 stands, and neither command's exit status depends on the mods.
2. **Setup installs only mods the embedded marketplace lists.** Every name in the list setup passes to `apply` is a plugin in `hexa-cli/assets/claude-mods/.claude-plugin/marketplace.json`, with a folder of that name beside it that holds `.claude-plugin/plugin.json` naming it and `hooks/hooks.json`. A name the marketplace lacks is a build-time failure of hexa's own tests, never a `claude plugin install` that fails on a user's machine.
3. **`hexa-panel` opens itself and polls only in a hexa project.** At session start, `hexa-cli/assets/claude-mods/hexa-panel/hooks/register.tsx` opens its pane and starts its 10-second refresh only when the session's working directory holds a `.hexa/` folder. Elsewhere it opens nothing, runs no command, and starts no timer. `/hexa-panel` is registered in every session; run where there is no `.hexa/`, it opens the pane with one line saying the folder is not a hexa project and naming `hexa init`.

## Features

| Feature | What it does | Phase |
|---|---|---|
| hexa-panel installed by setup | `hexa bootstrap` and `hexa dev init` install the hexa pane for the user, beside question-alert | |
| hexa-panel stays out of other projects | The pane opens and polls only where the project has `.hexa/` | |

## Consequences

- A new hexa user gets the pane with no extra step, and an edit to the embedded mod reaches them on their next setup, as with `question-alert`.
- In a project without `.hexa/`, the pane costs one file check at session start and nothing after.
- A user can remove it with `claude plugin uninstall hexa-panel@hexa`; as with `question-alert`, the next setup installs it again.
- The pane runs hexa and git commands with the user's permissions. Mods are not sandboxed (Claude Code's mod documentation); the pane asks for a confirm before any verb that commits, resets, costs inference or sends anything out.

## Implementation

- `hexa-cli/src/commands/claude_mods.rs`: `MODS` becomes `["question-alert", "hexa-panel"]`.
- `hexa-cli/assets/claude-mods/hexa-panel/hooks/register.tsx`: the `.hexa/` check in the `session.start` hook, and the `/hexa-panel` message where it is missing; its tests in `tests/panel.test.tsx`.
- Gate: `hexa spec verify ADR-2612030826`, with the sealed tests of ADR-2610301129 still passing.

## Applies-To: hexa-cli/src/commands/claude_mods.rs, hexa-cli/assets/claude-mods/

## References

- ADR-2610301129: hexa installs the question-alert Claude Code mod on setup (amended here, §4).
- ADR-2610221540: spec, red tests, seal.
- `1a7b605`: hexa-panel added to the embedded marketplace.
