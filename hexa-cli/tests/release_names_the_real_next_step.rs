//! `hexa release status` names, for each open ADR, the step that moves it,
//! never one that changes nothing.
//!
//! On 2026-12-04 it said `hexa spec verify ADR-2612031602` while that ADR
//! lacked a test for S16 and its Built line: verify ran, printed "pending",
//! and changed neither. And for ADR-2612031730 (10 of 15 scenarios with no
//! test) it said the same. The person asked: "fix release status so it names
//! the real next step". The steps:
//! - pending scenarios in a Rust crate: `hexa spec tests <ADR> --crate <the
//!   crate its bound tests are in> --only <the pending ids>`, which writes
//!   them into a new file and leaves the sealed one alone;
//! - pending scenarios whose tests are not Rust (a Claude Code mod's .tsx):
//!   no command, since hexa cannot write them; the ids are named;
//! - every scenario bound, only "built" missing: `hexa spec verify <ADR>
//!   --built`, which writes the `**Built:**` line when every scenario passes,
//!   and writes nothing when one does not.
//!
//! Ids are assembled at run time: the citation checker scans source, and a
//! literal id here would claim a decision exists.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

fn hexa(dir: &Path, args: &[&str]) -> (i32, String) {
    let home = dir.join(".test-home");
    std::fs::create_dir_all(&home).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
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
        .expect("hexa runs");
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

fn rev(dir: &Path) -> String {
    let o = Command::new("git").args(["rev-parse", "--short", "HEAD"]).current_dir(dir).output().unwrap();
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn write(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn id() -> String {
    format!("ADR-{}", "2701070000")
}

fn adr_rel() -> String {
    format!("docs/adrs/{}-a-decision.md", id())
}

fn scenario(sid: &str, kind: &str, test: Option<&str>) -> String {
    let test = test.map(|t| format!(",\"test\":\"{t}\"")).unwrap_or_default();
    format!("{{\"id\":\"{sid}\",\"decision\":[\"§1\"],\"kind\":\"{kind}\",\"description\":\"d {sid}\",\"given\":\"g\",\"when\":\"w\",\"then\":\"t {sid}\"{test}}}")
}

/// A workspace with the crate `fx` under `crates/fx`, tagged v26.12.1, an ADR
/// in release 26.12.2, and its spec: S1 (example) and S2 (negative) bound to
/// tests in `test_file`, red at the commit that added them; S3 (property)
/// bound to `s3` when given. Accepted, sealed and committed.
fn repo(test_file: &str, s3: Option<&str>) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let id = id();
    write(r, ".gitignore", ".test-home/\ntarget/\n");
    write(r, "Cargo.toml", "[workspace]\nmembers = [\"crates/fx\"]\nresolver = \"2\"\n");
    write(r, "crates/fx/Cargo.toml", "[package]\nname = \"fx\"\nversion = \"0.0.0\"\nedition = \"2021\"\n");
    write(r, "crates/fx/src/lib.rs", "pub fn one() -> u32 { 0 }\n");
    write(r, &adr_rel(), &format!("# {id}: A decision\n\n**Status:** Accepted\n**Date:** 2027-01-07\n**Release:** 26.12.2\n\n## Context\n\nx\n\n## Decision\n\n1. **It holds.** Always.\n\n## Consequences\n\nx\n"));
    write(
        r,
        "crates/fx/tests/a_spec.rs",
        "#[test]\nfn one_is_one() { assert_eq!(fx::one(), 1); }\n\n#[test]\nfn one_is_not_zero() { assert_ne!(fx::one(), 0); }\n\n#[test]\nfn one_is_small() { assert!(fx::one() < 2 && fx::one() > 0); }\n",
    );
    if test_file.ends_with(".tsx") {
        write(r, test_file, "test('one', () => {})\n");
    }
    git(r, &["init", "-q", "-b", "main"]);
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "red: the tests, before the code"]);
    git(r, &["tag", "v26.12.1"]);
    let red = rev(r);
    write(r, "crates/fx/src/lib.rs", "pub fn one() -> u32 { 1 }\n");
    let t = |name: &str| format!("{test_file}::{name}");
    write(
        r,
        &format!("docs/specs/{id}.json"),
        &format!(
            "{{\"adr\":\"{id}\",\"feature\":\"f\",\"red\":\"{red}\",\"specs\":[{},{},{}]}}",
            scenario("S1", "example", Some(&t("one_is_one"))),
            scenario("S2", "negative", Some(&t("one_is_not_zero"))),
            scenario("S3", "property", s3.map(|n| t(n)).as_deref()),
        ),
    );
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "the code, and the spec"]);
    let (code, out) = hexa(r, &["spec", "accept", &id, "--by", "a reviewer"]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = hexa(r, &["spec", "seal", &id]);
    assert_eq!(code, 0, "{out}");
    git(r, &["commit", "-qam", "accepted and sealed"]);
    d
}

fn open_item(r: &Path) -> Value {
    let (code, out) = hexa(r, &["release", "status", "26.12.2", "--json"]);
    assert_eq!(code, 0, "{out}");
    let line = out.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or_else(|| panic!("no JSON: {out}"));
    let v: Value = serde_json::from_str(line).unwrap();
    v["open"].as_array().and_then(|a| a.first()).cloned().unwrap_or_else(|| panic!("nothing open: {v}"))
}

#[test]
fn pending_rust_scenarios_are_sent_to_spec_tests_for_just_those_in_their_crate() {
    let d = repo("crates/fx/tests/a_spec.rs", None);
    let o = open_item(d.path());
    assert_eq!(o["command"], format!("hexa spec tests {} --crate crates/fx --only S3", id()), "{o}");
    assert!(o["missing"].to_string().contains("1 of 3 scenarios have no test"), "{o}");
}

#[test]
fn pending_scenarios_hexa_cannot_write_get_no_command_and_are_named() {
    let d = repo("mods/m/tests/a.test.tsx", None);
    let o = open_item(d.path());
    assert_eq!(o["command"], "", "hexa writes no .tsx test: nothing to run: {o}");
    let missing = o["missing"].to_string();
    assert!(missing.contains("S3") && missing.contains("spec red"), "the scenarios and the way to bind them are named: {o}");
}

#[test]
fn only_built_missing_is_sent_to_verify_built_which_writes_the_built_line() {
    let d = repo("crates/fx/tests/a_spec.rs", Some("one_is_small"));
    let r = d.path();
    let o = open_item(r);
    assert_eq!(o["command"], format!("hexa spec verify {} --built", id()), "{o}");
    assert_eq!(o["missing"], serde_json::json!(["built 0 of 1"]), "{o}");

    let (code, out) = hexa(r, &["spec", "verify", &id(), "--built"]);
    assert_eq!(code, 0, "{out}");
    let text = std::fs::read_to_string(r.join(adr_rel())).unwrap();
    assert!(text.contains("**Built:**") && text.contains("3 passed"), "the line names its evidence:\n{text}");
    git(r, &["commit", "-qam", "built"]);
    let (code, out) = hexa(r, &["release", "check", "26.12.2"]);
    assert_eq!(code, 0, "nothing is left open:\n{out}");
}

#[test]
fn verify_built_writes_nothing_while_a_scenario_is_pending() {
    let d = repo("crates/fx/tests/a_spec.rs", None);
    let r = d.path();
    let before = std::fs::read_to_string(r.join(adr_rel())).unwrap();
    let (code, out) = hexa(r, &["spec", "verify", &id(), "--built"]);
    assert_ne!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(r.join(adr_rel())).unwrap(), before, "no Built line:\n{out}");
}

#[test]
fn verify_built_writes_nothing_when_a_test_fails() {
    let d = repo("crates/fx/tests/a_spec.rs", Some("one_is_small"));
    let r = d.path();
    write(r, "crates/fx/src/lib.rs", "pub fn one() -> u32 { 5 }\n");
    let before = std::fs::read_to_string(r.join(adr_rel())).unwrap();
    let (code, out) = hexa(r, &["spec", "verify", &id(), "--built"]);
    assert_ne!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(r.join(adr_rel())).unwrap(), before, "no Built line:\n{out}");
}
