//! A scenario that holds before any code is written is bound as a guard, by a
//! person, with a reason (gap `guard-scenario-blocks-release`).
//!
//! `hexa spec red` binds a test only after watching it fail, so a scenario
//! whose behaviour already held (ADR-2612031602 S16: "a new ADR starts
//! unscheduled") could never be bound. It stayed pending, `hexa release
//! status` counted it as "no test", and `hexa release check` could never
//! pass: 26.12.2 could not ship. A guard is the honest record of that case:
//! the named test passes at HEAD, and a named person says why it was not
//! written first. It never replaces a red test: a test that fails is refused.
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
    format!("ADR-{}", "2701040000")
}

fn spec_rel() -> String {
    format!("docs/specs/{}.json", id())
}

/// `one_holds` was written first and failed; `two_holds` and `two_fails`
/// are written after the code: one passes, one does not.
const TESTS: &str = "#[test]\nfn one_holds() { assert_eq!(fx::one(), 1); }\n";
const TESTS_LATER: &str = "#[test]\nfn one_holds() { assert_eq!(fx::one(), 1); }\n\n#[test]\nfn two_holds() { assert_eq!(fx::two(), 2); }\n\n#[test]\nfn two_fails() { assert_eq!(fx::two(), 3); }\n";

fn scenario(sid: &str, kind: &str, test: Option<&str>) -> String {
    let test = test.map(|t| format!(",\"test\":\"tests/a_spec.rs::{t}\"")).unwrap_or_default();
    format!("{{\"id\":\"{sid}\",\"decision\":[\"§1\"],\"kind\":\"{kind}\",\"description\":\"d {sid}\",\"given\":\"g\",\"when\":\"w\",\"then\":\"t {sid}\"{test}}}")
}

/// A crate, an ADR, and an accepted, sealed spec: S1 bound red; S2, a
/// property that held before any code, pending. The later tests are committed.
fn repo() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let id = id();
    write(r, ".gitignore", ".test-home/\ntarget/\n");
    write(r, "Cargo.toml", "[package]\nname = \"fx\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n");
    write(r, "src/lib.rs", "pub fn one() -> u32 { 0 }\npub fn two() -> u32 { 2 }\n");
    write(
        r,
        &format!("docs/adrs/{id}-a-decision.md"),
        &format!("# {id}: A decision\n\n**Status:** Accepted\n**Date:** 2027-01-04\n\n## Context\n\nx\n\n## Decision\n\n1. **It holds.** Always.\n\n## Consequences\n\nx\n"),
    );
    write(r, "tests/a_spec.rs", TESTS);
    git(r, &["init", "-q", "-b", "main"]);
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "red: the test, before the code"]);
    let red = git(r, &["rev-parse", "--short", "HEAD"]);
    write(r, "src/lib.rs", "pub fn one() -> u32 { 1 }\npub fn two() -> u32 { 2 }\n");
    write(
        r,
        &spec_rel(),
        &format!("{{\"adr\":\"{id}\",\"feature\":\"f\",\"red\":\"{red}\",\"specs\":[{},{}]}}", scenario("S1", "example", Some("one_holds")), scenario("S2", "property", None)).replace("]}", &format!(",{}]}}", scenario("S3", "negative", Some("one_holds")))),
    );
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "the code, and the spec"]);
    let a = run(r, &["spec", "accept", &id, "--by", "a reviewer"]);
    assert_eq!(a.code, 0, "{}", a.out);
    let s = run(r, &["spec", "seal", &id]);
    assert_eq!(s.code, 0, "{}", s.out);
    git(r, &["commit", "-qam", "accepted and sealed"]);
    write(r, "tests/a_spec.rs", TESTS_LATER);
    git(r, &["commit", "-qam", "S2's test, written after the code it guards"]);
    d
}

fn spec_json(r: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(r.join(spec_rel())).unwrap()).unwrap()
}

fn s2(spec: &Value) -> &Value {
    spec["specs"].as_array().unwrap().iter().find(|s| s["id"] == "S2").unwrap()
}

#[test]
fn a_scenario_that_already_holds_is_bound_as_a_guard_by_a_person() {
    let d = repo();
    let r = d.path();
    let out = run(r, &["spec", "guard", &id(), "S2", "--test", "tests/a_spec.rs::two_holds", "--why", "it held before any code", "--by", "a reviewer"]);
    assert_eq!(out.code, 0, "{}", out.out);
    let spec = spec_json(r);
    assert_eq!(s2(&spec)["test"], "tests/a_spec.rs::two_holds", "bound:\n{spec:#}");
    let guards: Value = serde_json::from_str(&std::fs::read_to_string(r.join(format!("docs/specs/{}.guards.json", id()))).unwrap()).unwrap();
    assert_eq!(guards["S2"]["by"], "a reviewer", "who said so is recorded:\n{guards:#}");
    assert_eq!(guards["S2"]["why"], "it held before any code", "and why:\n{guards:#}");
    assert_eq!(guards["S2"]["test"], "tests/a_spec.rs::two_holds", "{guards:#}");
    assert!(s2(&spec).get("red").is_none(), "a guard claims no red commit:\n{spec:#}");
    let list = run(r, &["spec", "list", "--json"]);
    assert!(list.out.contains("\"acceptance\": \"holds\"") || list.out.contains("\"acceptance\":\"holds\""), "binding a guard keeps the acceptance:\n{}", list.out);
}

#[test]
fn a_guard_whose_test_fails_is_refused() {
    let d = repo();
    let r = d.path();
    let before = std::fs::read_to_string(r.join(spec_rel())).unwrap();
    let out = run(r, &["spec", "guard", &id(), "S2", "--test", "tests/a_spec.rs::two_fails", "--why", "it held before any code", "--by", "a reviewer"]);
    assert_ne!(out.code, 0, "a guard holds: a failing test is red work, bound with spec red:\n{}", out.out);
    assert!(out.out.contains("spec red"), "and the refusal names the way for a failing test:\n{}", out.out);
    assert_eq!(std::fs::read_to_string(r.join(spec_rel())).unwrap(), before, "nothing is recorded");
}

#[test]
fn a_guard_needs_a_person() {
    let d = repo();
    let r = d.path();
    let before = std::fs::read_to_string(r.join(spec_rel())).unwrap();
    let out = run(r, &["spec", "guard", &id(), "S2", "--test", "tests/a_spec.rs::two_holds", "--why", "it held before any code"]);
    assert_ne!(out.code, 0, "no --by, HEXA_PERSON or hexa.person: nobody vouches for it:\n{}", out.out);
    assert!(out.out.contains("hexa.person"), "{}", out.out);
    assert_eq!(std::fs::read_to_string(r.join(spec_rel())).unwrap(), before, "nothing is recorded");
}

#[test]
fn a_guard_needs_a_reason() {
    let d = repo();
    let r = d.path();
    let out = run(r, &["spec", "guard", &id(), "S2", "--test", "tests/a_spec.rs::two_holds", "--why", "  ", "--by", "a reviewer"]);
    assert_ne!(out.code, 0, "{}", out.out);
}

#[test]
fn a_scenario_already_tested_is_not_rebound_as_a_guard() {
    let d = repo();
    let r = d.path();
    let out = run(r, &["spec", "guard", &id(), "S1", "--test", "tests/a_spec.rs::two_holds", "--why", "x", "--by", "a reviewer"]);
    assert_ne!(out.code, 0, "S1 has its red test:\n{}", out.out);
}
