# ADR-2612011643: hexa states the work precisely enough for a runner to drive it: decisions with kinds, state that follows the session, a person on acceptance, tasks that close, and a plan built from the ADR

**Status:** Accepted
> 2026-12-01 Accepted: Accepted by the operator in session on 2026-12-01 ("ok", after reading the eight decisions and the spec summary); recorded by the agent on their instruction
**Date:** 2026-12-01
**Built:** all eight decisions on 2026-12-01, merged as 380b386 (PR #117; CI lint, gates and CodeQL green on head ed0fd27); measured on branch `t3/hexa-drives-work` at de59514 (rebased on main ca74c0f): `hexa-cli/tests/adr_2612011643_spec.rs` 44 passed, 0 failed; `cargo test --workspace --no-fail-fast` 3035 passed, 8 failed, the 8 being the load-sensitive spec-generation and managed-run tests that also fail on main ca74c0f (8 failed there; the two names that differ pass 3/3 run alone on both), on tt.
**Drivers:** The operator, 2026-12-01, in a datum session that took one change (datum's ADR 2612011422 (gap `adr-doctor-foreign-adr-citation`: no syntax yet for a foreign ADR)) from a question to
an accepted spec and a builder queue: "always develop with hexa", "is this a poor hexa design issue?", and "Can you fix
hexa so that we have the right semantics for hexa to drive the work?". In that session hexa's own path failed six times
in ways that made the agent route around it by hand (Evidence, below). The work was then handed to datum's headless
supervisor, which builds from a workplan; the operator called that "set hexa pool to build", and hexa had no verb for it.
**Supersedes:** none. Builds on ADR-2610221540 (an ADR is compiled to a spec a person accepts), ADR-2611051850 (hexa keeps
the record and the rules; it does not spawn, schedule or supervise agents, §8 and §9), ADR-2609131408 §2 (who is running
hexa), and ADR-2611191120 §7 (a gate that is one script counts as one passed test).

## Context

### Evidence (datum, 2026-12-01; the datum session's transcript and commits on datum PR #401)

1. **A process decision forced untestable scenarios.** The ADR had four numbered decisions about measurement and process
   (rerun an eval baseline, apply an 80% threshold after a run, require a future ADR to compare two grammars, decide a
   language on that evidence). `hexa spec draft` gave each an example and a negative, as `hexa spec check` requires of
   every numbered decision (ADR-2610221540 §3): six scenarios (S26 to S30, S37) that name no route, verb or port and that
   no crate test can execute. The drafter did not flag them, and there is no verb to drop a scenario from an unaccepted
   draft. The route around it: move the four decisions out of `## Decision` into prose, renumber, redraft. Recorded as
   gap `spec-process-decisions`.
2. **The loop and memory were written to the wrong checkout.** The session worked in a worktree, but each shell command
   of a Claude Code session starts in the project's main checkout. `hexa loop adr` run in the worktree recorded the loop
   there (`<worktree>/.hexa/loop.json`); `hexa status` run from the main checkout then said "nothing recorded in this
   session" and proposed, as `next`, `hexa loop resume` of an unrelated session's loop five days old. `hexa memory store`
   run from the main checkout appended two lessons to the main checkout's tracked `.hexa/memory.jsonl`, leaving the main
   checkout dirty and the lessons on no branch; the agent moved them to the work branch by hand. The task ledger does not
   have this fault: it is found through `git rev-parse --git-common-dir` (ADR-2611051850 §3).
3. **Acceptance recorded the checkout, not the person.** The operator ran `hexa spec accept` in the worktree; the spec
   records `accepted.by: "datum lead"`, the worktree's `git config user.name`, which is the agent's identity. An agent
   running the same command in the same checkout would record the same name. ADR-2610221540 §4 says a person accepts;
   the record cannot show whether one did.
4. **A task with no gate could not be closed.** The session registered a docs-only task (`hexa agent register`).
   `hexa agent report --outcome passed` refused it, `gate_missing`, with "report --outcome failed" as the only other
   hint; the agent released it, and `hexa status` lists it as `abandoned`. The same ledger refuses a passing one-script
   gate (gaps `agent-report-bash-gate-unrecognised`, `agent-report-shell-gate`) and a gate that passed on a build
   machine and cannot run locally (gap `agent-report-gate-runs-only-locally`).
5. **The plan was edited by hand.** Ten tasks of the ADR were written into the project's workplan JSON with a Python
   script, files, deps and gates typed in. `hexa plan` can create, draft, lint and reconcile a plan, but not add tasks to
   one from an accepted ADR; `hexa plan lint` passing afterwards was the only check.
6. **There is no statement of what is ready.** The supervisor that builds datum picks tasks "by wave, then by ADR id,
   skipping an ADR whose files another in-flight ADR owns" from its own runbook. hexa holds the plan, the leases and the
   deps, but cannot answer "which tasks may start now".

### What is not wanted

hexa does not start, schedule, supervise or kill agents (ADR-2611051850 §8, §9). "hexa drives the work" here means
hexa's record is complete and exact enough that a runner (datum's supervisor, a person, a Claude Code lead) can drive
the work from it without its own copy of the rules.

## Decision

1. **A decision declares its kind, and only behaviour becomes scenarios.** A numbered decision under `## Decision` is
   behaviour unless its bold lead ends with a kind tag: `(process)` for a step people or runners take (a measurement, a
   review, a threshold applied to results), `(constraint)` for a rule on later decisions. `hexa spec check` requires an
   example and a negative for each behaviour decision and lists the tagged ones as prose, never as uncovered.
   `hexa spec draft` gives the author only the behaviour decisions, and warns on any scenario whose `when` names none of
   the routes, verbs, tools or ports the ADR names in backquotes. `hexa spec drop <ADR> <scenario> --reason <text>`
   removes a scenario from an unaccepted draft and records the reason in the spec; it refuses on an accepted spec, which
   changes only through the ADR (ADR-2610221540 §7). This closes gap `spec-process-decisions`.

2. **Session state follows the session, not the shell's directory.** The loop and the memory a session writes go to its
   work checkout: the worktree its loop was recorded in (`hexa loop adr` and `hexa loop gate` record `worktree`), or,
   with no loop, the checkout the command ran in. The loop index is found through `git rev-parse --git-common-dir`, as
   the ledger is, so every checkout of the repository sees every session's loop and where it lives. `hexa memory store`
   from the main checkout, for a session whose loop is in a worktree, writes to that worktree and says so; with no loop
   and the main checkout on the default branch, it writes and warns that the lesson is on no branch.

3. **`hexa status` shows every loop in the repository, and never offers another session's work as this one's.** Its
   `loop` lists each recorded loop: session, worktree, ADR, stage, gate, checklist progress, age, and whether its session
   is alive. `next` is this session's loop's next step, wherever its worktree is. A previous session's loop is offered
   for `hexa loop resume` only when this session has none, and is labelled with that session, its worktree and its age.

4. **Acceptance records the person.** `hexa spec accept` and `hexa adr accept` record `by` from `HEXA_PERSON`, else
   `git config hexa.person`, and refuse with `code: "person_unknown"`, a `hint` naming both, `field: "by"` and
   `retryable: false` when neither is set. The record also keeps `recorded_by` (the checkout's `git config user.name`)
   and `via` (`claude-code` when `CLAUDE_CODE_SESSION_ID` or `HEXA_SESSION_ID` is set, `terminal` when stdin is a TTY,
   otherwise `other`). hexa cannot prove a person typed the command; it records who claims to have and through what, and
   `hexa spec verify` reports a spec whose acceptance has no `by` as `acceptance-unattributed`.

5. **A task closes with the evidence it has.** `hexa agent report` takes `--outcome passed|failed|killed|done`:
   - `passed` needs the gate. When the project sets `test.remote` (ADR-2611191120 §3), `report` sends the task's gate
     through it for `--commit <sha>` (which must be pushed, ADR-2611191120 §5) and reads the counts from that run, never
     falling back to a local run; otherwise it reruns the gate locally, as now. A gate that is one script and exits 0
     counts as one passed test (ADR-2611191120 §7).
   - `done` is for a task with no gate (docs, an ADR, a plan): it needs `--commit <sha>`, which must be on the remote
     (`git ls-remote`), and records the outcome as `done (uncounted)`.
   - `hexa agent release` records `released`, and `hexa status` lists a released task as `released`, never `abandoned`.
     `abandoned` stays for a run whose process died without an outcome.

6. **A plan's tasks come from the ADR, through a verb.** `hexa plan add <plan> --adr <ADR> --phase <id> --task
   <id> --name <text> --files <paths> [--deps <ids>] --gate <cmd> [--agent <name>] [--uncounted] [--dry-run]` adds one
   task. It refuses: an unknown or unaccepted ADR, a duplicate id, a dep that does not exist, a file outside the project,
   an empty gate unless `--uncounted`, and a file that a sealed spec lists. Each refusal carries `code`, `hint`, `field`
   and `retryable`. It writes through the same atomic write and lock as the ledger.

7. **hexa states what is ready; a runner decides what to start.** `hexa plan ready <plan> [--json]` lists the `todo`
   tasks whose deps are all `done`, whose ADR is accepted and whose spec, if it has one, is accepted, and none of whose
   files is leased by a claimed or running task, with for each task the reason any other is held back (`deps`,
   `leased-by <task>`, `adr-not-accepted`, `spec-not-accepted`). The order is the plan's (phase, then task). This is the
   "pool": hexa computes it and changes nothing. A runner claims a task by `hexa agent register` with the task's files as
   leases, which takes it out of the pool.

8. **Every new verb and output is agent-first** (ADR-2611051850 §7): JSON when stdout is not a terminal, `--dry-run` on
   every write, errors with `code`, `hint`, `field` and `retryable`, and a `describe` entry. `docs/agents.md` and the
   `hexa-workflow` skill say how a runner uses decisions 5 to 7.

### How this ADR is measured (prose, not a decision)

After phase 3, the datum session's route is replayed with the new verbs on a scratch ADR: the six dead ends of the
Evidence each either do not occur or are refused with a hint that names the verb. The replay is recorded in an addendum.
It is not a test, and it is not numbered, because until decision 1 is built a numbered decision is always behaviour.

## Consequences

- A runner needs no copy of hexa's rules: it reads `hexa plan ready`, claims with `register`, closes with `report`.
  datum's supervisor runbook can drop its own "wave, ADR id, owned files" logic for decision 7's answer.
- The loop index moves from per-checkout to per-repository; a loop recorded in a worktree before this change is still
  read from that worktree's `.hexa/loop.json` and copied into the index on first read.
- Projects must set `hexa.person` once per person, or acceptance is refused. That is deliberate: an unattributed
  acceptance is the failure decision 4 exists to show.
- `done (uncounted)` lets a gateless task close. It does not let a task with a gate skip it: `done` on a task that has a
  gate is refused.

## Gate

`hexa spec verify ADR-2612011643` on the accepted spec's sealed tests (in `hexa-cli/tests/`), plus the crates' own
tests, through `scripts/gate-*.sh` as the project's other ADRs; a run of zero tests fails.

## Implementation

1. **Phase 1, the ledger and status (decisions 3, 5).** Closes four gaps; touches `hexa-cli/src/commands/agent*`,
   `status.rs`, `hexa-core` `domain::ledger`.
2. **Phase 2, session state (decision 2).** `loop_cmd.rs` (`loop_path`, the index), `memory/mod.rs`, `local_store.rs`.
3. **Phase 3, acceptance and decision kinds (decisions 1, 4).** `spec` and `adr` commands, the drafter's prompt,
   `spec drop`.
4. **Phase 4, the plan (decisions 6, 7, 8).** `plan add`, `plan ready`, docs and the skill.
5. **Then the replay** under "How this ADR is measured", recorded in an addendum.

## Alternatives considered

- **Mark a decision's kind by its heading** (a `### Process` section under `## Decision`). Rejected: the bold lead is
  what the drafter and `spec check` already parse, and a tag stays with the decision when it moves.
- **hexa runs the pool** (spawns builders for ready tasks). Rejected by ADR-2611051850 §9; decision 7 gives a runner
  everything it needs instead.
- **Detect an agent and refuse its acceptance.** Rejected: an operator's command typed into Claude Code's shell has the
  same environment as the agent's, so a refusal would stop the person and not the agent. Decision 4 records instead.

## Addendum, 2026-12-01: what the build settled

Built by four builders in parallel, one file set each (decisions 2–3; 5; 1 and 4; 6–8), integrated by the lead with
`git cherry-pick -x` onto `t3/hexa-drives-work`, every gate rerun by the lead on a build server (tt). The judgment calls
the decisions left open, as built:

- **Decision 1.** A tag is a bold lead ending in `(process)` or `(constraint)`, case-insensitive, trailing `.:;!?`
  ignored (`adr_decisions::kind_tag`). A spec in the older `scenarios` shape is exempt from needing negatives only when it
  has no negative scenario at all. `spec draft --dry-run` writes nothing and does not refuse in a project without build
  files; `spec check`, `spec accept` and `spec draft` keep their text and print one JSON line last when piped.
- **Decision 2.** The loop index is `<git-common-dir>/hexa/loops.json` (inside `.git`, so no checkout is made dirty),
  with each session's entry still mirrored to its work checkout's `.hexa/loop.json`, which `pr.rs`, the harden pipeline
  and many tests read. The checkout's file wins for a session that lives there; an entry found only in a file is imported
  (the legacy copy on first read). `loop adr` and `loop gate` record the checkout they ran in. Memory follows the session
  only when its loop has work (an ADR, a gate, a design or a checklist); `HEXA_HOME` and `HEXA_PROJECT_ROOT` still win.
- **Decision 3.** When no ended session left work, `status` and `loop resume` offer the most recent live one, labelled
  "still live". This departs from ADR-2611160910 ("a live session's work is never offered") for these two verbs only:
  sessions that set `HEXA_SESSION_ID` without `HEXA_SESSION_PID` read as live. The hooks, the banner, `hexa loop` and
  `finish` still offer ended sessions only. The awareness lines ("also here") stay limited to the same checkout.
- **Decision 4.** The person is `--by`, else `HEXA_PERSON`, else `git config hexa.person`; `user.name` and `$USER` are no
  longer fallbacks. `recorded_by`, `via` and `at` live in the spec JSON's `accepted` object, not on the domain
  `Acceptance` (other sealed tests build it as a struct literal). `adr accept --rationale` stays required; the note reads
  `<reason> (by X via Y, recorded by Z)`. An acceptance without `by` fails `spec verify` as `acceptance-unattributed`.
- **Decision 5.** A passed task's outcome is exactly `passed` (ADR-2611051850's run-record vocabulary, which
  `ci/gate-run-ledger.sh` check 9 enforces); its count is a separate `tests_passed` field on the ledger task and in
  `hexa status`, present only when a gate counted tests. (The first build wrote `passed (7 passed)`; CI's gates job
  refused it, and the count moved to its own field before merge.)
  `released` comes from the run record. Added at the lead's request, because they are the forms an agent writes:
  `register --files` (an alias of `--lease`, comma-separated), `report`/`release --task <name>`, and
  `register --plan <plan> --task <id>`, which names the ledger task by the plan task id and leases its files.
- **Decisions 6–7.** `plan add` creates a missing plan file and phase (`plan_created`, `phase_created`); relative files
  are read from the project root; the lock is `<git-common-dir>/hexa-plan.lock`; the sealed set is the union of the
  ledger's and every working-tree spec's sealed files. `plan ready` with a plan argument lists the pool; without one it
  is the older typecheck-and-tests verb (`tests/a_verb_reports_only_the_success_it_earned.rs` runs it). A task is held
  by its own lease once claimed, which is how it leaves the pool.
- **Decision 8.** hexa had no `describe` verb; `hexa describe` is new (`commands/describe.rs`). hexa has no
  `docs/agents.md`; the agent guide is the embedded `hexa-workflow` skill, which documents the new verbs.

### The sealed tests, amended (each through `hexa spec amend`, no assertion changed)

1. Fixtures wrote ADRs to `docs/adr`; hexa reads `docs/adrs`.
2. S27/S28 set `test.remote` in `.hexa/config.toml`, which hexa never reads, with no `{commit} {cmd}` and a runner that
   gave no proof; now `.hexa/project.json` with a template, and a runner that runs the batch it is sent (found by
   builder B).
3. S18, S19, S22 ran `spec accept` with no `Cargo.toml` and an uncommitted spec, and `adr accept` with no `--rationale`,
   which ADR-2611161600 and the transition rule refuse; the fixtures now meet them (found by builder C).
4. S08, S10, S12 called `memory store <text>` with no key.
5. ADR-2611161600's `adr accept` fixture sets `hexa.person`, which decision 4 now requires.

### Gaps

Closed: `spec-process-decisions`, `agent-report-bash-gate-unrecognised`, `agent-report-shell-gate`,
`agent-report-gate-runs-only-locally`. Found while building and not decided here: `loop-land-check-repo-wide` ("Land on
main" checks every worktree of the repository, not this session's branch) and `loop-task-no-handoff` (a loop task
cannot be marked blocked or handed off).

## Addendum, 2026-12-01: the replay on datum

After the merge, the installed binary (`hexa 26.11.19 (380b386)`) was run against the datum route that motivated this
ADR (datum's ADR 2612011422 and `docs/workplans/wp-adr-completion.json`):

- `hexa plan ready docs/workplans/wp-adr-completion.json` answered JSON with 98 ready and 14 held, each held task with
  its reasons (`deps` with `unmet_deps`, or `leased-by <task>`). The find work's first tasks, W3.62 and W3.63, are in
  the pool; the later ones wait on them. Decision 7 holds.
- `hexa status --json` lists the loops under `loop.loops`, with session, worktree, age, `alive` and `this_session`.
  Decision 3 holds.
- `hexa describe` lists the eleven verbs. Decision 8 holds, with one defect: it gives `spec check` as
  `[--json]` with JSON on a non-terminal stdout, but the CLI refuses `--json` and a pipe gets the human summary
  followed by one JSON line. Recorded as gap `describe-spec-check-shape`.
- `hexa spec check` on datum's ADR 2612011422: covered, 40 scenarios, ten behaviour decisions, no prose decisions (datum's
  process rules M1–M4 sit outside the decision list, so the kinds of decision 1 were not needed there).
- Decision 2 was shown by the failure it fixes: during the PR's rebase, `git stash` carried this ADR's own loop away in
  the worktree's `.hexa/loop.json`, so the new binary found no loop for it. The entry was restored from the stash into
  `<git-common-dir>/hexa/loops.json`, where a stash cannot reach it.

