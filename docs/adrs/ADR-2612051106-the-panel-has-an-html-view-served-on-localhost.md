# ADR-2612051106: The panel has an HTML view, served on localhost, that shows and does what the pane does

**Status:** Accepted
> 2026-12-05 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-05
**Built:** P1 and P2 on 2026-12-05 at `79a0e84`, merged to main at `5fb2c54`: `hexa panel serve` and `hexa panel open`, the page, live refresh, `POST /act` over the allow-list, and the `CLAUDE.md` wording (§7). S01-S22 red at `26790b7`, sealed at `9de2d1c`; on main, `cargo test -p hexa-cli --test adr_2612051106_spec`: 22 passed, 0 failed. P3 (the pane's "Open in browser" button) is not built yet.
**Drivers:** On 2026-12-05 the operator said, after the Road redesign of the terminal pane (ADR-2612041155) was installed: "isnt a mod just html, why cant we create a rich dashboard", "why is hexa-panel not look like a webpage?" and "wtf why do we still have this texct based panel why cant we use html". A Claude Code mod in a terminal draws character cells only (Box, Text, Button, Raster; Image only in some terminals): no HTML, no CSS, no fonts. The richest the pane can do is bordered cards and colour cells, and the operator finds it hard to read.

**Built:** P1, P2 and P3 on 2026-12-05, `79a0e84` and `807d24e`, on `worktree-agent-a1dc24d0dabf0f83a`: `PanelState` and its rules (`hexa-core/src/domain/panel.rs`), `PanelSource` and `PanelClock` (`hexa-core/src/ports/panel.rs`), `hexa panel serve` and `hexa panel open` (`hexa-cli/src/commands/panel.rs`), the page (`hexa-cli/assets/panel-web/index.html`), the pane's "Open in browser" button, and the wording in `CLAUDE.md`, `AGENTS.md`, `README.md` and `ARCHITECTURE.md`. `hexa spec verify ADR-2612051106`: 22 passed, each red at `26790b7`. The pane's suite: 141 passed. Not yet looked at in a browser by its builder; the page is drawn under node in S03, S04, S15 and S17.

## Context

The pane (`hexa-cli/assets/claude-mods/hexa-panel`) reads hexa's JSON (`hexa status --json`, `hexa adr board --json`, `hexa release status --json`, `hexa ask list --json`, `hexa supervise status --json`, `hexa finish --json`, git) every 10 seconds and draws the Road: header, needs, release gauge, lanes, loop, running work. Its buttons run hexa verbs (accept a spec or ADR, answer an ask, mark a step done, close a stage) or hand a step to Claude.

Nothing in the terminal can draw a web page. A browser can, and Rex forwards a localhost link to the machine the operator sits at (`rex open`). `CLAUDE.md` says hexa has "no dashboard"; the rule it protects is that no verb depends on a long-running process (founding-goals.md does not name dashboards). An opt-in page that every verb works without keeps that rule.

## Decision

1. **`hexa panel serve` serves one HTML page on 127.0.0.1.** A new verb in `hexa-cli/src/commands/panel.rs` (a primary adapter) binds 127.0.0.1 on a free port, prints the URL with a random token, and serves the page and its JSON. `hexa panel open` starts it when it is not running and opens the URL (`$BROWSER`, else `rex open`, else prints it). It exits after 30 minutes with no page connected. No other verb starts it or needs it.
2. **The page shows what the Road shows, from the same sources.** The server reads the same hexa JSON the pane reads and returns it as one `PanelState` (`hexa-core/src/domain/panel.rs`: header, needs, release, lanes, loop, running, activity). The read is a port, `PanelSource` in `hexa-core/src/ports/panel.rs`, so a test drives it with fixtures. The page is laid out as the Road (ADR-2612041155 §1-§6, needs above the gauge per its §4 amendment): a header line of health chips, then what needs the person as cards, then the release as a real progress bar with one segment per ADR, then a lane per ADR with its five steps, its checklist and its running work, then the activity strip.
3. **It refreshes itself.** The page holds one server-sent-events stream; the server pushes a new `PanelState` when `.hexa/` or `docs/` changes, or every 10 seconds.
4. **A button does what the pane's button does, under the same rules.** `POST /act` takes one action from an allow-list: accept a spec or ADR (as the named person, `hexa.person`, refused when none is named), answer an ask (`hexa ask answer`, which reaches Claude through the stop hook as it does today), mark a checklist step done, close the stage (`hexa loop stage done`), and run a read-only verb. Anything else is refused. The confirm rules are ADR-2612041155 §5's: only outward-facing and discarding actions ask a second time. A button never offers a command with a `<placeholder>` and never offers a step hexa will refuse (the pane's `blockedReason` rules).
5. **It is safe on a shared machine.** It listens on 127.0.0.1 only; every request carries the token and a same-origin `Origin`; the page loads no third-party script, font or stylesheet (it is one embedded asset, served from the binary via rust-embed). The page builds its DOM with `createElement` and `textContent`, never `innerHTML` with data from hexa (CLAUDE.md security rule).
6. **The terminal pane stays and links to the page.** The pane keeps working as it does. Its header gains an "Open in browser" button that runs `hexa panel open`.
7. **`CLAUDE.md` changes "no dashboard" to "no dashboard any verb depends on".** The page is opt-in, like `hexa supervise serve`.

## Features

| Feature | What it does | Phase |
|---|---|---|
| HTML panel | `hexa panel open` shows the Road as a web page on localhost, refreshing itself | P1 |
| Act from the page | Accept, answer, mark done and close from the page, under the pane's rules | P2 |
| Open from the pane | The terminal pane's "Open in browser" button | P3 |

## Consequences

- The operator reads hexa's state as a web page: real type, colour, spacing and progress bars.
- Two views of one state: the page and the pane must agree. Both read the same JSON; `PanelState` is the page's contract and is tested against fixtures. The pane is not ported to it in this ADR.
- A new long-running process exists while the operator has the page open. It is opt-in and nothing depends on it.
- A local web server is new attack surface: bound to loopback, token-gated, origin-checked, with an action allow-list.

## Implementation

### P1. Serve the Road, read-only
`hexa-core/src/ports/panel.rs` (`PanelSource`), `hexa-core/src/domain/panel.rs` (`PanelState`, built from the JSON), `hexa-cli/src/commands/panel.rs` (`serve`, `open`), the page under `hexa-cli/assets/panel-web/`. Server-sent events. Token and origin checks.

### P2. Actions
`POST /act` with the allow-list of §4, the person check, the confirm rules and the refusal rules; the result shows on the card that was pressed.

### P3. The pane links to the page
The pane's header button; `CLAUDE.md` wording (§7).

Gate: `cargo test -p hexa-core -p hexa-cli --test adr_2612051106_spec` and a run of the page against a fixture state.

## References

- ADR-2612041155 (the Road screen, amended 2026-12-05: needs above the gauge)
- ADR-2612040806 (one next step; no placeholder offered)
- ADR-2612030826 (setup installs the pane)
- ADR-2611290029 (`hexa supervise serve`, the other opt-in long-running process)
