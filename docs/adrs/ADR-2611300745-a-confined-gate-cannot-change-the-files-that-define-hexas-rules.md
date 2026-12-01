# ADR-2611300745: A confined gate cannot change the files that define hexa's rules

**Status:** Proposed
**Date:** 2026-11-30
**Drivers:** G, 2026-11-30. A review of arXiv 2609.00006 ("Harness Engineering", a source-code study of eleven coding-agent harnesses, July 2026) found that Codex makes its workspace writable but marks `.git`, `.agents` and `.codex` read-only inside it (the paper's Table 8). ADR-2611291346 left the matching hole in hexa open as the gap `confined-gate-writes-git-hooks`. Asked whether to write it up, the owner answered "go".
**Supersedes:** none. Amends ADR-2611291346 (decision 2's write policy). Closes the gap `confined-gate-writes-git-hooks` recorded in that ADR's first addendum.

## Context

- **A confined gate may write anywhere in the worktree** (ADR-2611291346 §2). That is the point of a gate: `cargo test` writes `target/`, and a formatter rewrites source.
- **Some files in the worktree are not the code under test. They are hexa's rules and the repository's machinery**, and a test the model wrote can change them while the gate runs:
  - `.git/hooks/` and `.git/config`: a planted hook or a `core.hooksPath` runs later, unconfined, on the operator's next `git commit`. ADR-2611291346's first addendum names this gap and leaves it open.
  - `.claude/settings.json` and `.claude/settings.local.json`: hexa's hooks are installed here (`hexa-cli/assets/templates/hexa-claude-settings.json`). A gate that empties the `hooks` section turns off every refusal for the next session.
  - `.hexa/project.json` and `.hexa/ADR-rules.toml`: the full gate, the layers the grade reads, the sandbox policy itself, and the rules `hexa analyze .` enforces.
  - `founding-goals.md`: the one file no agent may touch.
  - The sealed tests each spec names under `sealed`, and the spec files in `docs/specs/` that hold their hashes.
- **The commit check does not catch these.** No agent commit can carry an edit to a sealed test, but that check reads what is committed. A planted git hook, a rewritten hook config, or a loosened sandbox setting is a file left on disk, not a line in the commit.
- **Where the gate runs, `.git` may or may not be inside the worktree.** In a linked worktree (`hexa dev worktree`, run isolation per ADR-2606071323) `.git` is a file that points at the main repository's git directory, which sits outside the writable worktree and is already read-only to a confined gate. When `hexa do gate` runs in the operator's own checkout, `.git` is a directory inside it, and writable.
- **The landlock adapter already narrows a path inside a writable one.** Its first hardening pass made a `deny_read` path inside the worktree unreadable by granting the worktree's ancestors partial rights only (ADR-2611291346, first addendum). A read-only path inside a writable one is the same shape with different rights.
- **The pattern is in production elsewhere.** Codex re-marks its protected paths read-only inside the writable root under each of its OS sandboxes (arXiv 2609.00006, Table 8). The paper reads source and measures nothing, so it shows the pattern exists, not that it works; this ADR's tests are what prove it here.

## Decision

1. **`ConfinementPolicy` gains `protected: Vec<PathBuf>`: paths that stay read-only even when they lie inside a writable path.** `resolve_policy` in `hexa-core/src/domain/confinement.rs` fills it, still a pure function: the caller passes in the git directory, the git common directory and the sealed test paths it has read, as it already passes the worktree, the caches and the home directory. The signature becomes:

   ```rust
   pub fn resolve_policy(
       config: &SandboxConfig,
       worktree: &Path,
       caches: &[PathBuf],
       home: &Path,
       machinery: &Machinery,
   ) -> ConfinementPolicy;

   /// What the caller read about the repository before the gate starts.
   pub struct Machinery {
       /// The git directory and the git common directory, absolute (they differ in a linked worktree).
       pub git_dirs: Vec<PathBuf>,
       /// Every path a spec in `docs/specs/` lists under `sealed`, relative to the worktree.
       pub sealed: Vec<PathBuf>,
   }
   ```

2. **The default protected list.** Relative to the worktree unless absolute:
   - every directory in `machinery.git_dirs` that lies inside a writable path;
   - `.hexa/project.json` and `.hexa/ADR-rules.toml`;
   - `.claude/settings.json` and `.claude/settings.local.json`;
   - `founding-goals.md`;
   - `docs/specs/`;
   - every path in `machinery.sealed`.

   A project adds paths with `sandbox.protect`. It removes a default only by naming it in `sandbox.unprotect`, and every run that removed one records which (decision 5). A path in the list that does not exist is still protected: the gate may not create it.

3. **Every kernel adapter enforces the protected list.**
   - `landlock`: the protected paths get read rights only, and the writable paths above them get their rights in part, as the adapter already does for a `deny_read` path inside a writable one. A protected path that does not exist yet is denied creation through its parent's rights.
   - `container`: each protected path that exists is mounted read-only over the writable worktree mount; for one that does not, the parent is checked after the run (decision 4).
   - `sandbox-exec`: the generated profile denies `file-write*` on each protected path.

4. **Under `none`, and wherever an adapter cannot apply a rule, hexa checks instead of enforcing, and a change fails the gate.** Before the command starts, hexa records the hash of each protected file and, for each protected directory, the sorted list of its entries with each entry's hash; for a git directory, only `config`, `hooks/` and `info/`, since objects and refs change legitimately when hexa itself commits after the gate. After the command exits, hexa compares. Any change, creation or deletion fails the gate with the code `protected-path-changed` and names each path, whatever the command's exit status. hexa does not restore the file: the operator sees what was written. A check is never reported as enforcement: decision 5 says which of the two ran.

5. **Every result says how the protected list was held.** The run record, the gate ledger, the JSON object `hexa do gate` and `hexa do run` print, and the `Gate:` trailer carry `protected: enforced`, `protected: checked` or `protected: off`, beside `confined:` (ADR-2611291346 §5). `off` is only possible when the project empties the list with `sandbox.unprotect`, and the run then lists what it removed.

6. **hexa's own writes happen outside the gate.** Sealing a test, accepting a spec, writing `.hexa/` state and committing all happen in hexa's process before the gate starts or after it ends, never inside the confined command. A gate whose command is itself hexa (`hexa spec verify`, `hexa analyze .`) still runs confined, and any write it needs under a protected path is a defect in that verb, found by this decision's guard test rather than by widening the list.

## Phases

### P1. The policy and the check

Decisions 1, 2, 4, 5 and 6 with the `none` adapter: `protected` and `Machinery` in `confinement.rs`, the callers reading the git directories and the sealed paths, the before-and-after check, `protected-path-changed`, and `protected:` in every result.

### P2. Enforcement in the kernel adapters

Decision 3 for `landlock`, `container` and `sandbox-exec`. The check of decision 4 stays on for any path an adapter could not cover.

## Features

| Feature | What it does | Phase |
|---|---|---|
| Rule files survive a gate | A gate that rewrites hexa's hook config, project config, sealed tests or founding goals fails and names the file | P1 |
| No planted git hooks | A test cannot leave a git hook or `core.hooksPath` that runs later outside the sandbox | P1 (detected), P2 (blocked) |

## Consequences

- The gap `confined-gate-writes-git-hooks` closes: blocked under `landlock`, `container` and `sandbox-exec`, detected and failed under `none`.
- A test that runs `git commit` or `git config` in the repository it lives in fails when the gate runs in the operator's checkout. Such a test should make its own repository in its temporary directory; one that cannot names the path in `sandbox.unprotect`, visibly.
- A gate whose command writes `.hexa/` state of its own (a graph rebuild, a memory write) fails until that write moves out of the gate or to a path not on the list. Only the two config files under `.hexa/` are protected, so `.hexa/graph/` and `.hexa/memory.jsonl` stay writable.
- The before-and-after check costs a read of each protected file per gate: a few files plus the sealed tests, small next to a test run.
- The check under `none` sees a change only after it happened. A hook planted and removed within one gate run, or a file changed and changed back, goes unseen. Only kernel enforcement closes that.

## Impact Analysis

Decision type: modify. `resolve_policy` gains a parameter; every caller passes it.

| Impact | What | When fixed |
|---|---|---|
| HIGH | Every caller of `resolve_policy` passes `Machinery` | P1 |
| MEDIUM | The `Gate:` trailer and run record gain `protected:` | P1; readers of the old shape still read |
| MEDIUM | A test in this repository that writes a protected path inside a gate fails | P1, by moving the write out of the gate |
| LOW | The landlock adapter's rule builder gains a read-only class | P2 |

Build gates for every phase: `cargo check --workspace`, `cargo test --workspace`, `hexa analyze . --grade A+ --exit-code`.

## Not decided here

- Restoring a protected file after a failed check. The operator decides what to keep.
- Protecting the operator's main checkout from a gate that runs in a linked worktree. The main checkout lies outside the writable worktree and is already read-only there (ADR-2611291346 §2).
- Protecting files outside hexa's own machinery, such as a project's CI configuration. A project adds those with `sandbox.protect`.

## References

- ADR-2611291346: confinement for gates, and the gap this closes (first addendum).
- ADR-2606071323: run isolation in worktrees.
- arXiv 2609.00006, "Harness Engineering: Anatomy, Architecture, and Evolution of Coding Agents", Table 8: Codex's protected paths. The review is in the project's shared docs, "Review: Harness Engineering (arXiv 2609.00006) for hexa".

## Gate

`hexa spec verify ADR-2611300745`.
