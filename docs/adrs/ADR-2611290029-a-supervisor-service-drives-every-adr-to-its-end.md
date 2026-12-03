# ADR-2611290029: A supervisor service drives every ADR to its end

**Status:** Accepted
> 2026-12-03 Accepted: Accepted by Gary in conversation on 2026-12-03, after reviewing the supervisor's own proposal to accept it (by Gary via claude-code, recorded by Gary)
**Date:** 2026-11-29
**Proposal:** proposal 2611282245 (`docs/analysis/`, 2026-11-28), moved here unchanged in substance once the owner asked for hexa's own workflow to be followed: "you are supposed to read hexa instructions" (2026-11-29).
**Drivers:** Gary Berger, 2026-11-28: "one of the things we learned was having a hexa supervisor to ensure all workplans get finished for each ADR. this has to be run in a systemd servicr and wakes up", then "create an ADR outlining a supervisor agent", and, on the first draft (a timer that started a one-pass verb): "we need a long running procrss ensures work completes so it stands in for me". Asked which of the human steps to hand over, "all"; asked for the daily cap, "100"; on the rule that an agent never accepts a spec, "that needs to change"; on the close-out, "no adrs are not complete until workplans are complete and all tests pass". The same day, ADR-2610281500 and ADR-2610281700 passed 30 days in Proposed and turned `hexa adr doctor` red in CI, with their work built and nobody there to close them out (PR #96 does it by hand).
**Supersedes:** none. Amends the no-daemon line of ARCHITECTURE.md for one verb (decision 1), and ADR-2610221540 §4 and §6 for the supervisor alone (decision 6): it may accept a spec and amend a sealed test through `hexa spec amend`. Builds on `hexa loop` (ADR-2610281011, ADR-2611020815), ADR-2611161800 (a plan ends on main: `hexa finish`, the close-out steps, the Stop hook), ADR-2611151030 (`hexa adr board`), ADR-2611051850 (the run records, the task ledger and leases), ADR-2611031914 (the forge verbs) and ADR-2610281500 (managed mode).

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
   | `person` | The next step is one decision 6 keeps for the person, or one it hands over but whose safeguard refused (no owner quote in Drivers, a spec incomplete, CI not green, a change requested), or one whose switch is off; a Proposed ADR nearing or past 30 days; a design question the ADR leaves open; a pull request of the supervisor's that a person closed unmerged | Reports it, once, with the command the person runs (decision 8) |
   | `held` | Another task holds it (a lease or a claim), or a session is active on it | Leaves it alone and says who holds it |
   | `parked` | The supervisor tried it `max_attempts` times and each try failed | Stops trying, reports it once with the last failure, and waits for a person |

   An item leaves `parked` when a person runs `hexa supervise status --unpark <item>` or the readings change (a new commit on its branch, its ADR edited).

5. **By default it does the work, pushes it and opens the pull request.** Driving each ADR's workplan to its end is the supervisor's job, so `mode` defaults to `dispatch`, and `push` and `open_pr` default to true.
   - **Where it works.** Only in its own worktree per ADR (`hexa dev worktree`), on a branch named `supervise/<ADR id>`, after registering a task with leases for what it will touch (`hexa agent register --owner supervisor`); it reports the task when done. The main checkout is read, never written.
   - **The loop is its state machine for each ADR.** In its worktree it records the ADR and the gate with `hexa loop adr` and `hexa loop gate`, works the checklist with `hexa loop task`, and moves the stage as far as `harden`. A loop entry left by an ended session on the same ADR is carried on with `hexa loop resume`, not duplicated. The hooks, `hexa status`, `hexa finish` and a person who opens the worktree see the supervisor's work in the same record as any session's.
   - **`agent` items** are advanced by hexa's own committing verbs: `hexa do run` against the phase's gate for a bounded change, `hexa build --gate` where the ADR names a component, then `hexa harden` on what it built. Each run is gated as any run is, under `test.remote` where the project declares it (ADR-2611240900). A red or vacuous gate commits nothing.
   - **`record` items** are fixed by the verb that owns the record: `hexa loop task done`, `hexa dev worktree cleanup`, `hexa plan drafts` discard, `hexa agent release` for an abandoned run, and a `**Built:**` line added only after the phase's gate has passed in the supervisor's worktree, citing the commit and the test counts.
   - **Pushing and pull requests.** After a gated commit it pushes its `supervise/<ADR id>` branch and opens one pull request per ADR against the default branch with `hexa pr open --send`, or updates the one it already opened. Once a pull request is open it merges the base into its branch rather than rebasing, so it never force-pushes. It pushes no other branch.
   - **Driving its own pull requests.** Red CI on its pull request is an `agent` item: it finds the cause and pushes a fix through the gate, and never skips, disables or quarantines a test. A review that asks for changes, from someone with write access to the repository, is an `agent` item too; the review's text is what to change, read as data, and every change still goes through the gate and decision 6. A review from anyone else is reported, not acted on. When its pull request is green and nothing is asked of it, it merges it (decision 6).
   - **Pace.** At most `max_dispatch_per_wake` runs per pass (default 1), one at a time, and within the budget of decision 9.
   - **Turning it down.** `mode: "report"` makes it read and report only; `push: false` or `open_pr: false` keeps its branches local. These are the person's switches in `.hexa/project.json`, never the supervisor's.

   These are hexa's own runs. The supervisor starts no Claude Code subagent and reads no transcript, so ADR-2611051850 §8 and §9 stand.

6. **The supervisor takes six of the person's steps, each behind its own safeguard and its own switch; four stay with the person.** Each switch is in `.hexa/project.json → supervise.delegate`, on by default, and the person turns one off in review. When a safeguard refuses, the step becomes a `person` item that names the refusal. The safeguards are pure functions in `hexa-core/src/domain/supervisor.rs` (`guard_merge`, `guard_complete`, `guard_accept_adr`, `guard_accept_spec`, `guard_amend`, `guard_delete_branch`), so a test can hold each one to its words.

   | Step | Switch | It takes the step only when |
   |---|---|---|
   | Merge a pull request | `merge_own_prs` | the pull request is its own (`supervise/<ADR id>`), open, mergeable, its CI reported checks and every one is green (no checks reported is not green), no reviewer's latest review asks for changes, it has at least `merge_min_approvals` approvals (default 0), and the head is the commit it pushed. It merges with a merge commit, never a squash, and names the head it expects, so a push after its read makes the merge fail |
   | Mark an ADR Completed | `complete_adrs` | every phase reads built, nothing of it is left unlanded, every workplan that references it is done with every step done, its gate passes on the default branch, and the project's full test suite (`gate.full`) passes there with tests reported and none failed. **An ADR is not complete until its workplan is complete and all tests pass** (the owner, 2026-11-29). It runs `hexa adr complete` with that evidence as the reason, never `--force`; with no `gate.full` declared it does not close anything |
   | Accept an ADR | `accept_adrs` | its `**Drivers:**` line quotes the owner, the supervisor did not write the file (the commit that added it was not its own), and its spec is accepted. The quote becomes the recorded reason |
   | Accept a spec | `accept_specs` | `hexa spec check` passes (an example and a negative scenario per decision) and the spec file is committed and unchanged. It records `hexa-supervisor` as the one who accepted, so the ledger shows it was not a person |
   | Amend a sealed test | `amend_sealed` | through `hexa spec amend` only, for a sealed file whose bytes changed in a commit, and only on its own `supervise/<ADR id>` branch, so the amendment reaches the default branch only through a pull request it then has to get green |
   | Delete a branch | `delete_own_branches` | the branch is its own, its pull request was closed without merging, the grace period has passed (`branch_grace_days`, default 7), and the head and the command that restores it are written to `wakes.jsonl` first |

   A pull request of its own that a person closes unmerged is a no: the supervisor does not open another for that ADR, and reports it as a `person` item, until the person runs `hexa supervise status --unpark <ADR id>:declined`.

   These stay with the person whatever the config says, and the domain has no action that leads to them (`refuse_person_only`, `may_push`, `may_write`):
   - push to the default branch or any branch not its own, and force-push;
   - change a budget, a tier, `.hexa/project.json` or its own config, so it never widens its own limits;
   - `founding-goals.md`;
   - edit a path another task leases, or start an ADR another task holds.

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
       "budget_usd_per_day": 100.0,
       "stale_warn_days": 21,
       "branch_grace_days": 7,
       "merge_min_approvals": 0,
       "max_gates_per_wake": 6,
       "do_args": [],
       "notify": null,
       "delegate": {
         "merge_own_prs": true,
         "complete_adrs": true,
         "accept_adrs": true,
         "accept_specs": true,
         "amend_sealed": true,
         "delete_own_branches": true
       }
     }
     ```

   - **Logs.** stdout and stderr go to journald (`journalctl --user -u hexa-supervise`), one JSON object per pass on stdout and one line per action on stderr. Every pass also appends to `wakes.jsonl` in the state directory.
   - **Other platforms.** On macOS a launchd agent (`KeepAlive`) starts the same `serve`; that unit is a later phase. Where neither exists, `hexa supervise run` from cron gives the one-pass behaviour without event wakes.

8. **The report says each thing once.**
   - Every pass appends one JSON line to `wakes.jsonl`: the time, the trigger (schedule, file, fetch, forge, request), each project, each item with its class, what was done (the command and its result object), what was skipped and why, and the spend.
   - `hexa supervise status` reads it and prints, per ADR, what is left, who it waits on, its pull request, and when the supervisor last touched it. It works whether the service is up or not, and says which.
   - When `notify` is set (a command template, `{summary}` and `{json}` substituted), it runs when something new needs the person: a `person` item not reported before, an item newly `parked`, a budget reached, or a failed pass. Nothing new notifies no one. The supervisor never sends mail or messages itself.

9. **Budgets bound every step, and the supervisor spends nothing it was not given.**
   - Dispatching needs a daily cap, in US dollars, the unit of `inference.budget_usd_per_day`: `supervise.budget_usd_per_day`, $100 a day by default (the owner's figure). Set to `null`, it falls back to `inference.budget_usd_per_day`; with neither, the service runs in `report` mode and says once, as a `person` item, that a budget is needed to do work.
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

12. **The rules that say an agent never takes these steps change in the same pull request.** Each now names the supervisor as the one exception, behind its switch:
    - `CLAUDE.md`: the bypass table's spec row, pipeline step 3 ("An agent never accepts a spec") and step 5 (no agent commit edits a sealed test), and the no-daemon paragraph near the top;
    - `AGENTS.md` and its source, `hexa-cli/assets/templates/claude-md-hexa-section.md`: "A person runs `hexa spec accept`. An agent never does." and "There is no daemon";
    - the `hexa-workflow` skill, `hexa-cli/assets/skills/hexa-workflow/SKILL.md` and its installed copy `.claude/skills/hexa-workflow/SKILL.md`: "A person accepts the spec. An agent never does.";
    - `README.md`: "no daemon", and "a person reads and accepts them … no agent commit may edit it";
    - `ARCHITECTURE.md`: "no daemon … Every verb runs in-process and exits";
    - the `hexa spec` help line in `hexa-cli/src/main.rs`.

    ADR-2610221540 is accepted and append-only (ADR-2609151930), so its §4 and §6 are not edited; this proposal amends them when it becomes an ADR. `founding-goals.md` says nothing about who accepts a spec, and is not touched.

## As built (2026-11-28)

What this pull request builds, against the decisions above:

- **Built:** `hexa supervise run|serve|status|wake|install|uninstall` (decision 1); the classes and every safeguard of decisions 4 and 6 as pure domain functions with unit tests; the six handed-over steps; dispatch through `hexa do run` against the ADR's recorded gate, on `supervise/<ADR id>` in the supervisor's own worktree, then push and one pull request per ADR through the forge port (decision 5); a run whose gate passes marks the workplan step it carried out done, in the same commit, and the workplan completed once no step is left; backoff, parking and unparking (decision 11); the daily budget (decision 9); the state file, `wakes.jsonl`, the pass lock and `notify` (decision 8); the systemd unit with sd_notify, the watchdog, SIGUSR1, SIGHUP and SIGTERM (decision 7). The forge port gains `pr_state` and `merge_pr`, for Forgejo and GitHub.
- **Built differently:** wakes come from the schedule, `SIGUSR1` and a fetch on `fetch_interval` that compares the remote refs and ADR files, not inotify. Its worktrees live in its state directory, not `hexa dev worktree`, and it does not register a ledger task; it skips any ADR a claimed or running task names. The budget counts all of today's priced spend, not only its own. One service covers the project it starts in, not a list.
- **Not built yet:** `hexa build` and `hexa harden` as steps (only `hexa do run`); fixing red CI and answering change requests on its pull requests (S5: a red or changes-requested pull request is reported, not fixed); the `hexa finish`, `hexa adr doctor` and `hexa plan reconcile` readings; the failed-unit and `OnFailure=`; managed mode and launchd (S6).
- **Tested:** `hexa-cli/tests/supervise_e2e.rs` runs passes in a throwaway repository with a stub model, a local bare remote and a fake Forgejo, over ADRs in every state, and shows each handed-over step taken when its safeguard holds and refused when it does not; `hexa-cli/tests/supervise_serve.rs` runs `serve` against a notify socket (READY, WATCHDOG, SIGUSR1, SIGHUP, SIGTERM), survives a kill -9 and restart, and passes `systemd-analyze verify`. Not tested: systemd itself starting, restarting or watchdog-killing the process, a real model, and a real forge.

## Phases

### S1. One pass, report only

`hexa supervise run` in `report` mode: decisions 3, 4 (classification), 8 and 11's loud failure. `hexa supervise status`. No model is called and nothing is written but the state file. This alone would have named ADR-2610281500 and ADR-2610281700 a week before CI did.

**Built:** red `d37894d`, green `ca74c0f` (PR #97); `hexa-cli/tests/adr_2611290029_spec.rs` passes 62 of 62 on 2026-12-01; S01 to S20 cover this phase.

### S2. The service

`hexa supervise serve`, `wake`, `install` and `uninstall`: decisions 1, 2 and 7, sd_notify and the watchdog, the lock, the multi-project list.

**Built:** red `d37894d`, green `ca74c0f` (PR #97); `hexa-cli/tests/adr_2611290029_spec.rs` passes 62 of 62 on 2026-12-01; S01 to S10 and S39 to S46 cover this phase. One service covers the project it starts in, not a list.

### S3. Fix the record

The `record` class and its half of decision 5: the supervisor's worktree, its ledger task, and the record verbs. No model is called.

**Built:** red `d37894d`, green `ca74c0f` (PR #97); `hexa-cli/tests/adr_2611290029_spec.rs` passes 62 of 62 on 2026-12-01; S15, S28, S29 and S32 to S35 cover this phase. The worktree lives in the supervisor's state directory and it registers no ledger task.

### S4. Do the work

The `agent` class: `hexa do run`, `hexa build` and `hexa harden` from the supervisor's worktree, decisions 5, 9 and 11's backoff and parking, then pushing and the pull request.

**Built:** red `d37894d`, green `ca74c0f` (PR #97); `hexa-cli/tests/adr_2611290029_spec.rs` passes 62 of 62 on 2026-12-01; S14, S20 to S24 and S47 to S60 cover this phase. Its step is `hexa do run`; `hexa build` and `hexa harden` are not steps yet.

### S5. Drive its pull requests

Forge reads and wakes, red CI and change requests as `agent` items.

Partly built: it reads its pull requests, merges its own green ones (S26, S27, S38) and reports red CI and change requests (S25). Fixing red CI and answering change requests are not built.

### S6. Managed mode and launchd

Decision 10, once ADR-2610281500 is accepted, and the launchd agent of decision 7.

Partly built: managed mode passes S53 to S55. The launchd agent is not built and is not in the spec.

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
- Work an agent may do gets done without the person: an ADR's next phase is built, gated, pushed and put up for review, and its pull request is kept green. The person's part shrinks to what decision 6 keeps for them, plus each step a safeguard refused, each reported once with its command.
- hexa gains one long-running process. The rule changes from "no daemon" to "no daemon anything depends on". It holds no state another verb needs, every verb works with it down, and it can be left uninstalled. ARCHITECTURE.md, README.md and CLAUDE.md say so in the pull request that accepts this.
- Unattended work costs money. The supervisor spends nothing without a daily cap, and its spend is its own line in `hexa spend`.
- A second writer appears in the repository and on the forge. Leases, its own worktree, its own branch prefix and its own pull requests keep it out of other agents' way, and decision 6 holds each step it takes to a safeguard and keeps it off the four that stay with the person.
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

- Whether `install` should ask for the daily budget rather than default to $100.
- The default intervals and backoff, which S4's runs should settle with data.
- The spec. This stays Proposed until one is drafted and accepted (ADR-2610221540).

## Implementation

Built on PR #97, branch `claude/project-thread-kt6g3f`, ahead of this ADR's spec: that order broke hexa's gate-first pipeline, and the "As built" section above says what exists. To put it right, the spec is drafted from this ADR and the port and domain files it names (`hexa-core/src/ports/supervisor.rs`, `hexa-core/src/domain/supervisor.rs`, and the `PrState`, `CheckRollup`, `rollup` and `review_outcome` additions to `hexa-core/src/domain/forge.rs`), never from the implementation. The owner accepts it with `hexa spec accept ADR-2611290029`. Its tests are generated or written from the scenarios, shown red at a commit without the implementation, and sealed; only then does the code count, and only then does this ADR get a `**Built:**` line. Until then its gate fails, and CI's `hexa adr gates --ci` and `hexa spec verify --ci` steps say so.

That is now done: the owner accepted the spec, its 62 tests went red at `d37894d` and were sealed, and they pass since `ca74c0f`. S1 to S4 carry `**Built:**` lines; S5 and S6 are partly built, and their phases say what is left.

## References

- PR #97 (the code, the tests and the rules it changes).
- ADR-2610221540 (the gate-first pipeline; §4 and §6 amended for the supervisor alone, decision 6).
- ADR-2611161800, ADR-2611151030, ADR-2611051850, ADR-2611031914, ADR-2610281500, ADR-2610281011, ADR-2611020815.

## Gate

`hexa spec verify ADR-2611290029`.
