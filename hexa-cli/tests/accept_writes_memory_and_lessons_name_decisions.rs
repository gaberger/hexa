//! Memory knows the decisions (ADR-2609151930 §3 and §4).
//!
//! §3: `hexa adr accept <id>` stores `adr:<id>` = {title, decision, gate,
//! commit} in project memory. §4: `hexa memory store lesson:<topic>` takes
//! `--adr <id>` and records it in the value; a lesson without one is stored
//! with a warning, and an id that names no decision is refused.
//!
//! Ids are assembled at run time: the citation checker scans source, and a
//! literal id here would claim a decision exists.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    code: i32,
    out: String,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn adr_id() -> String {
    format!("ADR-{}", "2701020305")
}

struct Repo {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
}

impl Repo {
    /// One Proposed ADR with a decision and a gate, committed.
    fn new() -> Repo {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work");
        let home = tmp.path().join("home");
        std::fs::create_dir_all(dir.join("docs/adrs")).unwrap();
        std::fs::create_dir_all(dir.join(".hexa")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        git(&dir, &["init", "-q"]);
        std::fs::write(dir.join(".gitignore"), ".hexa/\n").unwrap();
        let a = adr_id();
        std::fs::write(
            dir.join(format!("docs/adrs/{a}-pages-split-evenly.md")),
            format!(
                "# {a}: Pages split evenly\n\n**Status:** Proposed\n**Date:** 2027-01-02\n\n## Context\n\nx\n\n## Decision\n\n1. **An even split adds no empty page.** DECISION-TEXT.\n\n## Consequences\n\nx\n\n## Gate\n\n`cargo test --test paging`\n"
            ),
        )
        .unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        Repo { _tmp: tmp, dir, home }
    }

    fn hexa(&self, args: &[&str]) -> Run {
        let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(args)
            .current_dir(&self.dir)
            .env("HOME", &self.home)
            // An acceptance records the person who accepts (ADR-2612011643 decision 4).
            .env("HEXA_PERSON", "Test Person")
            .env("HEXA_HOME", self.home.join(".hexa"))
            .env("HEXA_PROJECT_ROOT", &self.dir)
            .env("CLAUDE_PROJECT_DIR", &self.dir)
            .env_remove("HEXA_TASK")
            .env_remove("HEXA_INTERNAL")
            .env("NO_COLOR", "1")
            .output()
            .expect("run hexa");
        Run { code: o.status.code().unwrap_or(-1), out: format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)) }
    }

    /// The stored value under `key`, from `hexa memory list --json`.
    fn memory(&self, key: &str) -> Option<String> {
        let r = self.hexa(&["memory", "list", "--json"]);
        let v: serde_json::Value = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("memory list --json ({e}): {}", r.out));
        let rows = v.as_array().cloned().or_else(|| v["entries"].as_array().cloned()).unwrap_or_default();
        rows.iter().find(|e| e["key"] == key).and_then(|e| e["value"].as_str().map(str::to_string))
    }
}

/// Accepting writes `adr:<id>` with the title, the decision, the gate and the
/// commit it was accepted at.
#[test]
fn accepting_an_adr_writes_it_to_memory() {
    let r = Repo::new();
    let head = git(&r.dir, &["rev-parse", "--short", "HEAD"]);
    let out = r.hexa(&["adr", "accept", &adr_id(), "--rationale", "agreed"]);
    assert_eq!(out.code, 0, "{}", out.out);
    let key = format!("adr:{}", adr_id());
    let raw = r.memory(&key).unwrap_or_else(|| panic!("no {key} in memory after accept: {}", out.out));
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or_else(|e| panic!("{key} is not JSON ({e}): {raw}"));
    assert_eq!(v["title"], "Pages split evenly", "{v}");
    assert!(v["decision"].as_str().is_some_and(|d| d.contains("DECISION-TEXT")), "{v}");
    assert_eq!(v["gate"], "cargo test --test paging", "{v}");
    assert!(v["commit"].as_str().is_some_and(|c| !c.is_empty() && (c.starts_with(&head) || head.starts_with(c))), "{v} at {head}");
}

/// A lesson stored with `--adr` carries the decision's id in its value.
#[test]
fn a_lesson_names_its_decision() {
    let r = Repo::new();
    let out = r.hexa(&["memory", "store", "lesson:paging", "an even split adds no empty page", "--adr", &adr_id()]);
    assert_eq!(out.code, 0, "{}", out.out);
    let v = r.memory("lesson:paging").unwrap_or_else(|| panic!("not stored: {}", out.out));
    assert!(v.contains("an even split adds no empty page") && v.contains(&adr_id()), "{v}");
    assert!(!out.out.to_lowercase().contains("warning"), "no warning when the decision is named: {}", out.out);
}

/// A lesson without `--adr` is stored, with a warning that says how to name
/// its decision.
#[test]
fn a_lesson_without_a_decision_is_stored_with_a_warning() {
    let r = Repo::new();
    let out = r.hexa(&["memory", "store", "lesson:paging", "an even split adds no empty page"]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(r.memory("lesson:paging").is_some(), "stored: {}", out.out);
    assert!(out.out.contains("--adr"), "the warning says how to name its decision: {}", out.out);
}

/// An id that names no decision is refused and nothing is stored: a lesson
/// citing a decision that does not exist is a dangling citation.
#[test]
fn a_lesson_naming_no_decision_that_exists_is_refused() {
    let r = Repo::new();
    let missing = format!("ADR-{}", "2701020399");
    let out = r.hexa(&["memory", "store", "lesson:paging", "text", "--adr", &missing]);
    assert_ne!(out.code, 0, "{}", out.out);
    assert!(out.out.contains(&missing), "the refusal names the id: {}", out.out);
    assert!(r.memory("lesson:paging").is_none(), "nothing stored");
}
