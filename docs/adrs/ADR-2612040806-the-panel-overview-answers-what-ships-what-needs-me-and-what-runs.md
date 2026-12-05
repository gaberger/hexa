# ADR-2612040806: The panel's Overview answers three questions: what ships next, what needs me, and what is running

**Status:** Superseded
**Superseded-By:** ADR-2612041155
> 2026-12-04 Superseded: Gary decided (2026-12-04) that the Road screen replaces the Overview: ADR-2612041155 §3-§4 turn its three blocks into lanes and needs under the gauge; its placeholder and needs-cap rules carry over as 2612041155 S10/S11
> 2026-12-04 Accepted: Accepted in conversation ("accept") after reading the Overview redesign (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-04
**Drivers:** On 2026-12-04 the operator asked "what is our next release window", could not find the answer in the hexa panel, then shared a screenshot of the Overview and asked "do you think this is the best way to track hexa projects". The answer was no. That screenshot showed:
- 10 sections on one tab.
- Two next steps that disagreed. The top card said to seal tests with `hexa spec tests ADR-2612031602 --crate <crate dir>`, a command with a placeholder in it, for tests sealed the day before in 29ab773. The "Next step" box said `hexa loop stage done`, which was blocked.
- ADR-2612031602 four times: in the top card, Loop, Next step and Agents.
- "84 need you". In the supervisor's last pass, 76 of its 102 items had the same reason: "its gate does not pass on the default branch".

## Context

The panel (`hexa-cli/assets/claude-mods/hexa-panel/hooks/register.tsx`, installed under ADR-2612030826) has five tabs: Overview, Run, Inbox, Features, To finish. Every new piece of state has been added to Overview as another `<Section>`. Today those are, in order:
1. Release
2. the guide card
3. Running now
4. Loop
5. Next step
6. Agents
7. Supervisor
8. CI
9. Working tree
10. Worktrees
11. Decisions (ADRs)

Nothing decides what a section must earn to be on Overview, so the tab grows with every feature and the order means nothing.

Two things on it are actively misleading:

- **Two next steps from two sources.** The guide card comes from `guide()`, which reads the ADR's spec state. The Next step box comes from `hexa status`'s `next`. Each is correct about the thing it reads, and they disagree. A person who sees two "next" answers learns to trust neither.
- **"Needs you" is one item per ADR.** The supervisor (ADR-2611290029) reports each ADR on its own, and the panel shows the first 6 of them with a count. When one cause fails 76 ADRs at once (a broken gate on main, for example), the person sees 84 items. The fix for all 76 is one fix.

Other options considered:
- **Keep one tab and collapse the sections.** This hides the noise but keeps the two-next-steps contradiction and the meaningless order. Rejected.
- **A separate dashboard outside Claude Code.** hexa has no dashboard by design (CLAUDE.md: no database, no dashboard). Rejected.
- **Fix the supervisor to report one item per cause.** Grouping belongs where it is shown: `hexa supervise status --json` stays one item per ADR, so the supervisor's actions stay per ADR. The panel groups for reading. The supervisor may adopt the grouping later in its own ADR.

## Decision

1. **Overview holds three blocks, in this order, and nothing else:**
   - **Ships next.** The open release (ADR-2612031602): its version, done of total, each open ADR with what is missing, and its scope and defer buttons. When no ADR names a release, one line says so, with the count of unscheduled ADRs and a button to the place where they are scoped.
   - **Needs you.** What only the person can do (decisions 3 and 4).
   - **Running.** hexa processes running now; the supervisor in one line (running or not, last pass, actions, spend today); CI in one line.

   Every other section moves to a new **Work** tab (decision 5).

2. **There is one next step, and it comes from `guide()`.**
   - The Overview's Next step box goes away. `guide()` reads `hexa status`'s `next` as one of its inputs, so their disagreement is settled inside `guide()`, where a test can reach it.
   - When the ADR's spec is `sealed` with no pending scenarios, the step is never "Seal failing tests", whatever `next` says.
   - The card shows under "Needs you" when the step is the person's (`who: 'you'`). Otherwise it shows under "Running" as the agent's next step, with its "Ask Claude" button.

3. **A command with a placeholder is never offered to run or copy.**
   - Any command matching `<[^>]+>` (for example `<crate dir>`) is shown as text, with an "Ask Claude" action that names the command and asks for the placeholder to be filled in.
   - `guide()` and every Overview action go through one exported check: `export function runnable(cmd: string): boolean`.

4. **"Needs you" groups by cause and shows at most 5 groups.**
   - `export function groupNeeds(items: { adr: string; why: string; next: string }[]): NeedGroup[]`, with `NeedGroup = { why: string; adrs: string[]; next: string }`.
   - It groups the supervisor's person items by `why`, after removing any ADR id from it. It orders groups by size, largest first, with ties by first ADR id.
   - A group of one shows like today's item. A larger group shows as one line, `<n> ADRs: <why>`, with the first ADR's command as the example and a toggle that lists the ADRs.
   - Open asks (`hexa ask list`) come before the groups and are never grouped. Each keeps its own answer buttons, as today.
   - A failing CI run on the pushed head is one entry in "Needs you", next to "Ask Claude to fix it". It is not a section of its own.
   - At most 5 entries show in total (asks, groups and CI together). The rest show as `and <n> more: Work tab`.

5. **A Work tab holds what moved:**
   - Loop: stage, gate, checklist
   - Agents
   - the supervisor's full list, ungrouped, as today
   - Working tree
   - Worktrees
   - Decisions (ADRs)

   The tabs become Overview, Work, Run, Inbox, Features, To finish. Each keeps its keyboard key in that order.

6. **Each ADR appears once on Overview.** The release block lists ADRs by id. A step or group that concerns an ADR already in the release block names it without repeating its title.

## Features

| Feature | What it does | Phase |
|---|---|---|
| The Overview answers three questions | What ships next, what needs you and what is running, and nothing else | R1 |
| One next step | The panel shows one next step, never two that disagree | R1 |
| No placeholder commands | A command with a `<placeholder>` is offered to Claude to fill in, never to run or copy | R1 |
| Needs you, grouped | The same problem across 76 ADRs is one line with one fix, and at most 5 entries show | R2 |
| A Work tab | The loop, agents, worktrees, working tree, the full supervisor list and the ADR board, one key away | R2 |

## Consequences

- **The Overview fits on a screen**, and the order of its blocks says what matters.
- **The contradiction becomes testable.** `guide()` is pure and exported, so "sealed spec, no pending scenarios, never Seal" and "no placeholder is runnable" become tests in `tests/panel.test.tsx`.
- **Cost: the loop and the checklist are one key further away.** The session-start banner and `hexa status` still print both, and the next step on Overview comes from them.
- **Cost: grouping by text depends on the supervisor's wording.** Two causes worded differently become two groups. That is safe, because it never merges different causes. Rewording a `why` regroups the items, which is visible and harmless.
- **No change to any verb, port or JSON shape.** This changes only the panel. `hexa supervise status --json`, `hexa status --json` and `hexa release status --json` keep their shapes.

## Phases

### R1. One next step, no placeholders, three blocks

- `guide()` absorbs `next` (decision 2). Add `runnable()` (decision 3).
- Reorder the Overview into the three blocks and remove its Next step box (decisions 1 and 6). Sections not yet moved stay below the three blocks until R2.
- Gate: `claude plugin test hexa-cli/assets/claude-mods/hexa-panel` and `cargo test -p hexa-cli --test adr_2612030826_spec`. The second checks that the embedded mod still installs.

### R2. Grouped needs, and the Work tab

- Add `groupNeeds()` (decision 4), the 5-entry cap, and CI as an entry.
- Add the Work tab and move the remaining sections into it (decision 5).
- Gate: as R1, and `hexa analyze .`.

## Implementation

R1 then R2, each ending on its gate. R2 depends on R1, because both reorder the Overview.

### Impact analysis (decision type: modify)

| Artifact | Consumers | Blast radius |
|---|---|---|
| `guide()` in `register.tsx` | the Overview card; 13 calls in `tests/panel.test.tsx` | HIGH: a changed step is visible behaviour, so the tests must move with the spec |
| the Overview's sections | `tests/panel.test.tsx` (renders by section title) | HIGH: section titles move tabs |
| `Supervisor.forYou` | Overview's Supervisor section (`slice(0, 6)`) | MEDIUM: kept as is for the Work tab; grouping reads it |
| tab list and keys | `tests/panel.test.tsx`; the tab bar | LOW: keys renumber |

No Rust crate, port or verb consumes the panel. Run `cargo check --workspace` only to confirm the embedded asset builds.

## Gate

`hexa spec verify ADR-2612040806`

## References

- ADR-2612030826: setup installs the hexa-panel mod.
- ADR-2610301129: hexa's Claude Code mods and how they are installed.
- ADR-2612031602: releases; the source of the Ships next block.
- ADR-2611290029: the supervisor service, whose person items "Needs you" groups.
