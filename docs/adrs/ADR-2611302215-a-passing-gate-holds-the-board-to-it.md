# ADR-2611302215: A passing gate holds the board to it, and `hexa adr gates --record-built` writes the line

**Status:** Accepted
> 2026-12-01 Accepted: the owner accepted its spec on gaberger/hexa#110 ("/accept ADR-2611302215", `5724c0a`). Recorded by the implementing agent.
**Date:** 2026-11-30
**Built:** proven by its recorded gate passing on 2026-12-01 at `53cd5d2` (`hexa adr gates --record-built`).
**Drivers:** The owner, 2026-11-30, on `hexa adr features` reading 13 of 118 features done: "how do we only have 13 ouf 118", then "this is critical for hexa to track". On main at `06c92f5` the board read 4 of 90 units built and the features verb 5 of 91 completed, while the CI run of that commit passed 80 ADR gates. The board counts a unit built only from a `**Built:**` line or a `Completed` status (ADR-2611151030), and only 4 ADRs carried one: every ADR older than the convention read as not built. A backfill (the same pull request as this ADR) adds the line to 66 of them. Nothing stops the count from falling behind again: an ADR can be accepted, built and gated green, and still read `accepted` forever because nobody wrote the line.
**Supersedes:** none. Extends ADR-2610271110 (the ledger's `adr.unbuilt`) with its mirror image, and ADR-2611151030 (the board) is unchanged: progress stays a reading of the ADR's text.

## Context

- **The two records disagree, and nothing notices.** `hexa adr gates --ci` runs every ADR's recorded gate in CI. `hexa adr board` and `hexa adr features` read `**Built:**` lines. An ADR whose gate passes and which carries no line is "proven" by one and "not built" by the other.
- **A passing gate does not prove the whole decision.** Reading the 76 Accepted ADRs whose gate passed at `06c92f5` and which had no line, 10 say in their own text that part of the decision is not built: ADR-2609151930 (items 3 to 5), ADR-2609160300 (items 2 and 3), ADR-2610092245 (phases 2 and 3), ADR-2610221540 (phase 5), ADR-2611051850 (`hexa spec retire`, the live subagent run), ADR-2611152035 (its gate covers §4 only), ADR-2611161600 (re-sealed tests), ADR-2611161800 (the SubagentStop slice), ADR-2611161830 (slices 3 and 4), ADR-2611191120 (`runner_ran`). The project already recorded this as a lesson (`lesson:adr-drift`: "a decision can go unbuilt under a green gate"). So the board must not simply count a passing gate as built: that would report these ten as done.
- **The shape already exists for the opposite case.** ADR-2610271110 declares a decision whose gate fails (`adr.unbuilt`), fails the run when a declared gate starts passing, and pins hexa's own list so it may only shrink. What is missing is the declaration for a gate that passes on a decision only partly built, and a run that fails when a passing gate and the board disagree.

## Decision

1. **A passing gate holds the board to it.** When an ADR whose status is `accepted` has a recorded gate that passes, and the board reads it as not built (`adr_board::analyze` gives `State::Accepted` or `State::Building`), its verdict in `hexa adr gates` is `Fails` with the message `<id>'s gate passes but the ADR reads as not built: add a **Built:** line (hexa adr gates --record-built), or declare what is not built in adr.partial`. A Proposed ADR is not held: a `**Built:**` line on it would put its status behind its evidence (ADR-2611151030 §6). An ADR the board reads as built, retired or unknown is judged as before. The function is
   `pub fn hold_to_board(adr: &str, verdict: Verdict, status: &str, state: State, partial: &Partial) -> Verdict` in `hexa-core/src/domain/gate_ledger.rs`. It changes only a `Verdict::Passed`; every other verdict is returned unchanged.
2. **A gate that passes on a decision built only in part is declared.** `.hexa/project.json → adr.partial` maps an ADR id to one line saying what is not built. Its type is `pub type Partial = BTreeMap<String, String>;` in `hexa-core/src/domain/gate_ledger.rs`. A declared ADR whose gate passes gets `Verdict::Partial { reason }`: `hexa adr gates` prints it on its own line with the reason, counts it separately in the summary (`N partial (declared)`), and does not fail for it. It is never counted as passed. A declared ADR whose gate does not pass is judged as before.
3. **The declaration is checked.** `pub fn partial_errors(partial: &Partial, unbuilt: &Unbuilt, gated: &BTreeMap<String, bool>, built: &BTreeMap<String, bool>) -> Vec<String>` returns one error per bad id, in id order. An id in `adr.partial` fails the run when it names no ADR in `docs/adrs/`, names one that records no gate, is also in `adr.unbuilt`, or names an ADR the board reads as built (the declaration is stale: take it off `adr.partial`). `gated` maps every ADR id to whether it records a gate; `built` maps every ADR id to whether the board reads it as built.
4. **`hexa adr gates --record-built` writes the line.** It runs every gate as `hexa adr gates` does. Then, for each ADR that decision 1 failed and that has no `## Phases`, it inserts one line, `built_line(date, commit)`, directly below the ADR's `**Date:**` line:
   `**Built:** proven by its recorded gate passing on <date> at `<commit>` (`hexa adr gates --record-built`).`
   `<commit>` is HEAD's 7-character id and `<date>` is today in UTC, `YYYY-MM-DD`. The insertion is `pub fn with_built_line(content: &str, line: &str) -> Option<String>` in `hexa-core/src/domain/gate_ledger.rs`, which returns `None` and changes nothing when the ADR has no `**Date:**` line, already has a header `**Built:**` line outside a code fence, or has a `## Phases` section. An ADR with phases is named and not written: which phase a single gate proved is the author's to say. It writes the files and commits nothing; it prints each file it wrote, and the run's exit code is what it would have been after the writes. It refuses before running any gate when tracked files differ from HEAD (`dirty-tree`), because the commit it names must be the tree the gates ran on, and it refuses with `--ci` (`record-in-ci`): CI writes nothing.
5. **Undeclared, unheld ADRs are judged as before.** For a Proposed ADR, an ADR the board reads as built, and an ADR whose gate does not pass, `hold_to_board` returns the verdict `judge` gave. Declaring nothing and holding nothing changes nothing: on a tree where every Accepted ADR with a passing gate carries its line, `hexa adr gates` prints what it prints today.
6. **hexa's own `adr.partial` may only shrink.** hexa declares the ten ADRs in Context and ADR-2611291346 (amended 2026-12-01, below), each with what its text says is not built. A ledger test pins the list at at most those eleven ids, and requires ADR-2611291346 among them. A new entry fails it. Building the rest of one, adding its `**Built:**` line and removing it is the only way the list changes.
7. **The judgement is pure.** `hold_to_board`, `partial_errors`, `built_line` and `with_built_line` in `hexa-core/src/domain/gate_ledger.rs` decide, reached through `hexa-core/src/ports/gate_ledger.rs`; `Verdict` gains the variant `Partial { reason: String }`. `run_gates` runs the gates, reads both declarations and the board's reading of each ADR, writes the lines under `--record-built`, and prints.

## Consequences

- The built count cannot fall behind the gates. A change that makes an ADR's gate pass fails CI until the same change carries the `**Built:**` line or declares what is still missing. That is the close-out rule ("credit is part of the change") enforced, not asked for.
- The eleven partial ADRs stay `accepted` or `building` on the board, with the reason in `.hexa/project.json`, instead of reading as either done or forgotten.
- The `Released` column of `hexa adr features` reads the commit a `**Built:**` line names. A line written by `--record-built` names the commit the gate was proven at, which may be later than the build: the release it gives is an upper bound. The 66 backfilled lines name `06c92f5` and read "not released" until the next release.
- `run_gates` in `hexa-cli/src/commands/adr/mod.rs` is also changed by the open pull request #101 (`adr.unconfined`). The two touch the same function; whichever merges second resolves a small conflict there and in `.hexa/project.json`.

## Amendment, 2026-12-01: ADR-2611291346 joins `adr.partial`

Pull request #101 merged to main while this ADR's pull request was open. It brought ADR-2611291346 (a gate runs model-written code inside a confinement): Accepted, with phases S1, S2 and S4 built and decision 7 not built, so the board reads it `building`, and its gate passes in main's CI. Under §1 that fails the gates run unless it is declared partial, and §6 as accepted pinned the list to the ten ADRs in Context. The owner chose, on 2026-12-01, to declare it ("Amend it"): §6 now pins eleven ids, ADR-2611291346 among them, with the reason "decision 7 is not built". The rule that the list may only shrink is unchanged from here on.

## Not decided / not built here

- Whether a gate covers every numbered decision of its ADR. That is ADR-2610221540's spec and sealed tests; this ADR only stops a passing gate and the board from disagreeing silently.
- A per-phase gate. An ADR with phases is held (the board must read every phase built) but `--record-built` does not write for it.

## Gate

`hexa spec verify ADR-2611302215`

## References

- ADR-2610271110: a decision not yet built is declared, and the declaration may only shrink (the shape this mirrors)
- ADR-2611151030: `hexa adr board` reads what is built from `**Built:**` lines
- ADR-2611250845: `hexa adr features` and the `Released` column
- ADR-2609132122: `hexa adr gates`, the decision record as a regression suite
