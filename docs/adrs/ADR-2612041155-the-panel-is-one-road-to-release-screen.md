# ADR-2612041155: The panel is one "road to release" screen: every ADR's steps, checklist, running work and the button you press, on its own lane

**Status:** Accepted

**Built:** P1, P2 and P3 on 2026-12-04: P1 (the health header and the release gauge, §1-§2) at `bd439cc`; P2 and P3 (lanes, needs under the gauge, one-press buttons, the activity strip, four tabs, §3-§7) at `81a90ab`; §8 (release status counts) at `5f48e1f`. S01-S05 red at `9c71531`, S06-S18 red at `e991c6d`, S19 red at `e7dd89d`, S20 a guard vouched for by Gary. `hexa spec verify ADR-2612041155 --built` at `bf2e45c`: 20 passed, 0 failed, 0 pending.
> 2026-12-04 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
**Date:** 2026-12-04
**Amended:** 2026-12-05 by Gary: §4 and §7 move the needs that belong to no ADR from under the release gauge to above it. On 2026-12-05 the operator said: "move needs above the gauge too, amend the ADR". A UX audit of the panel the same day found that Road does not lead with what needs the person: the gauge, lanes and running work push the needs down. S09 and S11 change with it and are re-proved.
**Release:** 26.12.3
**Drivers:** On 2026-12-04 the operator said: "i need a better design for hexa-panel i dont want to keep switching tabs to know what is going on ... use graphics better layouts", "put my checklists and progress towards release charts", and "i need to see an overview of where we are in the release build, whats done and what is still needed to do". A three-designer review the same day (an audit, a "cockpit" layout and a "road to release" layout) found that every everyday question needs a tab switch. "What needs me?" needs the Inbox tab, which holds the only Accept button. "What's the checklist?" needs the Work tab, where ADR-2612040806 §5 moved it. "Did my answer land?" can't be answered at all, because an answered ask leaves no trace. Most Run buttons also jump to the Run tab, and many ask for a second Confirm.
**Amends:** ADR-2612040806 (§1's three blocks become the lanes below; §5's move of the loop and checklist to the Work tab is reversed).

## Context

ADR-2612040806 made the Overview three blocks: Ships next, Needs you and Running. That helped, but it still splits one ADR's story over three places and two tabs. The Accept button is on Inbox, the checklist is on Work, and a running `do run` is under Running with nothing tying it to the ADR it serves. The release block shows its state as prose ("10 of 15 scenarios have no test; built 0 of 1"), not as a picture.

The pane can draw Box, Text, Button (with `hotkey`), Input, Select, Link, Code, Markdown and Progress. There is no chart element, so graphics are block glyphs (█ ▓ ▒ ░), pips (● ◐ ○ ◆) and Progress bars.

Mockup, 72 columns:

```
 hexa 26.12.2 │ CI ✗ gates │ sup ● p99 $10 │ main ↑4 │ ⚙3 │ ◆2
──────────────────────────────────────────────────────────────────────
 ✓ v26.12.2  shipped 2h ago
 │
 ◉ 26.12.3  OPEN                         1 of 3 ADRs ready · 61%
 │ ██████████ ███████▓░░ ███◆░░░░░░
 │ ◆ CI "gates" fails on main 9cf70ed       [Ask Claude to fix it]
 │
 ├─▾ ADR-2612031730  Stale worktrees                       ◆ you
 │   accepted ● spec ● spec ok ● tests ◆ 5/15 ░░░ built ○
 │   ▶ Now (you): 10 scenarios need tests     [spec tests --only …]
 │
 ├─▾ ADR-2612041155  The panel is one screen            ▓ 2 of 4
 │   accepted ● spec ● spec ok ● tests ● built ◐ 2/4
 │   checklist ▰▰▱▱ 2/4   ✓1 header  ✓2 lanes  ◐3 activity  ○4 tabs
 │   ● do run "lanes fold" 4m
 │
 ├─▸ ✓ 1 ready  ADR-2612031602
 │
 ○ 26.12.4  2 ADRs · 0%                                            ▸
 ┆ 81 ADRs in no release                               [Scope one ▸]
──────────────────────────────────────────────────────────────────────
 ACTIVITY  ✓ accepted ADR-2612031730 14:02 · ✓ answered "Yes" 13:58
```

## Decision

1. **One header line says whether anything is wrong.** At the top, always: the hexa version, CI, the supervisor (running, pass, today's spend), main's unpushed and uncommitted counts, the number of running agents and processes, and a ◆ count of what needs the person. Each is a glyph and a short value. Where each is fine it shows ✓ or ●, so a healthy header needs no reading. At under 60 columns it takes two lines.

2. **The open release is drawn as a gauge.** A Progress bar shows the weighted share of steps done across the release. Under it is a segmented bar with one cell per ADR, each cell filled by how far that ADR has come: █ done, ▓ in progress, ◆ waiting on the person, ░ to do. Then the count of ADRs ready, and the tag step. The last shipped version is one line above it. With no release open, the screen says so, and offers to start the next release with the furthest-along unscheduled ADRs, each as a `+` button.

3. **Each ADR in the release is one lane, and everything about it sits in that lane.** A lane holds its id and title, and its five steps as pips: accepted, spec, spec accepted, tests, built. The tests and built steps carry counts ("tests 5/15"). The lane also holds:
   - the button the person needs for that ADR (Accept, answer an ask, defer);
   - the loop and its checklist when the loop's ADR is that ADR, with a progress count;
   - the running processes, agents and supervisor work that serve it.

   Each ADR appears once on the screen. Lanes are ordered: waiting on the person first, then the loop's ADR, then agent work, then done ADRs folded into one line. A lane folds and unfolds with ▾/▸.

4. **Needs that belong to no ADR sit above the gauge, directly under the header.** CI failing on main, an ask that names no ADR, and the supervisor's needs grouped by cause, capped at 5 with "and N more" (ADR-2612040806 §4). The one next step from `guide()` appears once, as `▶ Now`, in the lane it concerns, or with these needs above the gauge if it concerns no ADR (ADR-2612040806 §2). *(Amended 2026-12-05: was "under the gauge". What needs the person comes before how far the release has come.)* A command with a `<placeholder>` is never offered to run (ADR-2612040806 §3).

5. **A button runs on one press, and its result shows where it was pressed.** No tab change, ever. The row changes in place, to `◌ running…`, then `✓ <what happened>` or `✗ <hexa's refusal>`. A second Confirm is kept only for outward-facing verbs (`--send`, push), `supervise install`, self-update and a discarding worktree removal. Accepting an ADR or spec is one press with the default reason; a reason field opens only when asked for.

6. **An activity strip keeps the last outcomes.** The last three things that happened (a commit, an accept, an answered ask, a finished run) stay visible at the bottom, each with its time. An answered ask also stays in its lane for ten minutes as `✓ answered "<choice>"`, so the person sees that the answer was taken.

7. **Four tabs remain, for depth only: Road, Work, Run, Inbox.** Road is this screen. Work keeps agents and leases, worktrees, the working tree, the full supervisor list and the ADR board. Run keeps command output and history. Inbox keeps history only. The Features tab merges into Work, and To finish merges into the Needs above the gauge (housekeeping as a count). The per-section help texts, the 3-row footer, and the command text printed beside every button are removed.

8. **`hexa release status --json` gives each open ADR its counts.** Each open item gains `progress: {scenarios, tested, built_done, built_total}`, and the release gains `latest_tag_at`. The gauge and lanes read counts, never prose. The JSON shape only gains fields.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Health header | One line says whether CI, the supervisor, main or running work needs a look | P1 |
| Release gauge | A bar for the open release, and one cell per ADR filled by its progress | P1 |
| ADR lanes | Each ADR's steps, checklist, running work and button together, folded when done | P2 |
| One-press buttons | A press runs at once and shows its result in place, without changing tab | P2 |
| Activity strip | The last outcomes stay visible, including answers given | P3 |
| Four tabs | Road, Work, Run, Inbox: depth only, never needed to know what is going on | P3 |

## Consequences

- The person answers "is the release on track, what needs me, what is running, what is the checklist, did my answer land" from one screen.
- ADR-2612040806's sealed tests that check the three-block layout, the Work tab's checklist and the six tabs change through `hexa spec amend` against this ADR, not by editing them.
- The one-press change removes the confirm step that panel.test.tsx checks for committing verbs ("a verb that commits waits for Confirm"). That test changes with P2.
- Risk: a 48-column dock has room for about two unfolded lanes. Lanes waiting on the person unfold first, and the rest fold.

## Phases

### P1. Health header, release gauge, counts in release status

§1, §2, §8. Gate: `claude plugin test hexa-cli/assets/claude-mods/hexa-panel` and `cargo test -p hexa-cli --test release_progress_counts`.

### P2. Lanes, needs under the gauge, one-press buttons

§3, §4, §5. Gate: `claude plugin test hexa-cli/assets/claude-mods/hexa-panel`.

### P3. Activity strip, four tabs

§6, §7. Gate: `claude plugin test hexa-cli/assets/claude-mods/hexa-panel`.

## References

- ADR-2612040806 (the Overview it amends), ADR-2612031602 (releases)
- The design review of 2026-12-04: an audit and two layouts, "cockpit" and "road to release"
