# ADR-2611291407: Each numbered ADR decision is a node in the code graph

**Status:** Accepted
> 2026-11-29 Accepted: the owner asked for it (G, 2026-11-29: "write both ADR and accept" for the first two research techniques, then "Do all of them" for the other seven). Recorded by the agent that wrote it, on their behalf. Its spec is drafted by hand (no completion model was reachable), not accepted: `hexa spec accept` for it is the owner's.
**Date:** 2026-11-29
**Built:** D1 and D2 on 2026-12-01, `7e9e535`, on `claude/research-adrs-unbuilt`: `decisions_of` in `hexa-core/src/domain/adr_decisions.rs` and its port, read by the board, the spec author and the graph extractor (`hexa-graph/src/extract/adr.rs`); `Decision` nodes with `governs` and `cites` edges and `dangling-governs` build warnings; `hexa graph context` lists governing decisions; `hexa graph decisions` finds precedents by path or words; `hexa design brainstorm` puts them in its brief. `hexa spec verify ADR-2611291407`: 12 passed, each red at `3a9edaf`.
**Drivers:** G, 2026-11-29. A review of the AI Research Index against hexa (`hexa-research-review/techniques-for-hexa.md`, in the project's shared files) ranked decisions as first-class graph nodes seventh. Asked about the seven techniques after the first two, the owner said: "Do all of them". The source is Semantica (decisions as graph nodes with provenance on every fact: record a decision, trace its causal chain, find precedents), as the AI Research Index summarises it, with its caution that Semantica's own matcher is "intentionally simple": take the idea, not the dependency.
**Supersedes:** none. Extends the code graph (`hexa graph build`) and `hexa graph context`; leaves the ADR files and their format as they are.

## Context

- **ADRs are files, and the graph sees only their headings.** Markdown headings become generic `DocConcept` nodes (`hexa-graph/src/model.rs`). A numbered decision is not a node.
- **"Who imports this file" has an answer; "which decision governs it" does not.** `hexa graph consumers <path>` and `hexa graph context <path>` say what a file defines, uses and is used by. Nothing says that `hexa-core/src/domain/adr_features.rs` is governed by decision 4 of ADR-2611250845.
- **The links are already written down.** ADRs name the port and domain files they decide in backquotes, and the spec author already extracts those paths (`hexa-exec/src/spec_author.rs`).
- **Precedent search is a skill, not a query.** A new ADR finds earlier decisions through the `/hexa-adr-search` skill's text search.
- **Checking decisions against a ledger pays.** `hexa adr doctor` found 113 of 140 cited ADR ids resolved to no file (`docs/analysis/2609151900-adrs-as-memory-investigation.md`).

## Decision

1. **`hexa graph build` makes a `Decision` node for each numbered decision.** A new `NodeKind::Decision` in `hexa-graph/src/model.rs`. Its id is `<ADR id>§<n>`, its label the decision's bold lead sentence (or its first sentence when there is none), its file the ADR and its line the decision's first line. It carries the ADR's status.

2. **A decision governs the files it names.** Each backquoted path in the decision's own text that exists in the project gives a `governs` edge from the decision to that file's node. The ADR's own `cites` edges join it to each ADR id it names that has a file. A backquoted path that does not exist gives no edge and a `dangling-governs` warning in the build's output, naming the decision and the path.

3. **A retired decision stays, marked.** A decision of a Superseded, Rejected, Deprecated or Abandoned ADR keeps its node and edges with `retired: true`, so history can be traced; queries list active decisions first.

4. **The parsing is pure and shared.** The numbered decisions and their backquoted paths are read by `decisions_of(id, status, content) -> Vec<DecisionRef>` in `hexa-core/src/domain/adr_decisions.rs`, reached through `hexa-core/src/ports/adr_decisions.rs`. The board, the spec author and the graph extractor read decisions through it, so the three never disagree on what a decision is. The graph extractor lives in `hexa-graph/src/extract/`.

5. **`hexa graph context <path>` lists the decisions that govern a file.** Active first, then retired, each with its id, status and label.

6. **`hexa graph decisions <path or text>` finds precedents.** Given a path, the decisions that govern it or any file it imports. Given text, the decisions whose label or text match its words, ranked by how many match. JSON when stdout is not a terminal. `hexa design brainstorm` calls the same function and puts the top matches in its brief as precedents.

## Phases

### D1. Decision nodes and edges

Decisions 1 to 4.

### D2. Queries

Decisions 5 and 6.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Decisions in the code graph | Makes each numbered ADR decision a node linked to the files it names | D1 |
| Governing decisions for a file | Shows which decisions govern a file when you look it up | D2 |
| Precedent search | Finds earlier decisions about a file or a topic, also from design brainstorms | D2 |

## Consequences

- Before editing a file, an agent sees the decisions it is under, not only who imports it.
- A decision that names a file which no longer exists is visible at every graph build.
- A decision that names no file governs nothing in the graph. ADRs that name their files in backquotes, as the pipeline already asks, get the most from it.
- The board, the spec author and the graph read decisions through one function, which makes a change to the decision format one change.

## Impact Analysis

Decision type: add, and a refactor of who parses decisions (decision 4).

| Artifact | Change | Blast radius |
|---|---|---|
| `hexa-graph/src/model.rs`, `hexa-graph/src/extract/` | `Decision` kind, `governs` and `cites` edges | MEDIUM: consumers that match on `NodeKind` must handle the new kind |
| `hexa-core/src/domain/adr_board.rs`, `hexa-exec/src/spec_author.rs` | read decisions through `adr_decisions` | HIGH: both are covered by sealed specs (ADR-2611151030, ADR-2610221540); their tests must stay green unchanged |
| `hexa-cli/src/commands/graph.rs`, `hexa-cli/src/commands/design.rs` | `context` lists decisions; `decisions` verb; brainstorm precedents | LOW |

Build gates for every phase: `cargo check --workspace`, `cargo test --workspace`, `hexa analyze . --grade A+ --exit-code`, and `hexa spec verify --ci` for the sealed specs decision 4 touches.

## Not decided here

- Causal chains between decisions beyond `cites` (Semantica's provenance). The graph records what the ADRs say.
- Policy checks over decisions. `hexa adr doctor` remains the checker.

## Implementation

D1 then D2.

## References

- ADR-2611151030: the board, which reads decisions today.
- ADR-2610221540: the spec author's extraction of named files.
- The research review, technique 7.

## Gate

`hexa spec verify ADR-2611291407`.

## Notes from the build

- A retired decision that names a file since removed gives no `dangling-governs` warning: it is history, not drift. Its node and its edges to files that still exist stay.
- A backquoted span counts as a path only with a `/`, an extension and no whitespace; one holding a placeholder or pattern (`<`, `*`, `{`, `$` and the like), a `..` or `.` part, or a leading `/` is not one. A path that exists but is not otherwise indexed gets a file node so the edge has an end.
- `hexa graph build --no-docs` skips ADR decisions with the rest of the documentation.
- A build prints at most 20 warnings; the rest stay in the graph's `meta.warnings`.
- Precedent search counts shared words of three letters or more and leaves out a short list of common words ("the", "and", "with" …), so an idea's filler words do not rank every decision.
- `hexa graph decisions <path>` lists the decisions governing the file and the files it imports; a path is any argument that names a file node in the graph, and anything else is text.
- The spec author's prompt now lists each decision with the files it names (`§2 (names `a/b.rs`)`).
