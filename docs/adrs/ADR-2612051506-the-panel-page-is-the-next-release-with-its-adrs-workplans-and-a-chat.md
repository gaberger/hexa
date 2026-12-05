# ADR-2612051506: The panel page is the next release, with its ADRs, their workplans, its completion statistics, and a chat with the agent

**Status:** Accepted
> 2026-12-05 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-05
**Amended:** 2026-12-05, before any spec: decisions 9-17 added from the command and workflow review and the operator's "we need a hexa agent that understands all the tools and skills to use hexa and that is what dashboard is driven with" of the first page (no release open hid the release; 11 of 13 workplans name a historical ADR; notices could not be cleared; three sections repeated one another).
**Drivers:** On 2026-12-05, looking at the HTML panel (ADR-2612051106), the operator said: "it does not look live", "i also want a chat window to talk to the agent", "Release is first class, ADR belong to a Release and Workplans to an ADR", and "We always focus on the next release and give statistics for completion". The page was a copy of the terminal Road: with no release open it said "No release is open" in one line and gave the screen to a flat list.

## Context

`hexa release status --json` already knows the release model (ADR-2612031602): the open release with its done, open and deferred ADRs, the latest tag, and the ADRs and workplans in no release (`unscheduled_adrs`, `unscheduled_workplans`). `hexa release scope <ADR> <VERSION>` puts an ADR in a release; it is the person's step. A workplan names its ADR in its `adr` field. `hexa adr board --json` gives each ADR's five steps and built phases.

The page does not use that shape. It shows the release as one card among eight sections, hides everything when no release is open, and never shows a workplan under its ADR. The only way the person reaches the agent from the page is by answering an ask the agent put.

## Decision

1. **The page is about one release: the next one.** The release section is the page's main column and comes directly under the header and the needs cards. It is the open release; when none is open it is the next version (the version `hexa release status` would open next, above the latest tag), shown as "not scoped yet". The page never says only "No release is open". `PanelState.release` in `hexa-core/src/domain/panel.rs` carries `version`, `open`, `latest_tag` and `days_since_latest`.
2. **The release shows completion statistics.** `PanelState.release.stats`: ADRs done of total and the percent; how many ADRs are at each of the five steps (accepted, spec, spec accepted, tests, built); workplan tasks done of total across the release's workplans; open asks; ADRs deferred. Each number comes from the sources already read; one that cannot be computed is marked unavailable, never shown as 0.
3. **One tree: release, then its ADRs, then each ADR's workplans, then tasks.** `PanelState.release.adrs` is the ADRs in the release, each with its state, five steps, built phases and `workplans`: the workplans whose `adr` names it, each with its status and tasks done of total. The page draws it as one tree; an ADR row opens to its workplans, a workplan row to its tasks. The gauge of ADR-2612041155 §2 stays, one segment per ADR.
4. **What is in no release is shown as waiting for one, and can be scoped from the page.** Under the tree: "Waiting for a release", the unscheduled ADRs, each with its workplans, and the workplans that name no ADR in any release. Each unscheduled ADR has a button that puts it in the shown release: a new allow-list action `scope` on `POST /act`, which runs `hexa release scope <ADR> <VERSION>` as the named person (`hexa.person`; refused when none is named, as accept is).
5. **The page says how fresh it is.** The header's live chip shows the seconds since the last state arrived, counting each second, and says so when the stream is lost.
6. **The page has a chat with the agent.** A new verb, `hexa chat`, with `send` (the person's message), `reply` (the agent's) and `list --json`; the messages are lines in `.hexa/chat.jsonl` (`hexa-core/src/domain/chat.rs`, port `ChatStore` in `hexa-core/src/ports/chat.rs`). The page's chat panel posts the allow-list action `say` with the text; the server records it with `hexa chat send` as the named person. The Stop hook and the prompt hook hand each undelivered message to the running session as the person's words from the panel, the way an ask answer is handed over, and tell the agent to answer with `hexa chat reply`. The page shows the thread, and for each of the person's messages whether a session has received it. When no session is listening the page says so; the message waits.
7. **A chat message is the person's instruction, under the page's safety rules.** It is accepted only with the token and the page's own Origin (ADR-2612051106 §5), is refused when no person is named, is drawn with `textContent`, and is limited to 4000 characters. `say`, `scope`, `dismiss` and `defer` are the only actions this ADR adds to the allow-list.
8. **The terminal pane is not changed by this ADR.**
9. **Cards speak plainly.** The page's title is the project and the release, not "Road". A card shows a plain title and one primary button; a command line, a path or a run id sits behind a "details" disclosure, never in the title. The words "loop" and "stage" do not appear as headings.
10. **"Waiting on you" holds only what the person can act on, once.** Supervisor notices with the same cause are one card with a count. A notice can be dismissed: the allow-list action `dismiss` runs `hexa supervise dismiss <key> --by <person>`, a new verb that records it in the supervisor's state so the notice leaves the page, the pane and `hexa supervise status`. A step that is the agent's is never shown under "Waiting on you".
11. **One "Working now" section replaces Loop, Running and the lanes' run lines.** Each live session or supervisor step is one row with a ticking elapsed time. A claimed task with no live process that is older than six hours is shown as stalled and is not counted as running. The supervisor reads "idle: nothing is in the release" when that is why it does nothing.
12. **Activity is what happened in the project, not what was pressed on the page.** Commits on main, acceptances, asks answered and received, supervisor passes and tags, newest first, read from git and hexa's records.
13. **A new state updates the page in place.** Text being typed, the scroll position and the rows the person opened survive every update.
14. **Statistics count only what belongs to the release.** A workplan that names no ADR on the board is listed under "Workplans with no decision" with the reason, and is not counted. A workplan with no tasks reads "not planned yet", never 0%. The statistics of decision 2 also give: scenarios with a sealed test of total, phases built of total, how many items wait on the person, and the days left in the release's month (the release script refuses a version from another month). Housekeeping (`hexa finish` items) is one collapsed line with a count.
15. **An ADR can be deferred from the page, and a complete release says how to ship.** The allow-list action `defer` runs `hexa release defer <ADR> <VERSION> --reason <text> --by <person>`; the reason is required. When `hexa release check` passes, the release reads "ready to ship" and shows the release command to copy. The page never tags or pushes.
16. **The dashboard is driven by one hexa agent.** The chat's other end is the hexa agent: the lead agent definition hexa ships (`hexa-cli/assets/agents/hexa-lead.md`), run by hexa in this project with every hexa skill installed, on the frontier tier (read from `inference.tier_models`; no model is named here). `hexa chat send` starts it when it is not running and continues the same conversation when it is; it does not depend on a Claude Code session being open. Its replies are `hexa chat reply` lines, its work shows in "Working now", its questions are asks, and its cost is in `hexa spend`. It works under the project's hooks and gates like any agent: it never accepts a spec or an ADR, and an outward-facing step is an ask to the person. The definition gains a section that lists every verb group and skill and when each applies, generated from `hexa describe` and `hexa skill list` so it cannot go stale. An open Claude Code session still receives the person's messages through its hooks (decision 6) when the project sets `panel.chat.agent` to `session`; the default is the hexa agent.
17. **hexa names the next release, and a workplan's phase is done when its tasks are.** `hexa release status --json` always carries `next_version`: the open release, else the newest tag's patch plus one in the current month, else `YY.M.0` when the month has changed (`hexa-core/src/domain/release_scope.rs`). A workplan phase counts as done when every task in it is done; a phase has no status of its own, and reading one held every release open.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Release-first page | The page is the next release: its ADRs, each ADR's workplans, and what waits for a release | P1 |
| Release statistics | Completion numbers for the release: ADRs, steps, workplan tasks, asks | P1 |
| Scope from the page | Put a waiting ADR in the release with one press | P2 |
| Chat with the hexa agent | Write to the hexa agent from the page and read its replies; it starts when written to | P3 |
| Plain, in-place page | Plain cards, one Working now section, real activity, dismissable notices, updates in place | P1 |
| Defer from the page | Move an ADR to a later release with a reason | P2 |

## Consequences

- The person reads the project as a release and how far it is, and sees every workplan under the decision it serves.
- A workplan with no ADR, and an ADR in no release, become visible as such; today there are 15 such ADRs and 13 such workplans.
- The chat reaches an agent only while a session runs, and only when that session next stops or takes a prompt: it is not instant, and the page says which messages have been received.
- A message typed in the page directs the agent. The token, the Origin check and the named person are what stand between a web page and that.

## Implementation

### P1. The release tree and its statistics
`hexa-core/src/domain/panel.rs` (`Release`, `ReleaseStats`, `ReleaseAdr`, `PlanRef`), the workplan read through `PanelSource` in `hexa-core/src/ports/panel.rs`, the page under `hexa-cli/assets/panel-web/`.

### P2. Scope from the page
The `scope` action in `hexa-cli/src/commands/panel.rs`, with the person check.

### P3. Chat
`hexa-core/src/domain/chat.rs`, `hexa-core/src/ports/chat.rs`, `hexa-cli/src/commands/chat.rs`, the `say` action, the hook hand-over, the page's chat panel.

Gate: `cargo test -p hexa-cli --test adr_2612051506_spec`, and the page looked at in a real browser with a live update timed.

## References

- ADR-2612051106 (the HTML panel)
- ADR-2612041155 (the Road screen; the gauge)
- ADR-2612031602 (release scope: `hexa release status`, `scope`, `defer`)
