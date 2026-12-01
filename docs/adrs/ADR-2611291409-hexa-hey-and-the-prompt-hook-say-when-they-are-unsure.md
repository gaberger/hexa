# ADR-2611291409: `hexa hey` and the prompt hook say when they are unsure

**Status:** Accepted
> 2026-11-29 Accepted: the owner asked for it (G, 2026-11-29: "write both ADR and accept" for the first two research techniques, then "Do all of them" for the other seven). Recorded by the agent that wrote it, on their behalf. Its spec is drafted by hand (no completion model was reachable), not accepted: `hexa spec accept` for it is the owner's.
**Date:** 2026-11-29
**Built:** I1 and I2 on 2026-12-01, `e168f0d`, on `claude/research-adrs-unbuilt`: `rank` in `hexa-core/src/domain/intent.rs` scores every route the table matches and `route` is its top; `hexa hey` prints the two closest routes of a close or weak call and exits 3 (`--json`: `unsure: true`); the prompt hook acts on T1 when a prompt only just reaches T3 and saves `last_tier_close`; `hey.decider` asks the T1 model and always confirms its pick. `hexa spec verify ADR-2611291409`: 11 passed, each red at `2bf865a`.
**Drivers:** G, 2026-11-29. A review of the AI Research Index against hexa (`hexa-research-review/techniques-for-hexa.md`, in the project's shared files) ranked confidence and abstain on intent routing ninth and lowest, and said to keep the rules as the default "since determinism is a feature here". Asked about the seven techniques after the first two, the owner said: "Do all of them". The source is Strands Decider, a small, fast model that picks between options with a confidence per decision, as a router in front of worker models, as the AI Research Index summarises it.
**Supersedes:** none. Extends ADR-2610271308 (the plain-English router); leaves its route table as it is.

## Context

- **`hexa hey` routes by rules.** `route` in `hexa-core/src/domain/intent.rs` (ADR-2610271308) maps a request to a hexa verb, a shell command, or `None` ("say so, never guess"); `classify_intent` in `hexa-cli/src/commands/hey.rs` handles the rest. Neither says how sure it is: a request that nearly matches two routes takes the first.
- **The prompt hook tiers prompts by rules too.** `score_prompt` and `classify_work_intent` in `hexa-cli/src/commands/hook/mod.rs` sort a prompt into T1, T2 or T3, with a regression suite of false positives. The comment there says a false positive (T1 read as T3) costs more than a miss.
- **A near-miss has no "unsure".** It runs the wrong route, or nothing, with no sign that the call was close.
- **Determinism matters.** The same words should route the same way on every machine and every run; a model in the default path would end that.

## Decision

1. **The routers return scored candidates.** `route` gains a sibling, `rank(text) -> Vec<ScoredRoute>`, in `hexa-core/src/domain/intent.rs`, reached through `hexa-core/src/ports/intent.rs`: every route that matches at all, each with a score from the same rules, highest first. The score is a pure function of the text and the table: the same text always gives the same list. `route` keeps its behaviour and is the top of `rank` when the top is sure.

2. **Close or weak calls fall in an ask band.** A request is unsure when the top score is below `hey.min_score` or the gap to the second is below `hey.min_margin` (both in `.hexa/project.json`, with defaults set from the existing route tests). In the band, `hexa hey` runs nothing: it prints the two closest routes, each with its command and one line on what it does, and exits 3. In JSON it prints `unsure: true` with both routes.

3. **The prompt hook stays quiet when unsure.** `classify_work_intent` returns its tier with a score in the same way. In the band it behaves as T1 (it suggests no plan), because a false T3 costs more than a missed one, and it records that the call was close in the tier it saves.

4. **A model may break a tie only if the person turns it on.** `hey.decider: true` asks the T1 tier to choose between the two routes in the band, and `hexa hey` shows the choice and asks for confirmation as it does for any route. It is off by default. With it on and no T1 model configured, `hexa hey` refuses with `no-t1-model` rather than guessing.

5. **The regression suites gain ask-band cases.** The existing route tests and the hook's false-positive suite stay as they are, and gain cases that must land in the band and cases that must not.

## Phases

### I1. Scores and the ask band

Decisions 1, 2, 3 and 5.

### I2. The optional decider

Decision 4.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Unsure routing | Shows the two closest commands instead of guessing when a plain-English request is ambiguous | I1 |
| Quiet when unsure | Keeps the prompt hook from suggesting a plan on a prompt it cannot classify with confidence | I1 |
| Tie-break by a small model | Lets a local model choose between the two closest routes, when the person turns it on | I2 |

## Consequences

- An ambiguous request costs one more step (picking a route) instead of a wrong run.
- The default path stays deterministic; the model is opt-in.
- The thresholds are tuned against the route tests, and a new route can shift them; the ask-band cases catch that.

## Impact Analysis

Decision type: modify.

| Artifact | Change | Blast radius |
|---|---|---|
| `hexa-core/src/domain/intent.rs`, `hexa-core/src/ports/intent.rs` | `rank` and scores | MEDIUM: ADR-2610271308's tests must stay green |
| `hexa-cli/src/commands/hey.rs` | the ask band, exit 3, the decider | LOW |
| `hexa-cli/src/commands/hook/mod.rs` | scored tiers, quiet in the band | MEDIUM: the false-positive suite must stay green |

Build gates for every phase: `cargo check --workspace`, `cargo test --workspace`, `hexa analyze . --grade A+ --exit-code`.

## Not decided here

- Replacing the rules with a model. The rules stay the default.

## Implementation

I1 then I2. Lowest priority of the nine research techniques.

## References

- ADR-2610271308: the plain-English router.
- The research review, technique 9.

## Gate

`hexa spec verify ADR-2611291409`.

## Notes from the build

- A rule scores its strongest cue: 100 for the verb's own name ("harden", "drift", "doctor"), 80 for a phrase ("list providers", "git history"), 60 for one common word ("grade", "docs", "next"), 40 for a hint ("setup"). Each other cue of the same rule adds 10, up to 100.
- Every later match is held to the first match's score, and equal scores keep the table's order, so the top of a ranking is always what `route` returned before. `route` is now the top of `rank`, and all 98 requests in ADR-2610271308's tests route as they did.
- The defaults are `hey.min_score` 50 and `hey.min_margin` 20. A single common word (60) is sure, a hint alone (40) is not, and two routes named by phrases (80 and 80) are a close call.
- A rule that matches but cannot build a route, such as hardening with no path, still means no route when it comes first, as before. After another match it is skipped.
- "git status" is a match only when no other git route is, since a bare "git" is what names it; otherwise every git request would rank it second.
- The hook's band is a T3 score of 4 or 5: one feature verb and one subsystem noun, with at most one work verb. Every case in the T3 suite scores 6 or more. The saved session state gains `last_tier_close`.
- A route the decider picked always asks before it runs, even with `--yes`, since the person said yes to their request, not to a model's reading of it. An answer that names neither route prints both and exits 3.
