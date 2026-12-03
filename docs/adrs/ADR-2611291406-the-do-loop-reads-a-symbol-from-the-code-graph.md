# ADR-2611291406: The do-loop reads a symbol from the code graph

**Status:** Accepted
> 2026-11-29 Accepted: the owner asked for it (G, 2026-11-29: "write both ADR and accept" for the first two research techniques, then "Do all of them" for the other seven). Recorded by the agent that wrote it, on their behalf. Its spec is drafted by hand (no completion model was reachable), not accepted: `hexa spec accept` for it is the owner's.
**Date:** 2026-11-29
**Built:** R1 and R2 on 2026-12-01, `5ab90ec`, on `claude/research-adrs-unbuilt`: `end_line` on graph nodes from the syntax tree, `GraphStore` in hexa-graph's ports, `slice_symbol` and its port, the `repo_read_symbol` tool in the do-loop's schema, and the prompt advice held until a bench verdict is recorded at `docs/benchmarks/ADR-2611291406.json`. `hexa spec verify ADR-2611291406`: 13 passed, each red at `84833fc`; S04's fixture amended by G.
**Drivers:** G, 2026-11-29. A review of the AI Research Index against hexa (`hexa-research-review/techniques-for-hexa.md`, in the project's shared files) ranked graph-anchored sparse reads sixth. Asked about the seven techniques after the first two, the owner said: "Do all of them". The sources are SparseRead (a layer in front of an agent's read tools that passes bounded, source-anchored slices and falls back to a full read when needed; up to 92.9% fewer tokens with quality held or better in 97% of settings, per its paper) and Anthropic's "Code execution with MCP" (load only what is needed), as the AI Research Index summarises them.
**Supersedes:** none. Adds a tool beside `repo_read`; changes neither it nor the graph's existing nodes.

## Context

- **The do-loop reads by line range.** `repo_read` (`hexa-exec/src/tools/repo_read.rs`) takes an offset and a limit, 32 KB by default. `compress.rs` then keeps the head and tail of each observation whatever the task needs.
- **This hurts most where the do-loop runs.** Local models have small context windows, and a model that reads a 2,000-line file to see one function has spent most of its window.
- **hexa already knows where each symbol is.** The code graph (`hexa-graph/src/model.rs`) has function, struct, trait and other symbol nodes with the file and the 1-based line they start on, and import and call edges between them. SparseRead has to infer what hexa's graph records.
- **The graph records where a symbol starts, not where it ends.** A node has `line` and no end, so a span cannot be cut from the graph alone today.
- **A stale graph answers about old code** (AGENTS.md). Any read from it must know when to stop trusting it.

## Decision

1. **A `repo_read_symbol` tool returns a symbol's definition and its neighbourhood.** In `hexa-exec/src/tools/repo_read_symbol.rs`. Input: a symbol name, and optionally the file it is in. Output: the definition's text from its first to its last line, the signatures (one line each) of the symbols it calls, the files and lines of its consumers (at most 20), and the graph's freshness for that file.

2. **The graph records where each symbol ends.** `Node` in `hexa-graph/src/model.rs` gains `end_line` (1-based, 0 when unknown), filled by the extractors from the syntax tree. A graph built before this change reads with `end_line` 0.

3. **The tool falls back to a whole read, and says why.** It returns a `repo_read` of the file, capped as today, with `fallback: <reason>`, when the graph is missing, when the file was modified after the graph was written (the rule `hexa graph` already uses, `newer_than_graph` in `hexa-cli/src/commands/graph.rs`), when the symbol is not in the graph, or when its `end_line` is 0. A name that matches more than one symbol returns the candidates (file, line, kind) and no text, so the model chooses.

4. **The tool reads the graph through hexa-graph's port.** It never opens `.hexa/graph/graph.json` itself. The span cut and the fallback choice are a pure function, `slice_symbol(graph_node, file_text, newer_than_graph: bool) -> SymbolRead`, in `hexa-core/src/domain/symbol_read.rs`, reached through `hexa-core/src/ports/symbol_read.rs`.

5. **It is offered beside `repo_read`, and preferred only on a measurement.** The do-loop's curated tool schema (`direct_react.rs`) lists both. The system prompt starts recommending `repo_read_symbol` first only when `hexa bench agentic --repeat` (ADR-2611291345) shows fewer tokens per solved task with the pass rate not worse, outside the noise floor.

## Phases

### R1. Spans in the graph

Decision 2.

### R2. The tool

Decisions 1, 3, 4 and 5.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Symbol spans in the graph | Records where each function or type ends, not only where it starts | R1 |
| Read a symbol by name | Lets the agent read one function or type with what it calls and who uses it, instead of a whole file | R2 |

## Consequences

- A local model can read what a task needs and keep its window for reasoning. How much it saves is measured on the bench, not taken from the paper.
- The graph grows by one number per node.
- A stale graph costs a whole read, never a wrong slice: the fallback is keyed to the file being newer than the graph.

## Impact Analysis

Decision type: add.

| Artifact | Change | Blast radius |
|---|---|---|
| `hexa-graph/src/model.rs`, `hexa-graph/src/extract/` | `end_line` | MEDIUM: the graph file's shape; old graphs still read |
| `hexa-exec/src/tools/repo_read_symbol.rs`, `hexa-exec/src/tools/mod.rs`, `direct_react.rs` (tool schema) | new tool | LOW |
| `hexa-core/src/domain/symbol_read.rs`, its port | new | LOW |

Build gates for every phase: `cargo check --workspace`, `cargo test --workspace`, `hexa analyze . --grade A+ --exit-code`.

## Not decided here

- Inferring what evidence a task still needs (SparseRead's planner). The model asks for a symbol by name.
- Symbol reads in Go and TypeScript beyond what the extractors already parse.

## Implementation

R1 then R2.

## References

- ADR-2611291345: the measurement decision 5 waits on.
- The research review, technique 6.

## Gate

`hexa spec verify ADR-2611291406`.

## Notes from the build

- The graph has no entity-to-entity edges (`Calls` is reserved), so a symbol's callees are the graph's symbols that its definition calls by name: a whole word followed by `(`. Where a name is defined more than once, the definition in the same file wins.
- A consumer's line is the first whole-word use of the name in that file, which is often its import.
- A span the graph records that no longer fits the file is a whole read with `span-outside-file`, a fifth reason beside the four this decision names.
- In the landlock confinement on this machine, `hexa-exec/tests/harden_concurrent.rs::a_commit_made_between_batches_is_never_dropped` fails and passes unconfined; it predates this change and touches nothing it changed.
