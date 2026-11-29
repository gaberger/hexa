> **Proposal, not yet an ADR** (2026-11-29). Kept here until the owner accepts it; see the Gate line.

# proposal 2611291520: A sign-off is checked against the forge, not taken from a name

**Status:** Proposed
**Date:** 2026-11-29
**Drivers:** the owner, 2026-11-29: "we need to figure out how to run hexa in a duet env". hexa reserves `hexa spec accept` for a person (ADR-2610221540 §3), and the owner now works mostly from a phone through hosted agent sessions. Eleven specs wait on that one step today: eight in gaberger/hexa#101, two in #96, one in #97. gaberger/hexa#99 adds an owner-only "Accept a spec" workflow so the owner can accept from the GitHub app.
**Supersedes:** none. Would amend ADR-2610221540 §3 (who accepts) by adding how hexa knows who accepted.
**Gate:** none until accepted. On acceptance: `hexa spec draft` from this text, the owner runs `hexa spec accept`, sealed tests, then `hexa spec verify` on the id this file gets in `docs/adrs/`.

## Context

**hexa records who accepted a spec as a name, and checks nothing about it.** `Acceptance` in `hexa-core/src/domain/spec.rs` is `{ by: String, sha256: String }`. `acceptor` in `hexa-cli/src/commands/spec_ledger.rs` takes `--by` as given, or `git config user.name`, or `$USER`. Any process that can write the file can write any name. Nothing in `hexa spec check`, `hexa spec verify` or CI asks whether that name was the person.

**An agent in a hosted session acts as the owner on GitHub.** Measured in a Claude Duet cloud session on 2026-11-29: the session's GitHub token authenticates as `gaberger` with admin permission on the repository. Main's ruleset ("Protect main", required checks `gates` and `lint`) has the Admin role as a bypass actor with mode `always`, and the API reports `current_user_can_bypass: always` for that token. So "the owner did it" is not evidence that a person did it. A check that only compares an actor to `repository_owner`, as #99's workflow does, cannot tell the owner's tap from an agent using the owner's token, **unless** the agent's token cannot take that action.

**Two GitHub facts do separate the person from the agent today.**

1. **The agent's integration cannot dispatch a workflow.** `POST /repos/gaberger/hexa/actions/workflows/ci.yml/dispatches` from the session returned `403 Resource not accessible by integration` (the request named a ref that does not exist, on a workflow with no dispatch trigger, so nothing could have run either way). A `workflow_dispatch` run started by the owner is therefore the owner's own tap, from the GitHub app, the website or the owner's own `gh`.
2. **What the integration writes carries its app.** Of the 37 comments `gaberger` has made on the repository's issues and pull requests, 12 carry `performed_via_github_app: claude` and 25 carry none. The 31 most recent merge events all carry none. A comment or merge made through the agent's integration says so in the API.

Both are properties of how the integration is installed, not of hexa. If the owner ever gives an agent a personal token with `actions: write`, fact 1 stops holding, and nothing on GitHub can tell. The decision states them as the assumptions they are.

**The phone matters.** The owner reads and merges pull requests in the GitHub app. Typing an ADR id and a branch name into a dispatch form on a phone is slow and error-prone; a comment on the pull request that holds the spec names the branch by itself.

## Decision

1. **A sign-off records where it was made.** `Acceptance` in `hexa-core/src/domain/spec.rs` gains `via: Option<SignOff>`. `SignOff` is a new domain value in `hexa-core/src/domain/signoff.rs`, re-exported by `hexa-core/src/ports/signoff.rs`:

   ```rust
   pub struct SignOff {
       pub forge: String,   // "github"
       pub repo: String,    // "gaberger/hexa"
       pub run_id: u64,     // the workflow run that wrote the acceptance
       pub actor: String,   // the login that started the run
   }
   ```

   `by` stays, for people to read. `via` is not part of the spec's content hash, as `accepted` already is not. `hexa spec accept` gains `--via github:<owner>/<repo>:<run_id>`; without it, `via` is absent and the acceptance is local.

2. **The verdict is a pure function.** In `hexa-core/src/domain/signoff.rs`:

   ```rust
   pub struct RunFacts {
       pub workflow_path: String, pub event: String, pub actor: String,
       pub triggering_actor: String, pub head_branch: String,
       pub conclusion: String, pub artifacts: Vec<String>,
       pub comment_via_app: Option<String>, // issue_comment runs: the comment's performed_via_github_app
   }
   pub struct Expectation { pub workflow_path: String, pub default_branch: String,
       pub signers: Vec<String>, pub adr: String, pub sha256: String }
   pub enum Verdict { Signed, Refused(Vec<String>) }
   pub fn verify(s: &SignOff, e: &Expectation, f: &RunFacts) -> Verdict;
   ```

   A sign-off is `Signed` only when every one of these holds; otherwise `Refused` lists each that failed:
   - `f.workflow_path == e.workflow_path` (default `.github/workflows/spec-accept.yml`);
   - `f.event` is `workflow_dispatch` or `issue_comment`;
   - `f.actor == f.triggering_actor == s.actor`, and `s.actor` is in `e.signers`;
   - `f.head_branch == e.default_branch`, so the workflow logic that ran is the reviewed one on the default branch;
   - `f.conclusion == "success"`;
   - for `issue_comment`, `f.comment_via_app` is `None`;
   - `f.artifacts` contains `signoff-<adr>-<first 12 hex of sha256>`, which binds the run to this spec's content.

3. **A driven port reads the run.** `SignOffSource` in `hexa-exec/src/ports.rs`, beside `Forge`: `fn run_facts(&self, repo: &str, run_id: u64) -> Result<RunFacts, ForgeError>`. The GitHub adapter reads `GET /repos/{repo}/actions/runs/{id}`, its artifacts, and for an `issue_comment` run the comment's `performed_via_github_app`. It needs only `actions: read` and `issues: read`, and never writes.

4. **Signers come from the base branch.** `.hexa/project.json` gains `"signoff": { "require": bool, "signers": [logins], "workflow": path }`. The check reads it from the merge base, never from the change under review, so a pull request cannot add its own signer. With no `signers`, the signer is the repository's owner as the forge reports it. `require` defaults to false, so a scaffolded project's local `hexa spec accept` keeps working; hexa's own `project.json` sets it true.

5. **`hexa spec verify --signoffs --since <base>`.** For every spec whose `accepted` changed between `<base>` and `HEAD`, the acceptance must carry a `via` that `verify` finds `Signed`. A missing `via` or a refusal is an error naming the ADR, every failed condition, and the two ways to sign (Run workflow "Accept a spec", or comment `/accept <ADR>` on the pull request). An acceptance unchanged since `<base>` is not checked again: artifacts expire, and an acceptance already merged to a protected default branch stands on that merge. With `signoff.require` false, the same findings are warnings. CI runs it on every pull request with `permissions: actions: read, issues: read`.

6. **The workflow writes what the check reads.** The "Accept a spec" workflow (#99) passes `--via github:${{ github.repository }}:${{ github.run_id }}` to `hexa spec accept`, and after accepting uploads one empty artifact per spec named `signoff-<ADR>-<sha12>`. It gains a second trigger: an `issue_comment` on a pull request whose body starts `/accept ` followed by ADR ids, by a signer, with `github.event.comment.performed_via_github_app` empty; the branch is the pull request's head. In both modes it builds hexa from the default branch, not from the branch it accepts on, so code under review never runs with the job's write token. It reacts to the comment with the result.

7. **A merge to the default branch is checked after it lands.** `hexa spec verify --merged <sha>` finds the pull request that merged `<sha>` and fails if its `merged` event carries `performed_via_github_app`. CI runs it on every push to the default branch. This detects; it cannot prevent. Prevention is the ruleset's, and that is the owner's setting, not hexa's.

8. **The assumptions are stated where the rule is.** The rule text in `hexa-cli/src/commands/spec_ledger.rs` and the skill `/hexa-workflow` say that a `workflow_dispatch` sign-off counts only while no agent holds a credential that can dispatch workflows, and an `issue_comment` sign-off only while agents write through an integration that GitHub marks. An agent never runs either action, and never passes `--via` by hand: `--via` is written only by the workflow, and decision 2 rejects a `via` whose run did not upload the matching artifact.

## Consequences

- An agent can still write `"accepted"` into a spec file. It cannot make that acceptance pass CI, because it cannot produce a successful run of the sign-off workflow, on the default branch, started by a signer, that uploaded an artifact named for that spec's hash.
- The owner signs from the phone with one comment on the pull request, or a dispatch from the Actions tab. At a computer, `gh workflow run spec-accept.yml` works the same.
- Local `hexa spec accept` stays for projects that do not set `require`. In hexa itself, a local accept passes `hexa spec check` and fails `--signoffs` on the pull request until the owner signs through the workflow.
- Acceptances already in history are not touched.
- **The same record can later cover the other reserved steps** (accepting an ADR, a sealed-test amendment, Completed). Each would get its own workflow input and artifact name; that is a later decision.

## Options considered

- **Trust `by`, as now.** Rejected: it is the gap.
- **Require signed commits from the owner.** The owner has no signing key on the phone, and GitHub web edits are signed by GitHub's own key whoever clicks, including an agent's integration acting as the owner.
- **A pull request review approval.** Agents open pull requests as the owner, and GitHub does not let an author approve their own pull request.
- **Remove the Admin bypass from the ruleset.** Worth doing (it stops an agent token pushing to `main` past required checks), but it is the owner's setting, and it does not by itself tell hexa who accepted a spec. The plan that carries this proposal recommends it separately.
