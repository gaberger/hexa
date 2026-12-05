//! A test file committed red twice before it is sealed is anchored at its
//! seal, not at its first commit (gap verify-anchors-seal-at-first-red-commit).
//!
//! Reported from factum on 2026-12-04: a test file was committed red, edited
//! and committed red again, bound with `hexa spec red` at the second commit
//! and sealed. `hexa spec verify` then failed with "seal rewritten: history
//! anchors it at <the file at its first commit>", while `hexa spec amend`
//! said there was nothing to amend: no verb could clear it. The anchor is the
//! hash the spec first recorded when it was committed; a record rewritten
//! after that, with no amendment, still fails.
//!
//! Ids are assembled at run time: the citation checker scans source, and a
//! literal id here would claim a decision exists.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn hexa_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_hexa"))
}

struct Run {
    code: i32,
    out: String,
}

fn run(dir: &Path, args: &[&str]) -> Run {
    let home = dir.join(".test-home");
    std::fs::create_dir_all(&home).unwrap();
    let o = Command::new(hexa_bin())
        .args(args)
        .current_dir(dir)
        .env("HOME", &home)
        .env("HEXA_HOME", home.join(".hexa"))
        .env("CLAUDE_PROJECT_DIR", dir)
        .env("HEXA_NO_CLAUDE_MODS", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("HEXA_PERSON")
        .env_remove("HEXA_TASK")
        .env_remove("HEXA_INTERNAL")
        .env("NO_COLOR", "1")
        .output()
        .expect("run hexa");
    Run {
        code: o.status.code().unwrap_or(-1),
        out: format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn write(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn id() -> String {
    format!("ADR-{}", "2701060000")
}

fn spec_rel() -> String {
    format!("docs/specs/{}.json", id())
}

const V1: &str = "#[test]\nfn one_holds() { assert_eq!(fx::one(), 1); }\n";
const V2: &str = "#[test]\nfn one_holds() { assert_eq!(fx::one(), 1); }\n\n#[test]\nfn one_is_not_two() { assert_ne!(fx::one(), 0); }\n";

fn scenario(sid: &str, kind: &str, test: &str) -> String {
    format!("{{\"id\":\"{sid}\",\"decision\":[\"§1\"],\"kind\":\"{kind}\",\"description\":\"d {sid}\",\"given\":\"g\",\"when\":\"w\",\"then\":\"t {sid}\",\"test\":\"tests/a_spec.rs::{test}\"}}")
}

/// The test file committed red at two commits, then the code; the spec bound
/// at the second red commit, accepted, sealed and committed.
fn repo() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let id = id();
    write(r, ".gitignore", ".test-home/\ntarget/\n");
    write(r, "Cargo.toml", "[package]\nname = \"fx\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n");
    write(r, "src/lib.rs", "pub fn one() -> u32 { 0 }\n");
    write(
        r,
        &format!("docs/adrs/{id}-a-decision.md"),
        &format!("# {id}: A decision\n\n**Status:** Accepted\n**Date:** 2027-01-06\n\n## Context\n\nx\n\n## Decision\n\n1. **It holds.** Always.\n\n## Consequences\n\nx\n"),
    );
    write(r, "tests/a_spec.rs", V1);
    git(r, &["init", "-q", "-b", "main"]);
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "red: the test"]);
    write(r, "tests/a_spec.rs", V2);
    git(r, &["commit", "-qam", "red again: one more test, before the code"]);
    let red = git(r, &["rev-parse", "--short", "HEAD"]);
    write(r, "src/lib.rs", "pub fn one() -> u32 { 1 }\n");
    write(
        r,
        &spec_rel(),
        &format!(
            "{{\"adr\":\"{id}\",\"feature\":\"f\",\"red\":\"{red}\",\"specs\":[{},{}]}}",
            scenario("S1", "example", "one_holds"),
            scenario("S2", "negative", "one_is_not_two")
        ),
    );
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "the code, and the spec"]);
    let a = run(r, &["spec", "accept", &id, "--by", "a reviewer"]);
    assert_eq!(a.code, 0, "{}", a.out);
    let s = run(r, &["spec", "seal", &id]);
    assert_eq!(s.code, 0, "{}", s.out);
    git(r, &["commit", "-qam", "accepted and sealed"]);
    d
}

#[test]
fn a_file_committed_red_twice_is_anchored_at_its_seal() {
    let d = repo();
    let out = run(d.path(), &["spec", "verify", &id()]);
    assert_eq!(out.code, 0, "the seal holds: the file is as sealed, and nothing rewrote the record:\n{}", out.out);
    assert!(!out.out.contains("seal rewritten"), "{}", out.out);
}

#[test]
fn a_seal_record_rewritten_after_it_was_committed_still_fails() {
    let d = repo();
    let r = d.path();
    // The sealed test is edited, and the record overwritten to match, with no amendment.
    write(r, "tests/a_spec.rs", "#[test]\nfn one_holds() {}\n\n#[test]\nfn one_is_not_two() {}\n");
    let p = r.join(spec_rel());
    let mut spec: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    let now = {
        use std::io::Write;
        let mut c = Command::new("sha256sum").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
        c.stdin.take().unwrap().write_all(&std::fs::read(r.join("tests/a_spec.rs")).unwrap()).unwrap();
        String::from_utf8(c.wait_with_output().unwrap().stdout).unwrap().split_whitespace().next().unwrap().to_string()
    };
    spec["sealed"]["tests/a_spec.rs"] = Value::from(now);
    std::fs::write(&p, serde_json::to_string_pretty(&spec).unwrap()).unwrap();
    git(r, &["commit", "-qam", "quietly rewrite the sealed test and its record"]);
    let out = run(r, &["spec", "verify", &id()]);
    assert_ne!(out.code, 0, "a rewritten record is caught:\n{}", out.out);
    assert!(out.out.contains("seal rewritten"), "{}", out.out);
}

/// A file committed red twice, sealed, then amended through `hexa spec amend`:
/// the amendment continues the chain from the seal, not from the file's first
/// commit, so the seal holds. (Found on ADR-2612051106, 2026-12-05: its sealed
/// test was committed red twice and one amendment broke `spec verify`.)
#[test]
fn an_amendment_to_a_file_committed_red_twice_continues_from_its_seal() {
    let d = repo();
    let r = d.path();
    write(r, "tests/a_spec.rs", &format!("// reviewed: a comment only\n{V2}"));
    let shown = run(r, &["spec", "amend", &id(), "--reason", "a comment only"]);
    let confirm = shown
        .out
        .split("--confirm ")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .unwrap_or_else(|| panic!("the first call shows the hash to confirm:\n{}", shown.out))
        .to_string();
    let rec = run(r, &["spec", "amend", &id(), "--reason", "a comment only", "--confirm", &confirm]);
    assert_eq!(rec.code, 0, "the amendment is recorded:\n{}", rec.out);
    git(r, &["commit", "-qam", "amend the sealed test"]);
    let out = run(r, &["spec", "verify", &id()]);
    assert!(!out.out.contains("does not continue the chain"), "the amendment continues from the seal:\n{}", out.out);
    assert_eq!(out.code, 0, "the seal holds after a recorded amendment:\n{}", out.out);
}
