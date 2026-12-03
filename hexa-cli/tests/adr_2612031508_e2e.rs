//! ADR-2612031508 S06 and S07 end to end: the supervisor service, in a
//! throwaway workspace with a bare repository as its remote and a stub in
//! place of the model, writes and seals an accepted spec's tests on its own
//! branch, and pushes nothing when `hexa spec tests` refuses.
//!
//! Ids are assembled at run time: the citation checker scans source, and a
//! literal id here would claim a decision exists.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

fn id() -> String {
    format!("ADR-{}", 2701030000u64)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git").args(args).current_dir(dir).output().expect("git");
    assert!(
        o.status.success(),
        "git {args:?}: {}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    work: PathBuf,
    bare: PathBuf,
}

/// What the stub model answers to the test writer: tests that fail until
/// the decision is built, or tests that do not compile.
const RED: &str = "```rust\nmod part_1 {\n    /// S01\n    #[test]\n    fn s01_it_works() {\n        assert_eq!(fx::one(), 2, \"not built\");\n    }\n\n    /// S02\n    #[test]\n    fn s02_it_refuses() {\n        assert_eq!(fx::one(), 3, \"not built\");\n    }\n}\n```";
const BROKEN: &str = "```rust\nmod part_1 {\n    /// S01\n    #[test]\n    fn s01_it_works() {\n        fx::no_such_function();\n    }\n\n    /// S02\n    #[test]\n    fn s02_it_refuses() {\n        fx::no_such_function();\n    }\n}\n```";

impl Fx {
    /// A workspace with one crate, `fx`, and one accepted ADR whose spec is
    /// accepted and unsealed and whose gate is `cargo test -p fx`.
    fn new(answer: &str) -> Fx {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        std::fs::create_dir_all(root.join("home/.hexa")).unwrap();
        std::fs::write(root.join("answer.txt"), answer).unwrap();
        std::fs::write(
            root.join("stub.sh"),
            format!("#!/bin/sh\ncat >/dev/null\ncat '{}'\n", root.join("answer.txt").display()),
        )
        .unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(root.join("stub.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let bare = root.join("remote.git");
        git(&root, &["init", "-q", "--bare", "-b", "main", &bare.to_string_lossy()]);
        let work = root.join("work");
        git(&root, &["init", "-q", "-b", "main", &work.to_string_lossy()]);
        git(&work, &["config", "user.name", "person"]);
        git(&work, &["config", "user.email", "person@example.com"]);
        for d in ["docs/adrs", "docs/specs", "fx/src", ".hexa"] {
            std::fs::create_dir_all(work.join(d)).unwrap();
        }
        std::fs::write(work.join("Cargo.toml"), "[workspace]\nmembers = [\"fx\"]\nresolver = \"2\"\n").unwrap();
        std::fs::write(work.join("fx/Cargo.toml"), "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
        std::fs::write(work.join("fx/src/lib.rs"), "pub fn one() -> i32 {\n    1\n}\n").unwrap();
        std::fs::write(work.join(".gitignore"), "/target\n").unwrap();
        std::fs::write(work.join("founding-goals.md"), "# Goals\n").unwrap();
        let i = id();
        std::fs::write(
            work.join(format!("docs/adrs/{i}-decision.md")),
            format!(
                "---\nid: {i}\nstatus: accepted\ndate: 2027-01-03\n---\n# {i}: Decision\n\n**Status:** Accepted\n**Date:** 2027-01-03\n**Drivers:** gary, 2027-01-03: \"please build it\".\n\n## Decision\n\n1. **The thing.** `fx::one` returns two.\n\n## Gate\n\n`cargo test -p fx`\n"
            ),
        )
        .unwrap();
        std::fs::write(
            work.join(format!("docs/specs/{i}.json")),
            serde_json::to_string_pretty(&json!({
                "adr": i, "feature": "f", "description": "d",
                "specs": [
                    {"id": "S01", "decision": ["§1"], "kind": "example", "description": "it works", "given": "g", "when": "w", "then": "t"},
                    {"id": "S02", "decision": ["§1"], "kind": "negative", "description": "it refuses", "given": "g", "when": "w", "then": "t"},
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            work.join(".hexa/project.json"),
            serde_json::to_string_pretty(&json!({
                "supervise": {"mode": "dispatch", "budget_usd_per_day": 5.0, "open_pr": false, "max_gates_per_wake": 20},
                "gate": {"full": "cargo test"}
            }))
            .unwrap(),
        )
        .unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-qm", "seed"]);
        let fx = Fx { _tmp: tmp, root, work: work.clone(), bare: bare.clone() };
        let (ok, out) = fx.hexa(&["spec", "accept", &i, "--by", "person"]);
        assert!(ok, "spec accept: {out}");
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-qm", "accept the spec", "--allow-empty"]);
        git(&work, &["remote", "add", "origin", &bare.to_string_lossy()]);
        git(&work, &["push", "-q", "-u", "origin", "main"]);
        git(&work, &["remote", "set-head", "origin", "main"]);
        fx
    }

    fn hexa(&self, args: &[&str]) -> (bool, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(args)
            .current_dir(&self.work)
            .env("HOME", self.root.join("home"))
            .env("HEXA_HOME", self.root.join("home/.hexa"))
            .env("HEXA_SUPERVISE_STATE", self.root.join("state"))
            .env("HEXA_COMPLETION_COMMAND", self.root.join("stub.sh"))
            .env("CARGO_TARGET_DIR", self.root.join("target"))
            .env("NO_COLOR", "1")
            .env("GIT_AUTHOR_NAME", "person")
            .env("GIT_AUTHOR_EMAIL", "person@example.com")
            .env("GIT_COMMITTER_NAME", "person")
            .env("GIT_COMMITTER_EMAIL", "person@example.com")
            .env_remove("NOTIFY_SOCKET")
            .output()
            .expect("hexa runs");
        (
            o.status.success(),
            format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
        )
    }

    /// One supervisor pass; its JSON report.
    fn pass(&self) -> Value {
        let (_, out) = self.hexa(&["supervise", "run", "--json"]);
        let line = out.lines().rev().find(|l| l.starts_with('{')).unwrap_or_else(|| panic!("no JSON report:\n{out}"));
        serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"))
    }

    /// The supervisor's branch for the ADR on the remote, if pushed.
    fn remote_branch(&self) -> Option<String> {
        let b = format!("supervise/{}", id());
        let o = Command::new("git")
            .args(["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")])
            .current_dir(&self.bare)
            .output()
            .unwrap();
        o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    }

    fn show(&self, rev: &str, path: &str) -> String {
        git(&self.bare, &["show", &format!("{rev}:{path}")])
    }
}

/// S06: the supervisor runs `hexa spec tests <ADR> --crate <dir>` on its own
/// branch: the branch holds the tests, in the crate the gate names, and the
/// spec there records them sealed. Main is untouched.
#[test]
fn s06_the_supervisor_writes_and_seals_the_tests_on_its_own_branch() {
    let fx = Fx::new(RED);
    let main_before = git(&fx.bare, &["rev-parse", "main"]);
    let r = fx.pass();
    let key = format!("{}:seal", id());
    let head = fx.remote_branch().unwrap_or_else(|| panic!("no supervise branch was pushed: {r}"));
    let files = git(&fx.bare, &["ls-tree", "-r", "--name-only", &head]);
    assert!(
        files.lines().any(|f| f.starts_with("fx/tests/") && f.ends_with(".rs")),
        "the tests are in the crate the gate names: {files}\n{r}"
    );
    let spec: Value = serde_json::from_str(&fx.show(&head, &format!("docs/specs/{}.json", id()))).unwrap();
    let sealed = spec["sealed"].as_object().map_or(0, |m| m.len());
    assert!(sealed > 0, "the spec on the branch records the tests sealed: {spec}");
    assert_eq!(git(&fx.bare, &["rev-parse", "main"]), main_before, "main is untouched");
    assert!(
        r["acted"].as_array().is_some_and(|a| a.iter().any(|x| x["key"] == key && x["ok"] == true)),
        "the report says it acted: {r}"
    );
}

/// S07: when `hexa spec tests` refuses (here: tests that do not compile),
/// nothing is committed or pushed, and the pass reports a failed attempt.
#[test]
fn s07_a_refusal_from_spec_tests_pushes_nothing_and_is_a_failed_attempt() {
    let fx = Fx::new(BROKEN);
    let main_before = git(&fx.bare, &["rev-parse", "main"]);
    let r = fx.pass();
    let key = format!("{}:seal", id());
    assert_eq!(fx.remote_branch(), None, "nothing pushed: {r}");
    assert_eq!(git(&fx.bare, &["rev-parse", "main"]), main_before, "main is untouched");
    let act = r["acted"].as_array().and_then(|a| a.iter().find(|x| x["key"] == key).cloned());
    assert!(
        act.as_ref().is_some_and(|a| a["ok"] == false && a["detail"].as_str().is_some_and(|d| d.contains("spec tests"))),
        "a failed attempt that names hexa spec tests: {r}"
    );
}
