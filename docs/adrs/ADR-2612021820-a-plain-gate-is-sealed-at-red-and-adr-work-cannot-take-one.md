# ADR-2612021820: A plain gate's tests are sealed at red, and work under an ADR cannot take a plain gate

**Status:** Accepted
> 2026-12-03 Accepted: Reviewed and approved (by Gary via claude-code, recorded by Gary)
> 2026-12-03 Accepted: Reviewed and approved (by Gary via other, recorded by Gary)
> 2026-12-03 Returned to Proposed by Gary: nothing is built and older accepted ADRs come first; its spec stays accepted, to be sealed when the work starts.
**Date:** 2026-12-02
**Drivers:** A lead session (2026-12-02, the "playback" work) gated a change with a plain gate rather than the spec path. It wrote the gate into a builder's brief, and the builder wrote the tests itself, then the code. Afterwards the lead wrote down what that path loses: "the code does what its tests say. What you lose is the guarantee that the tests say what you meant." Its spec draft for the same work had come back with 5 negative and 2 property scenarios ("racks the step did not touch are not marked", "the view does not scroll twice", "under reduced motion no element's position ever interpolates"), the kind of check a builder writing its own tests tends to skip. Reading the code confirms the gap has two parts. Nothing makes work under an ADR take the spec path. And nothing protects tests written behind a plain gate once they pass.
**Supersedes:** none. Amends ADR-2610221540 §6 (what is sealed), ADR-2611062141 §1 (what `amend` amends) and ADR-2611231400 (what a red commit records).

## Context

hexa has two ways to say what "done" means.

**The spec path** (ADR-2610221540). `hexa spec draft` states an ADR's decisions as scenarios, written from the ADR and never from the code. A person runs `hexa spec accept`. `hexa spec tests` generates tests that fail now, and their hashes are recorded in the `sealed` map of `docs/specs/<ADR>.json`. The builder cannot change them. `hexa spec verify` fails on a changed file, `do run` and `do gate` refuse to commit while one is broken (`broken_seals` in `hexa-exec/src/direct_exec.rs`), and the edit hook refuses a write to one (`task_ledger::sealed`). The only way to change one is `hexa spec amend`, with a diff shown, a reason given and a record kept (ADR-2611062141).

**The plain gate.** `hexa loop gate '<cmd>'` records any command. The lead describes the gate in a brief. The builder writes the tests, commits them with `hexa do gate --expect-red`, then writes the code.

`AGENTS.md` already says which path to take: an ADR-backed feature takes the spec path, and a small change takes a plain gate. Nothing enforces it:

1. `hexa loop gate` (`LoopAction::Gate` in `hexa-cli/src/commands/loop_cmd.rs`) records any command, even when the loop's ADR has no spec, or has a spec that was accepted but never sealed. `hexa loop stage done` runs the gate and nothing else. Step 2 of the `hexa-lead` agent ("Gate. Write the command that must pass before the code, and record it") has no branch for an ADR.
2. Every seal is read from the `sealed` map of a spec record under `docs/specs/`. A test committed by `do gate --expect-red` is shown failing, and then nothing remembers it. A later commit can loosen its assertion to turn a PR green, and no check notices.

So what a plain gate costs depends on whether it was used for the right change:

- **Mirrored tests.** The same model writes the test and the code, so a misread requirement passes its own test. CLAUDE.md lists this as a known failure ("tests can mirror bugs").
- **No sign-off.** No person agreed what the tests check before the code existed. The lead learns what the builder chose when the builder reports.
- **Drift.** A plain test can be weakened later and nothing flags it.
- **Thin coverage.** The builder covers what it thought of, which is mostly the happy path.

The first three are the same whatever the change. A plain gate on a small change still pays for drift, which this ADR can remove without adding ceremony. Only for work an ADR decides does it pay for all four, and the spec path already exists for that work.

## Decision

1. **Work under an ADR that needs a spec is gated on its sealed spec.** An ADR needs a spec when its id is not legacy, the rule `hexa spec check` already applies (`SPEC_REQUIRED_FROM`, ADR-2610221540 §9), whatever its status. When the loop records such an ADR:
   - `hexa loop gate '<cmd>'` refuses unless the spec has sealed tests. It names the step the spec is at and the command for it: no spec → `hexa spec draft <ADR>`; drafted but not accepted → "a person runs `hexa spec accept <ADR>`"; accepted but not sealed → `hexa spec tests <ADR> --crate <dir>`. Once the spec is sealed, any command is accepted, as a fast gate or as the gate.
   - `hexa loop stage done` also runs `hexa spec verify <ADR>`, and it fails if that fails, whatever command the gate is. A fast gate stays a way to check while you work. It never becomes the proof.
   - The decision is a pure function, `gate_route(adr, spec_state, command)` in `hexa-core/src/domain/workflow.rs`, re-exported by a port. It returns `Plain`, `Spec { adr }` or `Refuse { at, next }`, so the loop, the hook and the `hexa-lead` agent read one rule.

2. **A plain gate under such an ADR is an override, and the override is put on record.** `hexa loop gate '<cmd>' --plain --because "<text>"` records the gate and writes `plain: { because, by, at }` into the loop. An empty `--because` is refused. `hexa status` and `hexa finish` show the override while it stands. `hexa loop stage done` appends it to the ADR, under the evidence it already appends (ADR-2609131341), so a reader of the ADR sees that its gate was not its spec, and why. `stage done` still runs `hexa spec verify <ADR>` under the override if a spec exists, and reports "no spec" if none does.

3. **A plain gate's tests are sealed at red.** When `hexa do gate --expect-red` commits a red and the loop records no ADR that needs a spec, it writes a gate record, `docs/specs/gates/<YYMMDDHHMM>-<slug>.json`, in the same commit as the tests. The slug comes from the commit message. The record holds:
   ```json
   { "kind": "gate", "gate": "<evidence command>", "message": "<commit message>",
     "by": "<git user.name>", "at": "<rfc3339>",
     "sealed": { "<file>": "<sha256>" }, "amendments": [] }
   ```
   It seals every named file that the existing seal rule accepts, which means a file under a `tests/` directory. A named file the rule does not accept is not sealed, and the result object lists it under `unsealed` with the reason. Its anchor (ADR-2611081151 §1) is the commit that adds the record, so `judge_seal` reads the record without a field of its own for red. Nothing is new to enforce it: `broken_seals`, `sealed_paths` and the edit hook already read every `docs/specs/**/*.json` `sealed` map at HEAD.

4. **A plain seal changes only through `hexa spec amend`.** `hexa spec amend --gate <record> [--file <f>] --reason "<why>"` follows ADR-2611062141 §2–§4 and §6: it shows the diff before it records, confirms one file at a time by its current hash, refuses an empty reason, and keeps an append-only `amendments` list. It omits the acceptance check, because a plain gate has no acceptance. It does keep the test-function check: every `#[test]` (or the runner's equivalent) present in the sealed version must still be present. A test is retired with `--remove`. That records an amendment whose `to` is `"removed"` and deletes the file in the same commit, so a sealed test never just disappears.

5. **Gate records are not ADR specs.** `hexa spec list`, `check`, `draft`, `accept` and `hexa adr doctor` read `docs/specs/*.json` only, and they do not descend into `docs/specs/gates/`. `hexa spec verify --ci` checks both: every ADR spec as today, then every gate record's seals with `judge_seal`, reported in a section of their own (`gates: 4 records, 11 files, 1 amendment`).

6. **The lead and the builder are told the same thing, in the files they read.**
   - `hexa-lead` §2 step 2 forks. For work under an ADR, the gate is `hexa spec verify <ADR>`, reached through draft, a person's accept and seal, and a builder's brief carries that command as its gate. For a small change, a plain gate whose tests are committed red by `do gate --expect-red`, and sealed there.
   - `hexa-builder`: tests committed with `--expect-red` are sealed when they are committed. Changing one afterwards means stopping and reporting, or running `hexa spec amend --gate`, and its report lists every amendment it made.
   - `AGENTS.md` (the managed pipeline section): the two paths as they are now, plus the refusal in §1 and the seal in §3.

## Consequences

- Work under an ADR cannot reach `stage done` on tests nobody accepted. The lead that gated playback with a plain gate would have been stopped at `hexa loop gate` and told `hexa spec draft`.
- A plain gate still has no person agreeing what "correct" means. It no longer drifts: a test that passed once can be changed only through a diff, a reason and a record a reviewer can grep.
- Tests inline in a source file (Rust `mod tests`, Go `_test.go` beside the code) are not under `tests/` and are not sealed by §3. They are listed as `unsealed`, so the gap is visible. A builder that wants its gate sealed puts the tests under `tests/`.
- Sealed plain tests make a refactor that rewrites them slower: each file needs an `amend`. That cost is deliberate. It is the same one the spec path already pays.
- `docs/specs/gates/` grows by one record per red commit. Records are never deleted. A record whose files have all been removed through `--remove` reports as `retired` in `verify`.
- `--plain --because` can be abused the way any override can. It is never silent: it is written into the ADR, so it shows up in review.
- Not decided here: telling that a change with no ADR should have had one. The hooks already stop a feature-sized edit with no gate. A heuristic for "this needed an ADR" would be a gate that degrades silently, so it is left to the lead and to review.

## Implementation

- Domain: `gate_route`, `GateRoute` and `SpecState` in `hexa-core/src/domain/workflow.rs`, re-exported from `hexa-core/src/ports/spec.rs`. `Amendment` in `hexa-core/src/domain/spec.rs` gains the removal form (`to: "removed"`). `judge_seal` treats it as the end of the chain.
- `hexa-cli/src/commands/loop_cmd.rs`: `LoopAction::Gate` gets `--plain` and `--because`. The gate route is checked before the record is written. `stage done` adds `hexa spec verify <ADR>` and appends the override.
- `hexa-cli/src/commands/direct.rs` and `hexa-exec/src/test_exec.rs`: the red path of `do gate` writes the gate record into the candidate commit, locally and under `test.remote`. The result object gains `sealed` and `unsealed`.
- `hexa-cli/src/commands/spec_ledger.rs`: `amend --gate`, `--remove`, and the gate-record section of `verify`. The ADR-spec readers stop at `docs/specs/` and do not descend.
- `hexa-exec/src/direct_exec.rs`: `seals` already lists `docs/specs` recursively from HEAD. A test pins that, so a later change to non-recursive cannot quietly unseal the gate records.
- Agents and guide: `hexa-cli/assets/agents/hexa-lead.md` and `hexa-cli/assets/agents/hexa-builder.md` (the embedded source), their installed copies under `.claude/agents/`, the managed pipeline section in `hexa-cli/assets/templates/claude-md-hexa-section.md`, and `hexa-cli/assets/skills/hexa-workflow/SKILL.md`. `hexa refresh` and `hexa skill sync` install them.

**Gate:** `cargo test -p hexa-cli --test adr_2612021820_spec && cargo test -p hexa-core --lib domain::workflow && hexa spec verify ADR-2612021820`

The spec's scenarios should cover, at least:

- `loop gate` under a non-legacy ADR with no spec refuses and names `hexa spec draft`; drafted and unaccepted, it names `hexa spec accept` as a person's step; accepted and unsealed, it names `hexa spec tests`; sealed, it records any command.
- `loop gate` under a legacy ADR, or with no ADR, records any command, as it does today.
- `--plain` without `--because`, or with an empty one, is refused. With one, the override is in the loop, in `hexa status`, and appended to the ADR at `stage done`.
- `stage done` under a non-legacy ADR fails when `hexa spec verify <ADR>` fails, even though the recorded gate passes.
- `do gate --expect-red` with no ADR writes one gate record in the red commit, sealing the named files under `tests/` and listing the others as `unsealed`.
- An edit to a plain-sealed test makes `do gate` refuse to commit, makes the edit hook refuse the write, and fails `verify --ci`. `amend --gate` with a matching `--confirm` records it and `verify` passes. An edit after the amendment fails again.
- `amend --gate` refuses when a test function in the sealed version is gone from the new file. `--remove` records `removed` and `verify` reports the record `retired`.
- `hexa spec list` and `hexa spec check` do not report gate records as specs.
- A negative for vacuity: the tests count the gate records and refusals they checked, and fail if they checked none.

## References

- ADR-2610221540: the gate-first pipeline. §6 seals, §9 legacy ADRs
- ADR-2611062141: `hexa spec amend`
- ADR-2611081151: a seal is anchored in history
- ADR-2611231400: `do gate --expect-red` commits a red
- ADR-2611160730: compliance by refusal, not by instruction
- ADR-2609131341: `stage done` appends evidence to the ADR
- `hexa-exec/src/direct_exec.rs`: `broken_seals`, `sealed_paths`, `seals`
- `hexa-cli/src/commands/loop_cmd.rs`: `LoopAction::Gate`, `record_run_gate`
- `hexa-cli/src/commands/hook/mod.rs`: the lease check against `task_ledger::sealed`
- `.claude/agents/hexa-lead.md` §2, §3
