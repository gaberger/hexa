<p align="center">
  <img src=".github/assets/banner.svg" alt="hexa" width="900">
</p>

<p align="center">
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-edition%202021-dea584?style=flat-square&logo=rust&logoColor=white" alt="Rust"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-3fb950?style=flat-square" alt="License"></a>
  <img src="https://img.shields.io/badge/self--grade-A%2B%20100%2F100-3fb950?style=flat-square" alt="A+ 100/100">
  <a href="#limits"><img src="https://img.shields.io/badge/Release-Alpha-bc8cff?style=flat-square" alt="Alpha"></a>
  <a href="#built-with-hexa"><img src=".github/assets/badges/built-with-hexa.svg" alt="built with hexa" height="20"></a>
</p>

<p align="center">
  <strong>A scaffolding system that grades the architecture of what it builds.</strong><br>
  An AI writes the code. Two gates decide whether it counts:<br>
  a command that must exit 0, and an architecture grade that must hold.
</p>

<p align="center">
  <a href="#the-problem">The problem</a> &middot;
  <a href="#quick-start">Quick start</a> &middot;
  <a href="#the-workflow-verb-by-verb">Every verb</a> &middot;
  <a href="#why-hexagonal">Why hexagonal</a> &middot;
  <a href="#why-rust-go-and-typescript">Why static languages</a> &middot;
  <a href="#evidence">Evidence</a> &middot;
  <a href="#limits">Limits</a>
</p>

---

hexa is for anyone who uses an AI agent to write code and wants to know that the
result is still the system they designed. It builds projects in the
ports-and-adapters style, checks that the boundaries held, and ships in one
binary with no database and no daemon anything depends on. The two long-running
processes, the supervisor (`hexa supervise serve`) and the panel's web page on
localhost (`hexa panel serve`), are opt-in.

## The problem

Generating code stopped being the bottleneck. Checking it didn't.

An AI agent produces a working feature in minutes. It also produces features
whose tests pass and whose shape is wrong. A use case imports a database driver.
A domain type depends on an HTTP client. Nothing fails. The suite is green. The
next change is a little harder, and the one after that is harder still.

A test suite answers *does it run*. Nothing in that loop answers *is it still
the system I designed*.

### Why spec-driven development doesn't close it

The common answer is to write the spec first and have the agent implement it.
That moves the problem rather than solving it, for one structural reason:

> **A spec is prose. Prose cannot fail.**

Code drifts from a spec in silence, because nothing ever runs the spec. This
repository did it to itself with its own decision records: on 2026-09-15, 140
ADR ids were cited across the code and docs and **113 of them had no file**.
The most-cited decision of all, referenced 39 times, did not exist. Nothing
raised an error, because nothing read a citation against the ledger. A document
that cannot fail is indistinguishable from a document that is wrong.

`hexa adr doctor` is the gate that closed it: no cited id resolves to nothing,
and CI fails the build if one does. The audit that found it is
[`docs/analysis/2609151900-adrs-as-memory-investigation.md`](docs/analysis/2609151900-adrs-as-memory-investigation.md),
and [`docs/EVIDENCE.md`](docs/EVIDENCE.md) carries the command.

| | spec-driven | gate-driven |
|---|---|---|
| The artifact | prose | a command |
| Can it fail? | **no** | yes, with an exit code |
| When code drifts | the spec silently stops being true | the gate goes red |
| What decides done | a human reading two documents | the exit code |

A gate is executable, so it fails the moment it stops being true. That is the
whole difference, and it is why a spec in hexa is not prose. A decision record
is compiled to given/when/then scenarios by a model that sees the decision and
its ports, never the code. A person reads and accepts them (or the opt-in
supervisor does, where the project delegates it). Each becomes a sealed test
that must fail before the code exists, and no agent commit may edit it except
through `hexa spec amend`:

```bash
hexa spec draft <ADR>                 # scenarios from the ADR and its ports alone
hexa spec accept <ADR>                # a person accepts what "correct" will mean
hexa spec tests <ADR> --crate <dir>   # one test per scenario, each red, sealed
hexa spec verify --ci                 # every sealed test, run alone; drift fails
```

## Quick start

```bash
curl -fsSL https://raw.githubusercontent.com/gaberger/hexa/main/install.sh | bash
hexa bootstrap                       # prerequisites, inference server, config
```

That installs one binary from the latest release; `hexa self-update` keeps
it current, and `cargo build -p hexa-cli --release` builds it from source.
`hexa --version` names the commit it was built from, and a session opens with
a warning when the binary is behind its own checkout or a newer release.

**Scaffold**

```bash
# the floor alone: deterministic, runnable, carries its own rules
hexa init ./myapp --scaffold --lang rust

# the floor plus what you described, gated on the build AND the grade
hexa scaffold "A bookmark service: SQLite store, HTTP API, tag search" \
  --target ./myapp --lang rust --grade A
```

```
✓ 8 files (rust) — gate: cargo test
✓ floor gate green: cargo test
✓ 2 designs → 2 critiques → build GREEN
✓ gate re-run: PASS — 27 test(s) ran
✓ architecture grade: A+ — score 100/100 (floor A)
```

**Change one thing**

```bash
hexa do run "make add() return a + b, not a - b" \
  --file src/lib.rs --evidence "cargo test --test add"
```

hexa edits the file, runs the command, and commits **only if it exits 0**.
Otherwise the edit is reverted. A model that wanders commits nothing.

**Check the shape**

```bash
hexa analyze .                       # architecture grade + rule violations
hexa analyze . --grade A             # fail when the grade is below A
hexa analyze . --grade A --exit-code # …and on any violation: the CI gate
hexa graph consumers <path>          # who depends on this, before you delete it
```

**Review it**

```bash
# adversarial: hunt the target by lens, verify each finding, fix under the gate
hexa harden src/domain/merge.rs --gate "cargo test -p mycrate"

# cooperative: diverge, red-team, synthesize, build to the gate
hexa build "a bounded work queue" --target src/queue --gate "cargo test"

# either one, past any terminal or tool timeout
hexa harden src/ --gate "cargo test" --detach
```

A pass reports each phase as it runs, with elapsed time and a heartbeat, and
names which reviewer answered. If none did — a spend limit, an expired login —
it says nothing was reviewed rather than reporting a clean file.

**Stay in the loop**

```bash
hexa loop adr ADR-2609131800              # the decision, which must already exist
hexa loop gate "cargo test --test add"    # the command that must exit 0, before the code
hexa loop evidence "cargo test -- --nocapture"   # the measurement the decision rests on
hexa loop stage done                      # runs the evidence and writes it into the ADR
hexa loop                                 # where the work stands, yours and every other session's
hexa spend                                # tokens and dollars, by source and model
```

`stage done` appends the evidence command's own output to the ADR, with the
commit it ran at. The number in the decision record is the number the tree
produced. A failing evidence command appends nothing and refuses to close.
Evidence needs a recorded ADR to land in: `loop evidence` refuses without one.
`loop gate` warns when its command runs no test runner hexa reads; such a gate
passes only with `--uncounted`.

**Check the install**

```bash
hexa doctor                               # exits non-zero when a check fails
hexa go                                   # the next right thing
```

`doctor` resolves every configured tier against the backends it can actually
reach, so a tier naming a model nothing serves fails rather than printing the
config back.

With the hooks installed, a session opens by printing where the work stands,
any edit to project source with no recorded gate is stopped, and a code-writing
subagent must run in its own worktree.

It scaffolds Rust, Go and TypeScript. `hexa --help` lists every verb.
[Getting started](docs/GETTING-STARTED.md) has the longer version.

---

## What hexa does

There are two gates because they answer different questions.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/diagrams/pipeline-dark.svg">
    <img src=".github/assets/diagrams/pipeline-light.svg" alt="Floor, floor gate, build, gate, architecture grade, ship." width="460">
  </picture>
</p>

**The floor is not generated.** It comes from templates compiled into the
binary. The output is byte-identical on every machine, every run. A scaffold
you cannot reproduce is not a foundation, it is a draft. Its gate runs *before*
any model call, because a skeleton that will not build on your machine makes
everything measured after it meaningless.

**The second gate checks the shape.** `hexa analyze` grades the boundaries, and
`hexa scaffold --grade A` fails the build when the grade is not earned or any
import crosses a boundary. On `hexa analyze`, `--grade` is a letter floor — one
violation still grades A — so the CI gate adds `--exit-code`.

**Rules travel with the project.** Every scaffold ships a `.hexa/ADR-rules.toml`
that `hexa analyze` runs from then on. The scaffold is not a starting point you
leave behind. It is the contract the project keeps being measured against.

**The loop is recorded, and the hooks read it.** Decide, gate, build, harden.
`hexa loop` keeps the ADR, the gate, the evidence and the stage in
`.hexa/loop.json`, one entry per session, so a reviewer of the pull request
sees which decision the work is under and which command proved it — and a
second session in the same checkout sees what the first is doing, including a
run in flight, rather than silently overwriting it. The ADR is the durable
record; the loop file points at it, and `hexa loop stage done` writes the
evidence command's output into it. `hexa do`, `hexa build` and `hexa harden`
record their gate as they run. The hooks `hexa init` installs read that
record: a session opens with it, a feature-sized prompt repeats it, and any
edit to project source, of any size, with no gate recorded is stopped until the
gate is written.

**Design comes before the decision; drift is checked after the docs.**
`hexa design brainstorm`, `draft`, `review` and `resolve` run the
[Elephant-Goldfish Model](https://github.com/google/elephant-goldfish-model):
an elephant drafts with the project's context, and each goldfish reviewer is
one tool-less completion that sees only the document and the source it names.
`hexa drift` reports where the docs and the code disagree. EGM is Google LLC's,
Apache-2.0, vendored at a pinned commit; see
[docs/ATTRIBUTIONS.md](docs/ATTRIBUTIONS.md).

---

## The workflow, verb by verb

Pick the path by the size of the change. Each step names the verb that does it.

**Set up, once per machine and once per project**

1. `hexa bootstrap` installs prerequisites, the inference server and config;
   `hexa doctor` checks the install, and `hexa self-update` keeps it current.
2. `hexa init` adds `.hexa/`, `CLAUDE.md`, hooks and skills to a project
   (`--scaffold` writes the floor too), or `hexa scaffold` builds a described
   project onto the floor.
3. `hexa config` names the inference providers and model tiers;
   `hexa bench agentic` measures which models pass the loop here.

**Orient, at the start of every session**

4. `hexa status` says where the work stands; `hexa go` prints the next step
   alone; `hexa finish` lists every open item with the command that closes it.
5. `hexa adr board` and `hexa agent list` say which decisions are built and
   who holds which paths; `hexa agent register` claims your task and paths.
6. `hexa graph build`, then `hexa graph context <path>` before an edit and
   `hexa graph consumers <path>` before a delete. `hexa memory search` finds
   the lessons that apply.

**A small change: one fix, one behaviour**

7. `hexa loop gate '<command>'` records the gate before the code.
8. `hexa do run` has a model make the edit, or you make it and
   `hexa do gate` commits it. Either way, nothing commits on a red gate.

**A feature: a new port, adapter or dependency**

9. `hexa design brainstorm`, `draft`, `review` and `resolve` stress-test the
   idea; `hexa design adr` turns the committed draft into a proposed ADR.
10. `hexa loop adr <ID>` records the decision the work is under.
11. `hexa spec draft <ADR>` writes scenarios from the ADR alone;
    `hexa spec check` requires an example and a negative case per decision.
12. A person runs `hexa spec accept <ADR>`. An agent other than the supervisor (`hexa supervise`) never does.
13. `hexa spec tests <ADR> --crate <dir>` writes sealed tests that fail first;
    `hexa spec red` records the red commit.
14. `hexa build` builds to the gate; `hexa plan` keeps the workplan for a
    larger change.

**Check it, then ship it**

15. `hexa harden <path> --gate '<command>'` hunts for bugs and fixes each
    under the gate; `hexa verify "<claim>"` checks one claim about the repo.
16. `hexa analyze . --grade A --exit-code` grades the architecture;
    `hexa gate coverage` shows which module the gate would not miss.
17. `hexa spec verify --ci`, `hexa adr gates` and `hexa drift --since <base>`
    check the specs, the decision gates and the docs.
18. `hexa loop stage done` writes the evidence into the ADR;
    `hexa pr open --send` opens the pull request; `hexa agent report` closes
    the task.

### Every verb

`hexa --help` lists them; `hexa <verb> --help` gives each one's flags.
Verbs that send anything to a forge print what they would send unless given
`--send`.

| Verb | What it does | Subcommands |
|---|---|---|
| `bootstrap` | Install prerequisites, the inference server, models and config | |
| `doctor` | Check the install: PATH, toolchain, inference, whether this binary is behind | |
| `self-update` | Install the newest published release | |
| `init` | Add `.hexa/`, `CLAUDE.md`, hooks and skills to a project | |
| `scaffold` | Build a described project onto the deterministic floor, gated on the build and the grade | |
| `config` | Inference providers and model tiers | `inference`, `model` |
| `refresh` | Rewrite the hexa-managed sections of `CLAUDE.md` in place | |
| `status` | The loop, what is in flight, and the next step | |
| `go` | The next step alone | |
| `finish` | Every open item and the command that closes it | |
| `hey` | Plain English in, the matching verb out, run on confirmation | |
| `loop` | Where the work stands: Design → Decide → Gate → Build → Harden | `show`, `line`, `adr`, `gate`, `stage`, `design`, `evidence`, `clear`, `resume`, `task` |
| `do` | One gated change: edit, run your command, commit only on exit 0 | `run`, `apply`, `gate`, `runs` |
| `build` | Cooperative build: diverge, red-team, synthesize, build to a gate | |
| `harden` | Adversarial pass: hunt for bugs, verify each, fix under a gate | |
| `verify` | Adversarially check a claim about the repo | |
| `analyze` | Grade the architecture: violations, cycles, dead exports | |
| `graph` | The code and docs knowledge graph | `build`, `query`, `path`, `explain`, `context`, `consumers`, `status` |
| `gate` | Check the gate itself | `coverage` |
| `design` | Design before the ADR, with the Elephant-Goldfish Model | `brainstorm`, `draft`, `review`, `resolve`, `adr` |
| `adr` | Decision records: list, search, accept, and check every citation and gate | `list`, `status`, `board`, `features`, `search`, `abandoned`, `gates`, `schema`, `specs`, `governing`, `doctor`, `accept`, `complete`, `supersede`, `reindex` |
| `spec` | The gate-first pipeline: draft, accept, seal, verify | `list`, `show`, `workplan`, `draft`, `tests`, `red`, `check`, `accept`, `seal`, `amend`, `verify` |
| `plan` | Workplans for a larger change | `create`, `execute`, `list`, `status`, `reconcile`, `schema`, `draft`, `drafts`, `lint`, `integrity`, `layers`, `ready`, `tests` |
| `drift` | Where the docs and the code disagree | |
| `docs` | Check the docs: freshness, terminology, module READMEs | `check`, `glossary`, `readmes`, `migrate-adr` |
| `api` | The API contract: OpenAPI from tagged driving ports | `spec`, `check`, `test`, `adapter`, `list` |
| `agent` | The task ledger: who holds which paths | `register`, `report`, `list`, `release` |
| `memory` | This project's lessons, gaps and decisions (`--global` for the shared store) | `store`, `get`, `search`, `list`, `delete` |
| `insight` | Follow-ups mentioned in recent transcripts and routed nowhere | `punch-list` |
| `gap` | The dead ends hexa knows, and the pull request that closes one | `list`, `add`, `pr` |
| `forge` | Record the repository's host and check its target | `add`, `status` |
| `issue` | File recorded `bug:` and `gap:` keys as issues | `file`, `sync` |
| `pr` | Open a pull request for the current, pushed branch | `open` |
| `bench` | Measure which models pass the agent loop here | `agentic` |
| `eval` | Score how well a model uses hexa, through `claude -p` (real runs cost money) | `run`, `report` |
| `spend` | Tokens and dollars, by source and model | |
| `skill` | The skills embedded in the binary | `list`, `sync`, `show` |
| `assets` | Templates, provider presets and schemas embedded in the binary | `list`, `sync` |
| `dev` | Development tools | `analyze`, `validate`, `test`, `ci`, `build-keys`, `worktree`, `init`, `refresh`, `new` |
| `hook` | The Claude Code hook handler, called from `.claude/settings.json` | `session-start`, `session-end`, `pre-edit`, `post-edit`, `pre-bash`, `route`, `pre-agent`, `subagent-start`, `subagent-stop`, `observe-pre`, `observe-post`, `observe-stop`, `stop` |

---

## Why hexagonal

Because its rules are mechanically checkable. "Good separation of concerns"
cannot be graded. This can:

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/diagrams/hexagon-dark.svg">
    <img src=".github/assets/diagrams/hexagon-light.svg" alt="Adapters import ports. Ports import domain. Only the composition root touches an adapter." width="460">
  </picture>
</p>

Every arrow points inward, and `hexa analyze` walks the AST to check it. The
rules are short enough to state and strict enough to fail:

| # | Rule |
|---|---|
| 1 | `domain/` imports only `domain/` |
| 2 | `ports/` imports `domain/` only |
| 3 | `usecases/` imports `domain/` + `ports/` only |
| 4 | adapters import `ports/`, never the domain directly; a primary (driving) adapter may also call `usecases/`, a secondary one may not |
| 5 | adapters never import other adapters |
| 6 | only a composition root — a crate's `lib.rs`, or a file declared one — imports an adapter |

Rule 4 is the one implementations break. An adapter that needs a domain type
gets it because the **port re-exports it**. Every adapter then has exactly one
edge into the core, and swapping a database means touching one file.

A file's layer comes from its folder (`domain/`, `ports/`, `usecases/`,
`adapters/primary|secondary/`), from a crate or package named for it
(`app-domain`), or from what the project declares in `.hexa/project.json →
analyze.layers` — so a codebase organised by crate or by feature is graded, not
skipped. Every import is checked, including imports between a workspace's own
packages. And the grade claims no more than it could see: it is capped at the
share of files that have a layer, and A+ needs all of them. The report names
each file with none.

**Why this beats a linter.** A style rule tells you a line is ugly. These tell
you a *dependency* is wrong, which is the thing that makes a codebase expensive
to change. Because it is a graph property rather than a matter of taste, a
number falls out of it. That number is what lets it be a gate instead of a
suggestion.

---

## Why Rust, Go and TypeScript

Because each has a compiler, and a compiler is a gate.

The agent loop edits a file, compiles it, reads the error, and edits again.
That loop is only as fast as the compiler and only as useful as what the
compiler catches. In a statically typed language a wrong shape fails in
seconds, at compile time, before any test runs. In a dynamic language the same
mistake waits for a test that may not exist, and the first gate the agent meets
is the one it wrote itself.

Static analysis needs the same property. `hexa analyze` walks the import graph.
That graph is only knowable when imports are explicit and resolvable at build
time. Duck typing and runtime module loading make the boundaries invisible to
any tool, which means the second gate cannot exist.

The cost is real and it is measured below. Strictness makes the gate stronger
and the task harder. Weaker models fail Rust and Go where they pass TypeScript.
That trade is the point. A gate a model cannot pass is doing its job.

---

## Evidence

Seven projects, every gate re-run independently from a clean build. The first
six each came from a single sentence:

| Project | Lang | Tests | Proves |
|---|---|---:|---|
| [`linkstore-svc`](examples/linkstore-svc) | Rust | 27 | Real I/O: HTTP, SQLite, a migration, 12 end-to-end tests against a live port |
| [`game-2048-ts`](examples/game-2048-ts) | TS | 88 | The gate was broken five ways and failed each time |
| [`url-shortener-rs`](examples/url-shortener-rs) | Rust | 39 | A+ on the architecture grade |
| [`game-life-rs`](examples/game-life-rs) | Rust | 36 | Pure logic, no I/O, from one sentence |
| [`ratelimiter-proof`](examples/ratelimiter-proof) | Rust | 18 | `hexa harden` found three bugs behind fourteen passing tests |
| [`game-ttt-go`](examples/game-ttt-go) | Go | ✓ | A perfect minimax player |
| [`habit-streak-rs`](examples/habit-streak-rs) | Rust | 78 | Built end to end through hexa: design, ADR, accepted spec, sealed tests each red first, then code |

**The tests were broken on purpose to prove they can fail.** Breaking the HTTP
status in `linkstore-svc` failed 4 tests. Breaking a domain rule failed 3 more.
Restoring returned 27 of 27. A passing test proves nothing until you have
watched it fail.

**The second gate held there.** With a live database and a live listener, the
shortcut is a use case reaching for the driver. It didn't:

```
src/usecases/  →  crate::domain, crate::ports, std::sync::Arc
```

**Adversarial review finds what tests miss.** `hexa harden` read a comment on the
rate limiter claiming `u128` cannot overflow on a product of two `u64`s.
`Duration::as_nanos` returns a `u128`. The product overflows, a cast truncates
it, and the result is a rate limiter that silently limits nothing. All 14 tests
passed. A spec would not have caught it either, because the intent was correct.
Only an adversary reading the code finds it.

**Repairing code it did not write.** Against a 1,685-file project, ten
single-token bugs injected into ten files: **10 of 10 repaired**, each restoring
the original line exactly, zero test files edited.

**Refactoring code it did not write.** A second project, not identified here,
so this trial is readable rather than re-runnable. It had 17 boundary
violations in a web client with no ports layer. hexa was given the rule and the
count, not the files. It found **17 of 17**, plus five more outside the target,
added a typed ports layer with the domain types re-exported through it, changed
no logic, edited no test, and kept all 177 tests green. It also wrote a
boundary test of its own, unprompted. The grade reached C rather than A. Four
points came from a detector that looks for port interfaces imported by name and
did not recognise the correct TypeScript pattern of importing the port's value.
Eighteen came from dead exports elsewhere in the project that the refactor did
not touch. The detector defect is recorded in
[`docs/analysis/2609120500-refactoring-trial.md`](docs/analysis/2609120500-refactoring-trial.md).

**Fixing itself.** On 2026-09-15 hexa's own run feed reported an 8% pass rate.
Every real run had passed; the feed was counting subagent hook events as failed
runs. The fix went through `hexa do run` against a test written first and shown
failing, and the release that carried it exposed a second bug: two tags pushed
together left the older one marked latest, so self-update would have downgraded
every machine. Both fixes gated, both recorded as ADRs, both shipped in
v26.9.12. The grade penalised the first fix for two dead exports and was right.
[`docs/analysis/2609151730-the-dashboard-lied-case-study.md`](docs/analysis/2609151730-the-dashboard-lied-case-study.md)
keeps the misses in.

Every number above has a command that checks it in
[`docs/EVIDENCE.md`](docs/EVIDENCE.md). Behaviour changes that need something
from an existing project are in [`docs/UPGRADING.md`](docs/UPGRADING.md).

---

## Built with hexa

<a href="https://github.com/gaberger/hexa"><img src=".github/assets/badges/built-with-hexa.svg" alt="built with hexa" height="20"></a>

| Project | What it is | Its gate |
|---|---|---|
| [Wardian](https://github.com/weave-registry/wardian) | Small apps, sealed, served from your own machine | `hexa analyze . --grade A` and `hexa adr gates` before every release |

Built something with hexa? Put the badge in your README. Copy
[`built-with-hexa.svg`](.github/assets/badges/built-with-hexa.svg) into your
repository and link it here:

```html
<a href="https://github.com/gaberger/hexa"><img src=".github/assets/built-with-hexa.svg" alt="built with hexa" height="20"></a>
```

The badge says how the project was made, not how it grades today. Keep
`hexa analyze .` in your CI so the grade stays a fact.

---

## Limits

**Localisation from a failing test.** Given a rule, hexa finds every file that
breaks it. Given only a failing test name, it found the right file **once in
ten**. The first is what the analyzer is for. The second is what a bug report
looks like, and it does not work yet.

**No verb for "refactor to a grade".** The refactoring trial was driven by
`hexa build` with the analyzer as its gate. That worked, and it is not a verb.
`hexa do` takes one file. A change that needs a new directory and edits across
six files has nothing shaped for it.

**What a static import cannot show.** Rule 1 — domain imports only domain —
used to be stricter than what was enforced: the analyzer checked layer-to-layer
edges, so an import that left the project entirely had no edge to violate and a
domain that pulled in a runtime still scored A+. `[[import_policy]]` in
`.hexa/ADR-rules.toml` closes that (ADR-2609211430): it reads the imports
tree-sitter parsed and states what the layer may know about, with the standard
library permitted and `deny` beating both it and `allow`. Its boundary is what
a static import declaration shows — an import is classified as inside the
project, standard library, or external, per language:

| | Inside the project | Standard library | External |
|---|---|---|---|
| Rust | `crate::`, `self::`, `super::`, the package's own name | `std`, `core`, `alloc` | any other first segment |
| TypeScript | relative paths, `tsconfig` path aliases | `node:` specifiers and bare Node built-ins | any other bare specifier, `import type` included |
| Go | paths under the module path in `go.mod` | first element contains no dot | everything else |

**What the grade trusts.** A composition root is exempt from the rules — that is
what lets it wire adapters — so whatever a crate root exports is not checked.
And an import that leaves the project is checked only where an
`[[import_policy]]` says what the layer may know: a use case that reads a file
through `std::fs` passes the boundary rules, and is caught only by a policy that
denies it.

An inline path counts too: `std::fs::read("x")` with no `use` line, a crate
named only in a signature or an attribute, `extern crate`, `require("x")` and
`import("x")` are all read (ADR-2609211600). So is a path written inside a
macro call — `println!("{:?}", std::fs::read("x"))` — a qualified path such as
`<sqlx::PgPool as Default>::default`, a TypeScript `import x = require("m")`,
and a backtick specifier with nothing interpolated into it (ADR-2609221430). A
module loaded by a name built at run time is reported as a warning rather than
skipped, since nothing can be judged about it, and so is a file inside the
layer that could not be read or parsed: the check says it did not look rather
than reporting the file clean.

What counts as external is read from every manifest in the workspace — each
`members` entry with its globs expanded and `exclude` honoured, and every
`target.<cfg>` dependency table — so a crate declared by a nested member is
external in that member's own code. A policy's `layer` matches whole path
segments, and files under a top-level `tests/`, `benches/` or `examples/`
directory are out of scope: a fixture that imports a database driver on purpose
is not a domain violation.

Three things remain unseen: code generated by a macro from an allowed crate,
reflection, and FFI.

**The code generation is a frontier model.** hexa contributes the deterministic
floor, the gates, the grade and the adversary. It does not do the writing. It
turns a capable model into a disciplined one. It does not replace it.

**Local models have a ceiling, and it depends on your language.** The same task,
per model, pass rate:

| Model | Rust | TS | Go |
|---|---|---|---|
| devstral-small-2:24b | 5/5 | 3/3 | 2/3 |
| gemma3:12b | 4/5 | 2/3 | 1/3 |
| qwen2.5-coder:14b | 0/5 | **2/3** | 0/3 |
| gpt-oss:20b | 0/5 | **1/3** | 0/3 |

TypeScript is forgiving. Rust and Go are strict, and weaker models fail both.
The top-of-the-leaderboard local model scored **last** on this grid, so
leaderboard rank does not predict performance in the agent loop. hexa runs each
candidate model in turn and commits the first whose edit passes the gate.
Measure your own with `hexa bench agentic`.

---

## Architecture

Seven crates, one binary, about 99k lines of Rust. hexa obeys its own rules:
**A+, 100 of 100 — zero boundary violations, zero cycles** — with all 233 of its
source files in a layer and every import between its crates checked, `super::`
and inline Rust paths included. A ratchet test fails on any new violation. It
excludes two paths, its embedded scaffold templates and its benchmark fixtures,
and declares those and its layers in `.hexa/project.json` like any other project
would. hexa's own rules file declares no `[[import_policy]]`, so its use cases'
direct file and process I/O is not graded. The map is in
[ARCHITECTURE.md](ARCHITECTURE.md). The decisions are in the append-only
[ADR ledger](docs/adrs/INDEX.md).

---

<p align="center">
  <sub>Operating rules: <a href="CLAUDE.md">CLAUDE.md</a> &middot; Every claim on
  this page has a command in <a href="docs/EVIDENCE.md">docs/EVIDENCE.md</a>.</sub>
</p>
