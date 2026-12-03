# ADR-2611291346: A gate runs model-written code inside a confinement

**Status:** Accepted
> 2026-11-29 Accepted: the owner asked for it (G, 2026-11-29, replying to the research review that ranked repeated evals and sandboxed gates first and second: "write both ADR and accept"). Recorded by the agent that wrote it, on their behalf. Its spec is drafted by hand (no completion model was reachable), not accepted: `hexa spec accept` for it is the owner's.
**Date:** 2026-11-29
**Drivers:** G, 2026-11-29. A review of the AI Research Index against hexa (`hexa-research-review/techniques-for-hexa.md`, in the project's shared files) ranked this second of nine techniques: "gate commands run code the model wrote, with your full environment and network. That matters more once the supervisor in #97 starts merging on its own." The owner's answer to that list: "write both ADR and accept". The research's Agent sandboxes section converges on one shape (OpenShell, nono, Agent Substrate, Docker Sandboxes, SPACE): the agent's commands run inside a boundary enforced outside the agent, egress denied by default, credentials brokered rather than inherited.
**Supersedes:** none. Amends the supervisor's ADR (Proposed in PR #97, not yet on main) by decision 7. Builds on ADR-2606071323 (run isolation in worktrees), ADR-2610281500 (managed mode), ADR-2611160910 (the eval) and ADR-2611240900 (gates run where the project says tests run).

## Context

- **Every gate runs code a model wrote.** `cargo test` compiles and runs whatever the model put in the tree, `build.rs` and procedural macros included, and so does any evidence command a person or a model names.
- **The gate runs with everything the operator has.** `run_evidence` (`hexa-exec/src/direct_exec.rs`) runs `bash -c` in the worktree with the caller's whole environment and network. Outside managed mode nothing is removed; inside it, only the managed settings and `ANTHROPIC_*` are (`managed_child_env_removals`, ADR-2610281500 §7). Other providers' keys, cloud credentials, `SSH_AUTH_SOCK`, a forge token and the operator's home directory are all reachable from a test the model wrote.
- **There are many such paths, not one.** `run_evidence` is called from `hexa-exec/src/direct_exec.rs`, `direct_react.rs`, `direct_apply.rs`, `adversarial.rs` (`hexa harden`), `spec_author.rs` and `test_exec.rs`, and from `hexa-cli/src/commands/gate.rs` (`hexa do gate`) and `hexa-cli/src/commands/adr/mod.rs` (`hexa adr gates`). `hexa loop`, `hexa ci`, `hexa plan` and `hexa eval` spawn `bash` themselves.
- **Worktree isolation protects the operator's tree, not the machine** (ADR-2606071323). The bench says what is missing: "MicroVM isolation — via `hexa sandbox` — is the heavier alternative for untrusted/destructive fixtures; tracked in the ADR" (`hexa-cli/src/commands/bench.rs`). No `hexa sandbox` exists and no ADR tracks it.
- **The eval runs a model with permission prompts bypassed**, and ADR-2611160910 §5 says plainly: "the model can reach the rest of the machine; run it on a machine where that is acceptable."
- **Managed mode leaves confinement to the harness** (parley runs hexa inside its own sandbox, ADR-2610281500). That is right for a harness, and leaves every other path open.
- **The supervisor would make this unattended.** The supervisor's ADR (Proposed, PR #97) has `hexa supervise serve` run `hexa do run`, `hexa build` and `hexa harden` on its own, push its branch, and merge its own pull request when CI is green. Nobody watches those gates run, and a test that reads `~/.ssh` or posts a token passes as well as one that does not.
- **A gate under `test.remote` runs on the project's runner** (ADR-2611191120, ADR-2611240900), whose confinement is the runner's, not this machine's.
- **The rule this repository learned**: a gate that degrades silently is worse than no gate. A confinement that quietly falls back to none, and still reports a pass, would be that.

## Decision

1. **A `Confinement` port in `hexa-exec/src/ports.rs`, wired in `hexa_exec::default_deps()`, is the one way hexa starts a gate or evidence command.**

   ```rust
   pub trait Confinement: Send + Sync {
       /// The adapter's name as runs record it: "none", "landlock", "container", "sandbox-exec".
       fn name(&self) -> &'static str;
       /// Whether this adapter can confine on this machine now, and why not.
       fn probe(&self) -> Availability;
       /// The command, wrapped so it runs under `policy`; an error when it cannot be.
       fn wrap(&self, cmd: GateCommand, policy: &ConfinementPolicy) -> Result<tokio::process::Command, ConfinementError>;
   }
   ```

   `GateCommand` (the shell text, the working directory, the run's temporary directory) and `ConfinementPolicy` are value types in `hexa-core/src/domain/confinement.rs`, reached through `hexa-core/src/ports/confinement.rs`. Every call site in the Context list goes through one builder that takes the port, and a guard test fails on any `bash -c` of a gate or evidence command that does not.

2. **The policy is resolved by a pure function from `.hexa/project.json → sandbox`, the worktree and the build caches.** `resolve_policy(config, worktree, caches, home) -> ConfinementPolicy` in `hexa-core/src/domain/confinement.rs`, touching no file and no environment. The defaults:
   - **Environment:** an allowlist. `PATH`, `HOME`, `USER`, `LANG`, `LC_*`, `TERM`, `TZ`, `TMPDIR`, `CARGO_HOME`, `RUSTUP_HOME`, `CARGO_TARGET_DIR`, `GOPATH`, `GOCACHE` and the `HEXA_TEST_*`, `HEXA_BIN` and `HEXA_NO_SKIP` switches, plus whatever `sandbox.env_allow` names. Everything else is removed: no provider key, cloud credential, agent socket or forge token reaches the gate unless the project names it.
   - **Network:** denied, except the hosts in `sandbox.allow_hosts` (empty by default; a Rust project names its registries, such as `crates.io` and `static.crates.io`) and loopback inside the confinement.
   - **Writes:** the worktree, the build caches (`target/`, the package caches under `CARGO_HOME` or `GOPATH`, `node_modules/`) and a temporary directory per run, plus `sandbox.write_allow`. Everything else is read-only.
   - **Reads:** everything except `sandbox.deny_read`, which by default holds `~/.ssh`, `~/.aws`, `~/.azure`, `~/.config/gcloud`, `~/.kube`, `~/.docker/config.json`, `~/.netrc`, `~/.gnupg`, `~/.git-credentials` and `~/.config/gh`.

   The environment allowlist is applied by every adapter, `none` included, because it needs nothing from the kernel. A project that needs the old behaviour writes `"env_allow": ["*"]`, and the run records that it did.

3. **Four adapters, chosen by `sandbox.adapter`.**
   - `none`: no kernel confinement; the environment allowlist still applies. Today's behaviour, named.
   - `landlock` (Linux): Landlock rules for the file policy and an unprivileged user and network namespace for the network policy, with an egress proxy inside hexa's process for `allow_hosts`. No root, no daemon, no new service: the confinement lives as long as the command.
   - `container`: the command runs in a container or microVM runtime the project names in `sandbox.container`, with the worktree and caches mounted and the same environment and host policy. This is the heavier isolation the bench comment called `hexa sandbox`.
   - `sandbox-exec` (macOS): a generated profile for the file and network policy. Weaker than `landlock`, and named as such.

   `auto` picks `landlock` on Linux and `sandbox-exec` on macOS when the probe says they can confine, and otherwise `none`.

4. **A confinement that cannot be applied fails the gate; it never falls back in silence.** When the named adapter's probe fails (no Landlock in the kernel, user namespaces disabled, no container runtime), the gate fails with the code `confinement-unavailable`, the probe's reason, and the setting that changes it. Only `auto` may resolve to `none`, and when it does, every run says so on its first line and in its record: `confinement: none (auto: landlock unavailable: <reason>)`.

5. **Every result says what it ran under.** The run record (`~/.hexa/runs/`), the gate ledger, the JSON object `hexa do gate` and `hexa do run` print, and the `Gate:` trailer of the commit they make carry `confined: <adapter>`. A gate that ran under `env_allow: ["*"]` says `env: inherited`. Evidence that does not say how it was run cannot be read as confined.

6. **The eval and the bench run their scenarios confined.** `hexa eval run` starts each scenario's `claude -p` process, its setup and its outcome command through the port, with the scenario's temporary repository as the worktree and the inference endpoint the eval is configured with added to `allow_hosts` for that process alone. `hexa bench agentic` runs each fixture's gate through it. ADR-2611160910 §5's warning then holds only under `none`.

7. **The supervisor does not dispatch unconfined, unless the person says so.** This amends the supervisor's ADR (PR #97):
   - Its `agent` items (`hexa do run`, `hexa build`, `hexa harden`) are dispatched only when the resolved adapter is not `none`. Otherwise the item is a `person` item that names this decision and the setting, `.hexa/project.json → supervise.allow_unconfined: true`.
   - That setting is the person's alone, as that ADR's decision 6 already keeps `.hexa/project.json` from the supervisor, so it never widens its own limits.
   - `guard_merge` refuses to merge a pull request of its own whose gate evidence records `confined: none`, unless `allow_unconfined` is set.
   - Report mode, `record` items and reading are unaffected: they run no model-written code.
   - If the supervisor's ADR is accepted first, this decision applies to it from the phase that builds it; if it is built first, this decision's phase S3 adds the check before the supervisor dispatches unattended.

8. **Where something else confines, hexa records it and does not double-wrap.**
   - Under `test.remote`, the gate runs on the project's runner (ADR-2611240900), whose confinement is the runner's. hexa records `confined: remote`; the project is responsible for its runner.
   - Under managed mode, the harness confines (ADR-2610281500). hexa's resolved adapter is `none` unless the project names one, and it records `confined: harness`.

9. **The default changes only when an adapter exists to change it to.** Until phase S2 lands, the default is `none` with the environment allowlist of decision 2. From S2 on, the default is `auto`. A project that opts out writes `"adapter": "none"` itself.

## Phases

### S1. The port, the policy and every path through it

Decisions 1, 2, 4 and 5 with the `none` adapter: the port, `confinement.rs` in `hexa-core`, `resolve_policy`, the environment allowlist, every gate and evidence path routed through the port with its guard test, and `confined:` in every result.

### S2. Linux confinement

Decision 3's `landlock` adapter, `auto`, and decision 9's change of default.

### S3: moved

On 2026-12-03, at the operator's choice ("Split and close"), phase S3 (the supervisor and the eval) moved to ADR-2612031808, which is Proposed. This ADR is S1, S2 and S4, all built.

### S4. Heavier and other platforms

Decision 3's `container` and `sandbox-exec` adapters, and decision 8's records for remote and managed runs.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Credential-free gates | Keeps API keys, cloud credentials and SSH agents out of the tests a model wrote | S1 |
| Confinement in the record | Says on every gate result and commit whether the code ran confined, and how | S1 |
| Linux sandbox for gates | Runs gate commands with no network but the registries a project names, and writes only to the worktree and caches | S2 |
| Confined evals | Runs eval scenarios and bench fixtures inside the sandbox instead of on the open machine | S3 |
| Supervisor refuses to run unconfined | Keeps the unattended supervisor from running or merging model-written code outside a sandbox unless the person allows it | S3 |
| Container and macOS sandboxes | Runs gates in a container or microVM, or under macOS's sandbox, for heavier or non-Linux isolation | S4 |

## Consequences

- A test the model wrote can no longer read a provider key or an SSH key, or post to an arbitrary host, on a machine where an adapter confines. On `none` it still can, and every result says so.
- Some projects will see their gates fail on the first run: a test that reached the network, or a build script that wrote outside the worktree. That failure is the point; `allow_hosts`, `write_allow` and `env_allow` are where the project says what it needs, and each is visible in review.
- The environment allowlist changes behaviour on every machine in S1, before any kernel confinement exists. A gate that relied on an inherited variable fails until the project names it.
- Network denial needs an egress proxy for `allow_hosts`. It is in-process and lives as long as the command, which keeps hexa free of daemons.
- The supervisor of PR #97 cannot run unattended on a machine with no working adapter unless the person sets `allow_unconfined`.
- macOS's `sandbox-exec` is deprecated by its vendor and weaker than Landlock; it is a second adapter, not the standard.

## Impact Analysis

Decision type: modify. Every path that spawns a gate or evidence command changes how it spawns; none is deleted.

Consumer map of `run_evidence` (from `grep -rn "run_evidence(" hexa-*/src`):

| File | Calls |
|---|---|
| `hexa-exec/src/direct_exec.rs` | 2 |
| `hexa-exec/src/direct_react.rs` | 2 |
| `hexa-exec/src/test_exec.rs` | 3 |
| `hexa-exec/src/adversarial.rs` | 2 |
| `hexa-exec/src/direct_apply.rs` | 1 |
| `hexa-exec/src/spec_author.rs` | 1 |
| `hexa-cli/src/commands/gate.rs` | 2 |
| `hexa-cli/src/commands/adr/mod.rs` | 1 |

Files that spawn `bash` themselves and must be read for gate or evidence commands: `hexa-cli/src/commands/loop_cmd.rs`, `ci.rs`, `plan/mod.rs`, `eval.rs`, `agent.rs`, `hey.rs`, `scaffold.rs`, `hook/mod.rs`, and `hexa-exec/src/test_exec.rs`, `direct_exec.rs`. Not every one runs a gate; S1's guard test settles which do.

| Impact | What | When fixed |
|---|---|---|
| HIGH | A gate that read an inherited variable fails under the allowlist | S1, by naming it in `env_allow` in this repository's `.hexa/project.json` |
| HIGH | A test that reaches the network fails under `landlock` | S2, by `allow_hosts` |
| MEDIUM | The `Gate:` trailer and run record shapes gain a field | S1; readers of the old shape still read |
| LOW | Docs that describe gates (`hexa-git-effects` skill, AGENTS.md) | S1 |

Build gates for every phase: `cargo check --workspace`, `cargo test --workspace`, `hexa analyze . --grade A+ --exit-code`.

## Not decided here

- Brokering credentials into the confinement (a gate that must call a cloud API with a scoped token). Today the project names the variable in `env_allow`; a broker is later.
- Confining the model's own tool calls during a do-loop run, beyond the gate. The do-loop's tools are hexa's guarded tool library; the code it writes runs only in gates.
- Confining `claude -p` when hexa delegates to it outside the eval.

## Implementation

The four phases above, in order. S1 changes no kernel state and is testable anywhere. S2 needs a Linux machine with Landlock (kernel 5.13 or later) and unprivileged user namespaces to prove; whether this repository's CI runner allows unprivileged user namespaces is checked when S2 starts, not assumed. S3 should land before the supervisor dispatches unattended.

## References

- ADR-2606071323: worktree isolation for runs.
- ADR-2610281500: managed mode, and its environment removals (§7).
- ADR-2611160910: the eval, and its warning about the open machine (§5).
- ADR-2611240900 and ADR-2611191120: gates that run on the project's runner.
- The supervisor's ADR (Proposed, PR #97): the decision this amends. When it reaches main, its id replaces these references.
- ADR-2611291345: repeated evals; the confined eval of decision 6 runs under it.
- The research review, technique 2: OpenShell, nono, Agent Substrate, Docker Sandboxes and SPACE, as summarised in the AI Research Index (as of 2026-11-27).

## Addendum, 2026-11-30: what hardening the landlock adapter settled

`hexa harden` on `hexa-exec/src/confine_landlock.rs` confirmed 11 findings and fixed 9. Three of the fixes made a choice this ADR did not, recorded here so a later reader can revisit them:

- **A `deny_read` path inside a writable one.** Landlock rules add up down the tree, so a writable rule on the worktree also reached a denied path inside it. The adapter now grants writable directories their rights below the denied path's ancestors only in part (making entries, never reading or writing existing files), so a denied path stays unreadable. Make-rights are still inherited into a denied directory: a command can create a new file there, but cannot read what was there. Strictly narrower than before, when a denied path inside a writable one was fully open.
- **Listing the ancestors of a denied path.** Ancestors keep `READ_DIR`, so `ls /` and `ls $HOME` work. A denied directory's entry names are therefore listable; its contents are not.
- **Writable paths that do not exist yet** are created before the rules are made (a name with an extension as an empty file, otherwise a directory), since Landlock can only grant a path that exists. First-run caches such as `~/.cargo` then work.
- **Not decided:** a confined gate cannot start a confinement itself (the nested user namespace refuses the uid_map write), so this ADR's own ledger gate cannot be proven under `hexa adr gates --ci` with confinement on; and `.git/hooks` inside the writable worktree lets a gate plant a hook that runs unconfined. Both are recorded as gaps (`confined-gate-cannot-confine`, `confined-gate-writes-git-hooks`) for a later decision.

**Built:** S1, S2 and S4, 2026-11-30, on `claude/project-thread-q2ttrm` (PR #101). Red at `4ff994e`, sealed. At `af3b3fe`, `hexa spec verify --prove ADR-2611291346` passes 22, fails 0, with S18 to S21 pending: they test decision 7's supervisor guards, which wait on the supervisor's ADR (PR #97). Decision 6's eval and bench run confined; decision 7 is not built. `hexa harden` on the landlock adapter confirmed 11 findings and fixed 9 (the addendum above). The CI runner now runs every ADR gate confined, except the two the owner named in `adr.unconfined` (the addendum below), at `2f46612`. Architecture grade A+ 100/100.

## Addendum, 2026-11-30: two ledger gates run unconfined, by the owner's choice

The first addendum left open that a confined gate cannot start a confinement. Two ledger gates do exactly that: this ADR's own (`hexa spec verify ADR-2611291346`, whose tests start the landlock confinement) and ADR-2609132049's `cargo test --workspace`, which runs those same tests. Under `hexa adr gates --ci` both came out "not proven here" and failed the run.

Asked on 2026-11-30 whether CI should run those two outside the sandbox, the owner answered "ok". So:

1. `.hexa/project.json → adr.unconfined` maps an ADR id to the reason its gate runs with no confinement. `hexa adr gates` runs a listed gate under the `none` adapter, recorded as named (decision 8), and prints that it ran unconfined and why.
2. An entry that names no ADR with a recorded gate, or gives no reason, fails the ledger, as a wrong `adr.unbuilt` entry does.
3. Every other gate still runs confined. The exemption is per ADR and written down, never a switch for the whole ledger.

Running it unconfined exposed one more bug, fixed at `d488e21`: `hexa spec verify` runs each test confined, and each confinement inside another puts its run directory under the outer TMPDIR, so the innermost proxy socket's path outgrew the 107 bytes a unix socket address holds and the gate refused as `confinement-unavailable`. The adapter now reaches a socket whose path is too long through its open directory (`/proc/self/fd/<n>/proxy.sock`).

The CI runner then showed the real refusal: `cannot start a process in new namespaces: Permission denied`. `hexa spec verify` confines each test it runs, so the ledger gate running unconfined still left the tests one confinement deep, and this runner refuses a nested user namespace. So, at `91e6ee1`, `hexa adr gates` hands an unconfined gate's command `HEXA_UNCONFINED_BY` with the reason when that command is one hexa invocation and nothing else (any other command, such as ADR-2609132049's `cargo test --workspace`, must leave the tests it runs the usual environment), and a hexa started under it runs its own gates under `none` and prints `runs unconfined: <reason>`. The gates that hexa starts get the allowlisted environment, which leaves the variable out, so the tests themselves still start a confinement and still test it. Inside a confinement the variable lifts nothing, because the kernel's rules on the outer command still hold.

CI's last step, `hexa spec verify --ci`, runs every ADR's sealed tests again, confined, and so failed on this ADR's S11 for the same reason: a test that starts the confinement, inside another. So `hexa spec verify` reads `adr.unconfined` too, and runs a listed ADR's tests without the confinement here, printing that it does and why. It is the owner's same exemption, for the same ADR's tests, not a new one. A remote runner (`test.remote`) is unaffected.

The `.git/hooks` gap stays open.

## Gate

`hexa spec verify ADR-2611291346`.
