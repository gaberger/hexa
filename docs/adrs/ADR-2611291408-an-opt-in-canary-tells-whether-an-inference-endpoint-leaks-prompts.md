# ADR-2611291408: An opt-in canary tells whether an inference endpoint leaks prompts

**Status:** Accepted
> 2026-11-29 Accepted: the owner asked for it (G, 2026-11-29: "write both ADR and accept" for the first two research techniques, then "Do all of them" for the other seven). Recorded by the agent that wrote it, on their behalf. Its spec is drafted by hand (no completion model was reachable), not accepted: `hexa spec accept` for it is the owner's.
**Date:** 2026-11-29
**Drivers:** G, 2026-11-29. A review of the AI Research Index against hexa (`hexa-research-review/techniques-for-hexa.md`, in the project's shared files) ranked canary tokens on the inference path eighth, and said it "should stay opt-in and print what it will send". Asked about the seven techniques after the first two, the owner said: "Do all of them". The source is Dragos's study, which seeded about two million prompts with unique canary URLs and keys and watched who used them (breached providers, resellers harvesting prompts, undisclosed router hops, retention promises ignored), and advised seeding your own canaries, as the AI Research Index summarises it.
**Supersedes:** none. Adds one verb to the inference commands; changes no routing.

## Context

- **hexa sends source code to many endpoints.** `hexa-infer` routes completions to local servers, frontier APIs and routers (`hexa-infer/src/registry.rs`, `endpoint.rs`), and a do-run prompt carries the code it is editing.
- **hexa can measure an endpoint's speed and cost, not whether it leaks.** `hexa config inference bench` and `hexa spend` say how fast and how much. Nothing says whether a prompt sent to an endpoint ends up somewhere else.
- **A canary needs an outside service.** A canary URL is only useful if something watches for it being fetched, and that is a service outside hexa, chosen by the person.
- **The only place an endpoint may be named is `hexa-infer`** (founding goal G1).

## Decision

1. **`hexa config inference canary <endpoint>` sends one prompt that carries a unique canary token.** The token is a URL built from the person's template, `inference.canary.url_template` in `.hexa/project.json` or `~/.hexa/inference-servers.json` (`https://…/{token}`), with a fresh random token per run. The prompt asks a harmless question and includes the URL as context. hexa names no canary service and ships none: with no template the verb is refused with the code `no-canary-service`.

2. **It sends nothing without `--send`.** Without it, the verb prints the endpoint, the exact prompt and the token it would send, and exits. This is the same rule as hexa's other outward-facing verbs (`hexa pr open`, `hexa issue file`).

3. **The token is never a credential.** It is a URL with a random id. hexa never puts a real or real-looking key in a prompt as bait: a real key in a prompt is itself the leak this guards against.

4. **Each send is recorded so a later hit names the endpoint.** `~/.hexa/canaries.jsonl` gets one line per send: the time, the endpoint id, the model, the token and the template's host. It holds no API key and no response text.

5. **`hexa config inference canary --hit <token>` says which endpoint got a token.** The person reports a hit their canary service saw; hexa looks it up and prints the endpoint, the model and when it was sent. hexa never polls or calls the canary service itself.

6. **Nothing else runs it.** No other verb, no hook, no CI step and no supervisor sends a canary. It lives in `hexa-infer` (the send and the record) with its verb in `hexa-cli`.

## Phases

### K1. Send, record and look up

Decisions 1 to 6.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Inference canary | Sends a marked prompt to an endpoint, after showing it, so a leak can later be traced to that endpoint | K1 |
| Canary hit lookup | Names the endpoint that received a token your canary service saw used | K1 |

## Consequences

- A person who suspects an endpoint or a router can test it and trace a hit to it.
- It proves a leak only when one happens. No hit is not proof of no leak.
- It costs one completion per send, and it needs a canary service the person runs or chooses.

## Impact Analysis

Decision type: add.

| Artifact | Change | Blast radius |
|---|---|---|
| `hexa-infer/src/` (a canary module) | send and record | LOW |
| `hexa-cli/src/commands/inference.rs` | `hexa config inference canary` | LOW |

Build gates: `cargo check --workspace`, `cargo test --workspace`, `hexa analyze . --grade A+ --exit-code`.

## Not decided here

- Which canary service to use. That is the person's.
- Pinning router upstreams, the study's other advice. That is endpoint configuration, not this verb.

## Implementation

One phase.

## References

- The research review, technique 8.

## Gate

`hexa spec verify ADR-2611291408`.
