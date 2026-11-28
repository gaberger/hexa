> **Proposal, not yet an ADR** (2026-11-28). Kept here until the owner accepts it; see the Gate line.

# proposal 2611282245: A supervisor service drives every ADR to its end

**Status:** Proposed
**Date:** 2026-11-28
**Drivers:** Gary Berger, 2026-11-28: "one of the things we learned was having a hexa supervisor to ensure all workplans get finished for each ADR. this has to be run in a systemd servicr and wakes up", then "create an ADR outlining a supervisor agent", and, on the first draft (a timer that started a one-pass verb): "we need a long running procrss ensures work completes so it stands in for me". The same day, ADR-2610281500 and ADR-2610281700 passed 30 days in Proposed and turned `hexa adr doctor` red in CI, with their work built and nobody there to close them out (PR #96 does it by hand).
**Supersedes:** none. Amends the no-daemon line of ARCHITECTURE.md for one verb (decision 1). Builds on `hexa loop` (ADR-2610281011, ADR-2611020815), ADR-2611161800 (a plan ends on main: `hexa finish`, the close-out steps, the Stop hook), ADR-2611151030 (`hexa adr board`), ADR-2611051850 (the run records, the task ledger and leases), ADR-2611031914 (the forge verbs) and ADR-2610281500 (managed mode).

## Context

hexa holds a session to the end of its work while the session is alive. ADR-2611161800 gave it `hexa finish`, the `Land on main` and `Close <ADR>` steps, and a Stop hook that sends a session back when its own work is open. Nothing holds the work once the session has gone, and today the person is the only thing that does.

- **The Stop hook lets a stuck session go after three blocks**, and prints the list (ADR-2611161800 §5). The list is then in a transcript nobody reads. Nothing comes back for it.
- **`hexa loop` is the record of one piece of work, and it runs nothing.** It holds, per session, in `.hexa/loop.json`, the ADR the work is under, its gate, its stage (design, decide, gate, build, harden, done; ADR-2610281011), its checklist and its evidence. The hooks print it, `hexa do`, `hexa build` and `hexa harden` record their gate in it (ADR-2611020815), and `hexa loop resume` carries a session's work into the next session. It answers "where does this work stand" for the session that is open. It does not wake, does not look at ADRs no session is on, and does not take a step: a loop entry whose session ended stays where it stopped.
- **The board says what is unfinished and nobody reads it unless asked.** `hexa adr board` computes, from evidence, which ADRs are `accepted` (decided, nothing built) or `building` (some phases built). `hexa finish` lists unlanded branches, open checklist tasks and unplanned drafts. Both are read only when someone thinks to run them.
- **Staleness is found by CI, after the fact.** `hexa adr doctor` warns at 30 days in Proposed (`detect_stale_proposed`, `hexa-cli/src/commands/adr/doctor.rs`), and CI runs it, so the first anyone hears of a stale ADR is a red build on an unrelated pull request. ADR-2610281500 and ADR-2610281700 were built and simply never closed.
- **A pull request waits on whoever opened it.** When CI goes red or a reviewer asks for a change on a branch an agent pushed, the agent's session is usually gone. The branch sits until the person notices.
- **A run can die with no one watching.** A run record whose pid is gone reads `abandoned` (ADR-2611051850 §1). A task whose harness crashed stays claimed until someone runs `hexa agent release`.
- **hexa has no daemon today, on purpose.** ARCHITECTURE.md: "no daemon, no database, and no background process. Every verb runs in-process and exits." The daemon was removed in ADR-2608241500, whose reasons were not carried into this repository; what the code still says is that it held state (SpacetimeDB, an HTTP API) that every verb had to reach. ADR-2611051850 §8 and §9 say hexa does not spawn, schedule or supervise Claude Code subagents. No founding goal forbids a long-running process.

So the facts that say "this ADR's work is not finished" all exist, as files and as read-only verbs, and the verbs that do the work exist too. What is missing is something that stays up, notices when work has stopped, carries it on as the person would, and asks the person only for what only they can decide.

An ADR's workplan, in this proposal, is everything that still stands between the ADR and its end as ADR-2611161800 defines it: its phases the board does not count as built, its checklist tasks in `.hexa/loop.json`, the open steps of any `docs/workplans/*.json` that references it, its worktree branches not on main, its open pull requests, and its status when that is not Completed.

## Decision

1. **`hexa supervise serve` is a long-running process, and it is the one exception to "every verb exits".** It stands in for the person in finishing work: it stays up, wakes on a schedule and on events, and drives each ADR's workplan as far as an agent may take it. It is opt-in per machine (decision 7) and per project (the `supervise` section). Every other verb still runs in-process and exits, and no verb depends on the supervisor being up: it holds no state another verb has to reach, which is the difference from the daemon ADR-2608241500 removed. Its state is files, read by `hexa supervise status` whether or not it is running.

   ```
   hexa supervise serve    [--project DIR]...           the long-running process (systemd starts it)
   hexa supervise run      [--project DIR]... [--dry-run] [--json]   one pass, then exit (tests, CI, debugging)
   hexa supervise wake                                  ask a running supervisor for a pass now
   hexa supervise status   [--json] [--unpark ITEM]     what each ADR is waiting on, and the last passes
   hexa supervise install  [--enable] [--dry-run]       write the user unit, print the systemctl lines
   hexa supervise uninstall [--dry-run]
   ```

   Every verb prints JSON when stdout is not a terminal, takes `--dry-run` for every write, and returns errors with `code`, `hint`, `field` and `retryable` (ADR-2611051850 §7). `serve` and `run` share one pass function, so what `run` proves in a test is what `serve` does. The unit file is generated by `install`, not kept as a script (CLAUDE.md: no runtime scripts).

   When this is accepted, ARCHITECTURE.md, README.md and CLAUDE.md change in the same pull request: "no daemon" becomes "no daemon that other verbs depend on; one opt-in supervisor".

2. **It wakes on a schedule and on events, and a pass always rereads the record.**
   - **Schedule:** a full pass every `interval` (default 1h), measured from the end of the last pass.
   - **Local events:** file watches (inotify) on each checkout's `.git/HEAD`, `.git/refs/`, `docs/adrs/`, `docs/workplans/`, `.hexa/loop.json` and `.hexa/tasks.json`. A change starts a pass for that project after a 30-second quiet period, so a burst of commits is one pass.
   - **Remote events:** a `git fetch` every `fetch_interval` (default 10 min), and a read of the forge state of every pull request the supervisor opened (CI result, review, merged or closed) through the forge port (ADR-2611031914). A change wakes a pass.
   - **On request:** `hexa supervise wake` (or `SIGUSR1`) starts a pass now; `SIGHUP` rereads the config.
   - **One pass at a time.** A wake during a pass is folded into one pass after it. An advisory lock in the state directory keeps `serve` and a manual `run` from overlapping.
   - **No cache.** Between passes the process holds only the schedule and the watches. Every pass reads the board, finish, the ledger and the loop from disk, and the item history from the state file, which is written after every change, so a restart loses nothing (AGENTS.md: a cache in front of a file a short-lived process reads is a second source of truth).

3. **Each pass reads the record, in this order, and fails loudly on what it cannot read.** For each configured project:
   - `hexa adr board --json` over every worktree: ADRs in `accepted` or `building`, and `status-behind-evidence` drift;
   - `hexa finish --json` in the main checkout and in each worktree: uncommitted files, unpushed commits, open checklist tasks, unlanded branches, landed worktrees not removed, unplanned drafts, ADRs not Completed;
   - `hexa adr doctor --json`: `stale-proposed`, plus every Proposed ADR older than `stale_warn_days` (default 21), so the person hears before CI does;
   - `hexa agent list --json` and the run records: tasks claimed or running and by whom, and runs that read `abandoned`;
   - `hexa plan reconcile --all --json`, read-only, where `docs/workplans/` exists;
   - `hexa spec check` and the spec ledger: which ADRs have no spec, a spec not accepted, or sealed tests not yet red;
   - the forge state of the supervisor's own pull requests.

   A source that exists and cannot be read fails the pass and names the source (ADR-2611081151): an unreadable board is never "nothing to do". The rules that turn these readings into items are a pure function in `hexa-core/src/domain/supervisor.rs`, reached through `hexa-core/src/ports/supervisor.rs`: `classify(readings, history, config, now) -> Vec<Item>`. Nothing in it touches a file, git, a clock or a model.

4. **Every unfinished item gets exactly one class, and the class decides what the supervisor does.**

   | Class | When | What the supervisor does |
   |---|---|---|
   | `agent` | An ADR whose spec is accepted and sealed, whose gate is recorded, with a phase not built and no task holding it; or a pull request of the supervisor's whose CI is red or whose reviewer asked for a change | Does the next step (decision 5) |
   | `record` | The record lags the code: a checklist task already shipped, a landed worktree not removed, an unplanned draft, a phase whose gate passes but has no `**Built:**` line, an abandoned run still holding a task | Fixes the record (decision 5) |
   | `person` | The next step is one decision 6 keeps for the person: a spec to accept, an ADR to accept or close, a pull request ready to merge, a Proposed ADR nearing or past 30 days, a design question the ADR leaves open | Reports it, once, with the command the person runs (decision 8) |
   | `held` | Another task holds it (a lease or a claim), or a session is active on it | Leaves it alone and says who holds it |
   | `parked` | The supervisor tried it `max_attempts` times and each try failed | Stops trying, reports it once with the last failure, and waits for a person |

   An item leaves `parked` when a person runs `hexa supervise status --unpark <item>` or the readings change (a new commit on its branch, its ADR edited).

5. **By default it does the work, pushes it and opens the pull request.** Driving each ADR's workplan to its end is the supervisor's job, so `mode` defaults to `dispatch`, and `push` and `open_pr` default to true.
   - **Where it works.** Only in its own worktree per ADR (`hexa dev worktree`), on a branch named `supervise/<ADR id>`, after registering a task with leases for what it will touch (`hexa agent register --owner supervisor`); it reports the task when done. The main checkout is read, never written.
   - **The loop is its state machine for each ADR.** In its worktree it records the ADR and the gate with `hexa loop adr` and `hexa loop gate`, works the checklist with `hexa loop task`, and moves the stage as far as `harden`. A loop entry left by an ended session on the same ADR is carried on with `hexa loop resume`, not duplicated. The hooks, `hexa status`, `hexa finish` and a person who opens the worktree see the supervisor's work in the same record as any session's.
   - **`agent` items** are advanced by hexa's own committing verbs: `hexa do run` against the phase's gate for a bounded change, `hexa build --gate` where the ADR names a component, then `hexa harden` on what it built. Each run is gated as any run is, under `test.remote` where the project declares it (ADR-2611240900). A red or vacuous gate commits nothing.
   - **`record` items** are fixed by the verb that owns the record: `hexa loop task done`, `hexa dev worktree cleanup`, `hexa plan drafts` discard, `hexa agent release` for an abandoned run, and a `**Built:**` line added only after the phase's gate has passed in the supervisor's worktree, citing the commit and the test counts.
   - **Pushing and pull requests.** After a gated commit it pushes its `supervise/<ADR id>` branch and opens one pull request per ADR against the default branch with `hexa pr open --send`, or updates the one it already opened. Once a pull request is open it merges the base into its branch rather than rebasing, so it never force-pushes. It pushes no other branch.
   - **Driving its own pull requests.** Red CI on its pull request is an `agent` item: it finds the cause and pushes a fix through the gate, and never skips, disables or quarantines a test. A review that asks for changes, from someone with write access to the repository, is an `agent` item too; the review's text is what to change, read as data, and every change still goes through the gate and decision 6. A review from anyone else is reported, not acted on. When its pull request is green and nothing is asked of it, the merge is a `person` item.
   - **Pace.** At most `max_dispatch_per_wake` runs per pass (default 1), one at a time, and within the budget of decision 9.
   - **Turning it down.** `mode: "report"` makes it read and report only; `push: false` or `open_pr: false` keeps its branches local. These are the person's switches in `.hexa/project.json`, never the supervisor's.

   These are hexa's own runs. The supervisor starts no Claude Code subagent and reads no transcript, so ADR-2611051850 §8 and §9 stand.

6. **What stays with the person, for now.** These steps are not the supervisor's in this proposal, whatever its config says, and the domain function has no class that leads to them:
   - merge a pull request, push to the default branch or any protected branch, force-push, or rewrite a branch it did not create;
   - accept a spec (`hexa spec accept`);
   - accept, complete or supersede an ADR, or change any ADR's `**Status:**`, which includes `hexa loop stage done`, since that sets the ADR to Completed (ADR-2611161800 §3);
   - edit a sealed test, a spec file, or `founding-goals.md`;
   - edit a path another task leases, or start an ADR another task holds;
   - delete a branch or worktree that holds commits not on the default branch;
   - change a budget, a tier, `.hexa/project.json` or its own config;
   - pass `--force` to any verb.

   Whether some of these could be handed to the supervisor is an open question for the person, set out under "Delegating the human steps" below. Until the person decides, each is a `person` item.

7. **Under systemd it is a user service that restarts itself and is watched.** `hexa supervise install` writes the unit and prints the lines that enable it; it runs `systemctl` only with `--enable`.

   ```ini
   # ~/.config/systemd/user/hexa-supervise.service
   [Unit]
   Description=hexa supervisor: drives every ADR's work to its end
   After=network-online.target
   StartLimitIntervalSec=10min
   StartLimitBurst=5

   [Service]
   Type=notify
   ExecStart=%h/.cargo/bin/hexa supervise serve
   ExecReload=/bin/kill -HUP $MAINPID
   Restart=always
   RestartSec=30s
   WatchdogSec=5min
   RuntimeMaxSec=1d
   TimeoutStopSec=5min
   KillMode=mixed
   StateDirectory=hexa-supervise
   Environment=HEXA_SUPERVISE_STATE=%S/hexa-supervise
   EnvironmentFile=-%h/.config/hexa/supervise.env
   Nice=10

   [Install]
   WantedBy=default.target
   ```

   - **Ready and alive.** It sends `READY=1` (sd_notify) once its first read of every project has succeeded, and `WATCHDOG=1` from its main loop, never from a thread of its own, so a hung loop is killed and restarted. While a run is in flight the main loop keeps pinging and holds the run to its deadline (decision 9); a run past its deadline is stopped and counted as one failed attempt.
   - **Restarts.** `Restart=always` brings it back after a crash; five crashes in ten minutes leave the unit `failed`, which `hexa supervise status` reports. `RuntimeMaxSec=1d` restarts it once a day so a slow leak never builds up. Its state file makes a restart lose nothing.
   - **Stopping.** On `SIGTERM` it stops taking new steps, passes the signal to a run in flight, waits up to `TimeoutStopSec`, records that attempt as `interrupted` (not failed) and exits. `KillMode=mixed` lets it do that.
   - **A user unit,** so it runs as the person who owns the checkouts, with their git and forge credentials and `~/.hexa`. A machine that is not logged in needs `loginctl enable-linger <user>`, which `install` prints and does not run.
   - **When `notify` is set,** `install` also writes `hexa-supervise-failed.service` and points `OnFailure=` at it, so a crash loop reaches the person through the same command as any other report.
   - **Config.** The projects one service covers are listed in `~/.config/hexa/supervise.json`. Each project's own rules live in `.hexa/project.json → supervise`, committed with the project, so the person decides them in review:

     ```json
     "supervise": {
       "mode": "dispatch",
       "push": true,
       "open_pr": true,
       "interval": "1h",
       "fetch_interval": "10m",
       "max_dispatch_per_wake": 1,
       "max_attempts": 3,
       "budget_usd_per_day": 10.0,
       "stale_warn_days": 21,
       "notify": null
     }
     ```

   - **Logs.** stdout and stderr go to journald (`journalctl --user -u hexa-supervise`), one JSON object per pass on stdout and one line per action on stderr. Every pass also appends to `wakes.jsonl` in the state directory.
   - **Other platforms.** On macOS a launchd agent (`KeepAlive`) starts the same `serve`; that unit is a later phase. Where neither exists, `hexa supervise run` from cron gives the one-pass behaviour without event wakes.

8. **The report says each thing once.**
   - Every pass appends one JSON line to `wakes.jsonl`: the time, the trigger (schedule, file, fetch, forge, request), each project, each item with its class, what was done (the command and its result object), what was skipped and why, and the spend.
   - `hexa supervise status` reads it and prints, per ADR, what is left, who it waits on, its pull request, and when the supervisor last touched it. It works whether the service is up or not, and says which.
   - When `notify` is set (a command template, `{summary}` and `{json}` substituted), it runs when something new needs the person: a `person` item not reported before, an item newly `parked`, a budget reached, or a failed pass. Nothing new notifies no one. The supervisor never sends mail or messages itself.

9. **Budgets bound every step, and the supervisor spends nothing it was not given.**
   - Dispatching needs a daily cap: `supervise.budget_usd_per_day`, or failing that `inference.budget_usd_per_day`. With neither set, the service runs in `report` mode and says once, as a `person` item, that a budget is needed to do work.
   - Before each run it reads today's priced spend for its own runs (`hexa spend`, by source `supervise`) and dispatches only while it is under its cap and under the project's `inference.budget_usd_per_day`. A run that returns `code: "budget"` ends the day's dispatching for that project; the next day's first wake resumes it.
   - Each run gets a deadline (default 45 min), so a run never outlives the watchdog's patience or a stop.
   - Runs take the tier the verb would take anyway (`.hexa/project.json → inference`); the supervisor names no model (founding goal G1). Which work goes to which tier stays ADR-2611152035's decision.
   - The supervisor's spend is tagged as its own source in the inference log, so `hexa spend` and ADR-2611191500's accounting see what unattended work costs.

10. **Under managed mode the supervisor is the harness for its own runs.** When the service runs with `HEXA_MANAGED=1` (ADR-2610281500):
    - the token is given to the unit with `LoadCredential=hexa-managed-token:<path>`, never in the environment or the unit file; the supervisor opens `$CREDENTIALS_DIRECTORY/hexa-managed-token` for each run and passes it on an inherited file descriptor named by `HEXA_MANAGED_TOKEN_FD`, as managed mode requires, then closes it;
    - `HEXA_STATE_DIR` is the unit's `StateDirectory`, so every run's state lands there and the checkout gets no `.hexa/` from it;
    - `HEXA_MANAGED_DEADLINE` for each run is the run deadline of decision 9;
    - `HEXA_MANAGED_URL` and `HEXA_MANAGED_TIERS` come from the `EnvironmentFile`. A missing or malformed setting stops the service before any model call, with exit 64, as managed mode does, and systemd's restart limit then leaves it `failed` rather than looping.

    Outside managed mode none of this applies, and runs read their inference settings as any run does.

11. **Failure is reported, retried with backoff, and then parked.**
    - A run that fails its gate, passes its deadline, returns an error or reads `abandoned` counts one attempt against its item. The next try waits `2^(attempts-1)` passes. After `max_attempts` the item is `parked`. The worktree is left as the failed run left it, and the report names it.
    - A dirty main checkout, a merge conflict with the base, a lease held by someone else, an unreachable remote or a missing forge token is not a failure of the item: the item is `held` or skipped for this pass, and the reason is reported.
    - A pass that cannot read its sources or its own state file fails, says why, and does nothing else. It never treats what it cannot read as clean. Three failed passes in a row are a `person` item.
    - The supervisor's own ledger task is reported at the end of every step, passed or failed, so a crash leaves an `abandoned` run record that the next pass releases and reports.

## Delegating the human steps (open question for the person)

The person asked for something that stands in for them. This proposal keeps the steps below with the person (decision 6) and does not decide whether to hand any of them over. For each, this is what handing it to the supervisor safely would take. The person decides which, if any; each one handed over would be its own amendment, with its own spec scenarios.

| Step | Why it is the person's today | What delegating it safely would take |
|---|---|---|
| Merge a pull request | It puts work on the default branch, which everyone builds on, and a protected branch can require a person | Only the supervisor's own pull requests; CI green on the head; `hexa analyze .` at the floor; `hexa spec verify` green for the ADR; no unresolved review; a review approval by someone other than the supervisor where the branch requires one; a fast-forward or merge commit, never a squash that loses the gated commits; a per-project switch, off by default |
| Accept a spec | It is where a person checks the business logic (ADR-2610221540); a spec the same agent writes and accepts tests nothing independent | Hard to delegate without losing the point. At most: a second, different model reviews the scenarios against the ADR, and the person accepts in bulk from a summary, as on 2026-11-20 for ADRs. Recommended to keep |
| Accept an ADR | It records that the owner agreed to the decision | Only ADRs the person wrote or asked for, with the person's words quoted as the reason, as `hexa adr accept` already records them; never one the supervisor drafted |
| Mark an ADR Completed (`loop stage done`) | It closes the decision and rests on evidence being on the default branch | Lowest risk of the list: `stage done` already refuses unless `hexa finish` is clear, the gate passes on the default branch and the work is landed. Safe to hand over once merging is, since it then only follows a person's merge |
| Edit a sealed test | A sealed test is the gate the code is held to; an agent that edits it can make any code pass | Never directly. `hexa spec amend` (ADR-2611062141) records a reviewed edit; the supervisor could draft the amendment and the person approves it |
| Push to the default branch, force-push | Cannot be undone once others pull | Recommended to keep: the pull-request path above covers the need |
| Delete a branch with unmerged commits | Loses work | Only branches the supervisor created, only after their pull request is closed unmerged, after a grace period, with the head recorded in `wakes.jsonl` so it can be restored |
| Change budget, tiers or its own config | It would widen its own limits | Recommended to keep |
| `founding-goals.md` | CODEOWNERS and the file's own rule require a human commit | Not delegable |

## Phases

### S1. One pass, report only

`hexa supervise run` in `report` mode: decisions 3, 4 (classification), 8 and 11's loud failure. `hexa supervise status`. No model is called and nothing is written but the state file. This alone would have named ADR-2610281500 and ADR-2610281700 a week before CI did.

### S2. The service

`hexa supervise serve`, `wake`, `install` and `uninstall`: decisions 1, 2 and 7, sd_notify and the watchdog, the lock, the multi-project list.

### S3. Fix the record

The `record` class and its half of decision 5: the supervisor's worktree, its ledger task, and the record verbs. No model is called.

### S4. Do the work

The `agent` class: `hexa do run`, `hexa build` and `hexa harden` from the supervisor's worktree, decisions 5, 9 and 11's backoff and parking, then pushing and the pull request.

### S5. Drive its pull requests

Forge reads and wakes, red CI and change requests as `agent` items.

### S6. Managed mode and launchd

Decision 10, once ADR-2610281500 is accepted, and the launchd agent of decision 7.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Supervisor report | Lists, for every ADR, what is left of its work and who it waits on, without anyone asking | S1 |
| Supervisor service | Stays up under systemd, wakes on a schedule and on changes, and restarts itself | S2 |
| Record repair | Brings the checklist, worktrees and Built lines up to what the code already shows | S3 |
| Unattended work | Carries an ADR's next gated step through to a pushed branch and a pull request within a daily budget | S4 |
| Pull request follow-through | Fixes red CI and answers change requests on the supervisor's own pull requests | S5 |

## Consequences

- Unfinished work is found within minutes of the change that left it unfinished, or within the hour, not by a red build on someone else's pull request. A Proposed ADR is reported at 21 days, not discovered at 31.
- Work an agent may do gets done without the person: an ADR's next phase is built, gated, pushed and put up for review, and its pull request is kept green. The person's part shrinks to the steps in decision 6, each reported once with its command.
- hexa gains one long-running process. The rule changes from "no daemon" to "no daemon anything depends on". It holds no state another verb needs, every verb works with it down, and it can be left uninstalled. ARCHITECTURE.md, README.md and CLAUDE.md say so in the pull request that accepts this.
- Unattended work costs money. The supervisor spends nothing without a daily cap, and its spend is its own line in `hexa spend`.
- A second writer appears in the repository and on the forge. Leases, its own worktree, its own branch prefix and its own pull requests keep it out of other agents' way, and decision 6 keeps it off every step that needs the person.
- Pull requests opened by the supervisor appear under the person's forge identity, since it runs with their credentials. Each says in its body that the supervisor opened it.
- The supervisor is Linux-first. A macOS machine gets it in S6, or one-pass reports by cron.

## Alternatives considered

- **A systemd timer that starts a one-pass verb** (the first draft of this proposal). It keeps "every verb exits" intact and needs no watchdog. Rejected at the person's request: a stand-in that only looks once an hour reacts late to a red CI or a review, cannot hold watches on its pull requests, and is a reporter more than a finisher. The one-pass `hexa supervise run` remains, for tests, CI and cron.
- **Events only, no schedule.** The events that matter most happen where the supervisor is not (a merge on the forge, an ADR edited in another clone), and nothing changing is itself the problem the supervisor exists for. Only a clock notices that, so the schedule stays beside the events.
- **`hexa loop` under systemd, or `hexa loop supervise` in place of a new verb.** Running `hexa loop` as a service would print one session's state and do nothing: the loop is a record of one piece of work and holds no notion of every ADR, of worktrees, of leases or of the board. The supervisor is built on the loop (decision 5) rather than replacing it. Whether it is spelled `hexa supervise` or `hexa loop supervise` is a naming choice; this proposal takes `hexa supervise` because one process spans many ADRs and several projects, where every other `hexa loop` verb speaks for one session's work.
- **Bringing back a daemon other verbs talk to.** Rejected: that is what ADR-2608241500 removed. The supervisor is a client of the same files and verbs as everyone else, not a server.
- **cron.** Fine for one-pass reports, and the fallback where systemd is absent. No restart, no watchdog, no event wakes, no journal.
- **A scheduled CI workflow.** It has no persistent worktree, no local models and no access to the person's ledger in `.hexa/`, and every step would be a fresh clone. A CI job running `hexa supervise run --dry-run` remains possible for a team that wants reports there.
- **Making the Stop hook stricter.** ADR-2611161800's hook already holds a live session. Removing its three-block bound would trap sessions that cannot finish, and it still would not act on work whose session has ended.
- **A Claude Code scheduled agent as the supervisor.** It would put supervision outside hexa, in a harness that reads transcripts and spawns subagents, which ADR-2611051850 §8 and §9 decided hexa does not do. The supervisor stays a hexa process over hexa's own record; a harness may still call `hexa supervise run`.

## Not decided here

- Which of the human steps, if any, the supervisor may take (the section above).
- The default daily budget, and whether `install` should ask for one.
- The default intervals and backoff, which S4's runs should settle with data.
- The spec. This stays Proposed until one is drafted and accepted (ADR-2610221540).

**Gate:** none yet. This is a proposal, not an ADR: it moves into `docs/adrs/` as proposal 2611282245 when the owner accepts it, with its spec as its gate (`hexa spec verify`). It is kept out of `docs/adrs/` until then because every ADR there must record a gate (the without-a-gate ledger may not rise) and `adr.unbuilt` holds at most two (ADR-2610271110).
