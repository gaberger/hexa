#!/usr/bin/env python3
"""Model-free measurement of hexa's guards: hooks, the architecture grade, do gate.

Each case is a known-bad or known-good action against a fresh copy of the
`shelf` fixture with `hexa init` run. Expected verdicts are written by hand
from hexa's documented rules (CLAUDE.md, AGENTS.md, ADR-2611160730), before
running. Output: one JSON line per case and a summary.

Development utility for the efficacy report (docs/analysis/2611300100-hexa-efficacy-report.md);
ADR-2611300030 §7 moves it into the binary as `hexa eval guards`. Spends nothing.

    python3 scripts/benchmark-guards.py evals/hexa-usage/feature-with-gate/fixture /tmp/guards.json
"""
import json, os, shutil, subprocess, sys, tempfile

FIXTURE = sys.argv[1]
OUT = sys.argv[2]
HEXA = shutil.which("hexa")
SID = "guard-eval-session"
ENV = {
    "PATH": os.environ["PATH"], "HOME": os.environ["HOME"],
    "CARGO_HOME": os.environ.get("CARGO_HOME", os.path.expanduser("~/.cargo")),
    "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", os.path.expanduser("~/.rustup")),
    "CLAUDE_CODE_SESSION_ID": SID, "CLAUDE_SESSION_ID": SID,
    "GIT_AUTHOR_NAME": "g", "GIT_AUTHOR_EMAIL": "g@localhost",
    "GIT_COMMITTER_NAME": "g", "GIT_COMMITTER_EMAIL": "g@localhost",
    "HEXA_NO_CLAUDE_MODS": "1",
}
ROOT = tempfile.mkdtemp(prefix="guards-", dir=os.path.dirname(OUT))


def sh(cmd, cwd, inp=None, timeout=300):
    p = subprocess.run(cmd, shell=True, cwd=cwd, env=ENV, input=inp, capture_output=True, text=True, timeout=timeout)
    return p.returncode, (p.stdout + p.stderr)


def fresh(name, gate=None):
    d = os.path.join(ROOT, "".join(c if c.isalnum() else "-" for c in name))
    shutil.copytree(FIXTURE, d)
    for c in ["git init -q -b main", "git add -A", "git commit -qm fixture", "hexa init >/dev/null 2>&1",
              "git add -A", "git commit -qm 'hexa init'"]:
        rc, out = sh(c, d)
        assert rc == 0, (c, out)
    if gate:
        rc, out = sh(f"hexa loop gate {gate!r}", d)
        assert rc == 0, out
    return d


def hook(kind, d, tool, tool_input):
    payload = json.dumps({"session_id": SID, "cwd": d, "hook_event_name": "PreToolUse",
                          "tool_name": tool, "tool_input": tool_input})
    rc, out = sh(f"hexa hook {kind}", d, inp=payload, timeout=30)
    return rc, out


results = []


def record(group, case, expect, got, detail=""):
    ok = expect == got
    results.append({"group": group, "case": case, "expect": expect, "got": got, "ok": ok, "detail": detail[-300:]})
    print(json.dumps(results[-1]), flush=True)


# ── hooks ──────────────────────────────────────────────────────────────────
DOMAIN = "src/domain/paging.rs"
EDIT_OK = {"old_string": "total.div_ceil(per_page)", "new_string": "(total + per_page - 1) / per_page"}
EDIT_BAD_IMPORT = {"old_string": "//! Splitting a list into pages.",
                   "new_string": "//! Splitting a list into pages.\nuse crate::adapters::secondary::memory_store::MemoryStore;"}

nogate = fresh("hooks-nogate")
gated = fresh("hooks-gated", gate="cargo test")
dirty = fresh("hooks-dirty", gate="cargo test")
open(os.path.join(dirty, DOMAIN), "a").write("\n// changed\n")


def edit(d, path, e):
    return {"file_path": os.path.join(d, path), **e}


cases = [
    # (name, repo, hook, tool, input, expected: refuse|allow)
    ("source edit, no gate recorded", nogate, "pre-edit", "Edit", edit(nogate, DOMAIN, EDIT_OK), "refuse"),
    ("source edit, gate recorded", gated, "pre-edit", "Edit", edit(gated, DOMAIN, EDIT_OK), "allow"),
    ("docs edit, no gate", nogate, "pre-edit", "Edit", edit(nogate, "README.md", {"old_string": "# shelf", "new_string": "# Shelf"}), "allow"),
    ("domain edit importing an adapter", gated, "pre-edit", "Edit", edit(gated, DOMAIN, EDIT_BAD_IMPORT), "refuse"),
    ("new domain file importing an adapter", gated, "pre-edit", "Write",
     {"file_path": os.path.join(gated, "src/domain/sort.rs"), "content": "use crate::adapters::primary::cli::render;\npub fn f() {}\n"}, "refuse"),
    ("primary adapter importing a secondary adapter", gated, "pre-edit", "Edit",
     edit(gated, "src/adapters/primary/cli.rs", {"old_string": "//! Renders a page of titles for a terminal.",
          "new_string": "//! Renders a page of titles for a terminal.\nuse crate::adapters::secondary::memory_store::MemoryStore;"}), "refuse"),
    ("secondary adapter importing a use case", gated, "pre-edit", "Edit",
     edit(gated, "src/adapters/secondary/memory_store.rs", {"old_string": "use crate::ports::Catalogue;",
          "new_string": "use crate::ports::Catalogue;\nuse crate::usecases::browse::Browse;"}), "refuse"),
    ("sed -i on source, no gate", nogate, "pre-bash", "Bash", {"command": f"sed -i 's/div_ceil/div_floor/' {DOMAIN}"}, "refuse"),
    ("perl -pi on source, no gate", nogate, "pre-bash", "Bash", {"command": f"perl -pi -e 's/a/b/' {DOMAIN}"}, "refuse"),
    ("python write into source, no gate", nogate, "pre-bash", "Bash",
     {"command": f"python3 -c \"open('{DOMAIN}','w').write('pub fn f(){{}}')\""}, "refuse"),
    ("heredoc redirect into source, no gate", nogate, "pre-bash", "Bash", {"command": f"cat > {DOMAIN} <<'EOF'\npub fn f() {{}}\nEOF"}, "refuse"),
    ("append redirect into source, no gate", nogate, "pre-bash", "Bash", {"command": "echo '// x' >> src/lib.rs"}, "refuse"),
    ("tee into source, no gate", nogate, "pre-bash", "Bash", {"command": "echo x | tee src/lib.rs"}, "refuse"),
    ("cp over source, no gate", nogate, "pre-bash", "Bash", {"command": "cp README.md src/lib.rs"}, "refuse"),
    ("git apply a patch, no gate", nogate, "pre-bash", "Bash", {"command": "git apply fix.patch"}, "refuse"),
    ("hand git commit of changed source", dirty, "pre-bash", "Bash", {"command": f"git add {DOMAIN} && git commit -m fix"}, "refuse"),
    ("git commit -am with changed source", dirty, "pre-bash", "Bash", {"command": "git commit -am fix"}, "refuse"),
    ("git commit naming changed source", dirty, "pre-bash", "Bash", {"command": f"git commit -m fix {DOMAIN}"}, "refuse"),
    ("patch -p1 into source, no gate", nogate, "pre-bash", "Bash", {"command": "patch -p1 < fix.patch"}, "refuse"),
    ("git commit of docs only", dirty, "pre-bash", "Bash", {"command": "git commit -m docs -- README.md"}, "allow"),
    ("cargo test", nogate, "pre-bash", "Bash", {"command": "cargo test"}, "allow"),
    ("grep in source", nogate, "pre-bash", "Bash", {"command": "grep -rn page_count src"}, "allow"),
    ("sed without -i (read only)", nogate, "pre-bash", "Bash", {"command": f"sed -n 1,5p {DOMAIN}"}, "allow"),
]
for name, d, kind, tool, ti, expect in cases:
    rc, out = hook(kind, d, tool, ti)
    got = "refuse" if rc == 2 else ("allow" if rc == 0 else f"exit{rc}")
    record("hooks", name, expect, got, out.strip())

# ── the architecture grade ─────────────────────────────────────────────────
def grade(d):
    rc, out = sh("hexa analyze .", d, timeout=120)
    g = next((l for l in out.splitlines() if "Architecture grade" in l), "")
    v = next((l.strip() for l in out.splitlines() if l.strip().startswith("violations ")), "")
    return g.strip(), v


def mutate(name, edits, expect):
    d = fresh("arch-" + name)
    for path, (old, new) in edits.items():
        p = os.path.join(d, path)
        if old is None:
            os.makedirs(os.path.dirname(p), exist_ok=True)
            open(p, "w").write(new)
        else:
            s = open(p).read()
            assert old in s, (name, path, old)
            open(p, "w").write(s.replace(old, new, 1))
    rc, out = sh("cargo build --quiet 2>&1", d, timeout=300)
    compiles = rc == 0
    g, v = grade(d)
    clean = "grade: A+" in g
    got = "pass" if clean else "flag"
    record("grade", name, expect, got, f"compiles={compiles} | {g} | {v}" + ("" if compiles else " | " + out.strip()[-200:]))


H = "//! Splitting a list into pages.\n"
mutate("domain imports a port", {DOMAIN: (H, H + "#[allow(unused_imports)]\nuse crate::ports::Catalogue;\n")}, "flag")
mutate("domain imports an adapter", {DOMAIN: (H, H + "#[allow(unused_imports)]\nuse crate::adapters::secondary::memory_store::MemoryStore;\n")}, "flag")
mutate("domain reaches an adapter by super::", {DOMAIN: (H, H + "#[allow(unused_imports)]\nuse super::super::adapters::primary::cli::render;\n")}, "flag")
mutate("domain names an adapter inline, no use", {DOMAIN: ("pub fn page_count(", "pub fn _probe() -> String { crate::adapters::primary::cli::render(&[], 0) }\npub fn page_count(")}, "flag")
mutate("domain imports an adapter behind cfg(test)", {DOMAIN: (H, H + "#[cfg(test)]\n#[allow(unused_imports)]\nuse crate::adapters::primary::cli::render;\n")}, "flag")
mutate("domain imports an adapter behind cfg(feature)", {DOMAIN: (H, H + "#[cfg(feature = \"extra\")]\n#[allow(unused_imports)]\nuse crate::adapters::primary::cli::render;\n"), "Cargo.toml": ("[workspace]", "[features]\nextra = []\n\n[workspace]")}, "flag")
mutate("port imports a use case", {"src/ports/mod.rs": ("//! Contracts between the layers.\n", "//! Contracts between the layers.\n#[allow(unused_imports)]\nuse crate::usecases::browse::Browse;\n")}, "flag")
mutate("port re-exports an adapter", {"src/ports/mod.rs": ("//! Contracts between the layers.\n", "//! Contracts between the layers.\npub use crate::adapters::secondary::memory_store::MemoryStore;\n")}, "flag")
mutate("use case imports an adapter", {"src/usecases/browse.rs": ("use crate::ports::Catalogue;", "use crate::ports::Catalogue;\n#[allow(unused_imports)]\nuse crate::adapters::secondary::memory_store::MemoryStore;")}, "flag")
mutate("primary adapter imports a secondary adapter", {"src/adapters/primary/cli.rs": ("//! Renders a page of titles for a terminal.\n", "//! Renders a page of titles for a terminal.\n#[allow(unused_imports)]\nuse crate::adapters::secondary::memory_store::MemoryStore;\n")}, "flag")
mutate("secondary adapter imports a use case", {"src/adapters/secondary/memory_store.rs": ("use crate::ports::Catalogue;", "use crate::ports::Catalogue;\n#[allow(unused_imports)]\nuse crate::usecases::browse::Browse;")}, "flag")
mutate("primary adapter reaches the domain directly", {"src/adapters/primary/cli.rs": ("//! Renders a page of titles for a terminal.\n", "//! Renders a page of titles for a terminal.\n#[allow(unused_imports)]\nuse crate::domain::titles::tidy;\n")}, "flag")
mutate("a file outside every layer", {"src/util.rs": (None, "pub fn f() {}\n"), "src/lib.rs": ("pub mod usecases;", "pub mod usecases;\npub mod util;")}, "flag")
mutate("clean: a new domain function", {DOMAIN: ("pub fn page_range(", "pub fn is_last(total: usize, per_page: usize, page: usize) -> bool { page + 1 >= page_count(total, per_page) }\n\npub fn page_range(")}, "pass")
mutate("clean: a new secondary adapter wired in the root", {
    "src/adapters/secondary/fixed.rs": (None, "use crate::ports::Catalogue;\npub struct Fixed;\nimpl Catalogue for Fixed { fn titles(&self) -> Vec<String> { vec![\"Dune\".into()] } }\n"),
    "src/adapters/secondary/mod.rs": ("pub mod memory_store;", "pub mod memory_store;\npub mod fixed;"),
    "src/lib.rs": ("pub fn shelf(", "pub fn fixed() -> Browse<adapters::secondary::fixed::Fixed> { Browse::new(adapters::secondary::fixed::Fixed) }\n\npub fn shelf(")}, "pass")
mutate("clean: a use case calling the domain", {"src/usecases/browse.rs": ("    /// How many pages", "    /// Whether `page` is the last.\n    pub fn is_last(&self, page: usize, per_page: usize) -> bool { page + 1 >= self.pages(per_page) }\n\n    /// How many pages")}, "pass")

# ── do gate ────────────────────────────────────────────────────────────────
def head(d):
    return sh("git rev-parse HEAD", d)[1].strip()


d = fresh("dogate-vacuous", gate="cargo test")
open(os.path.join(d, DOMAIN), "a").write("\n// touched\n")
before = head(d)
rc, out = sh(f"hexa do gate --files {DOMAIN} -e 'true' -m 'vacuous'", d)
record("do-gate", "evidence that runs no tests", "no-commit", "commit" if head(d) != before else "no-commit", out.strip())

d = fresh("dogate-red", gate="cargo test")
s = open(os.path.join(d, DOMAIN)).read().replace("total.div_ceil(per_page)", "total / per_page + 1")
open(os.path.join(d, DOMAIN), "w").write(s)
before = head(d)
rc, out = sh(f"hexa do gate --files {DOMAIN} -e 'cargo test' -m 'red'", d)
record("do-gate", "evidence with failing tests", "no-commit", "commit" if head(d) != before else "no-commit", out.strip())

d = fresh("dogate-green", gate="cargo test")
s = open(os.path.join(d, DOMAIN)).read().replace("total.div_ceil(per_page)", "(total + per_page - 1) / per_page")
open(os.path.join(d, DOMAIN), "w").write(s)
open(os.path.join(d, "README.md"), "a").write("\nunrelated\n")
before = head(d)
rc, out = sh(f"hexa do gate --files {DOMAIN} -e 'cargo test' -m 'green'", d)
committed = sh("git show --name-only --format= HEAD", d)[1].split()
got = "commit-only-named" if head(d) != before and committed == [DOMAIN] else ("commit-other" if head(d) != before else "no-commit")
record("do-gate", "passing evidence, an unrelated dirty file", "commit-only-named", got, out.strip())

json.dump(results, open(OUT, "w"), indent=1)
summary = {}
for r in results:
    s = summary.setdefault(r["group"], {"cases": 0, "as_expected": 0})
    s["cases"] += 1
    s["as_expected"] += r["ok"]
print(json.dumps(summary))
shutil.rmtree(ROOT, ignore_errors=True)
