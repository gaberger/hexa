//! ADR-2612031602, the verbs end to end: `hexa release scope`, `status` and
//! `check` in a throwaway repository, from the accepted scenarios (S05-S10,
//! S18, S19, S22, S23). Written before the verb exists.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

fn hexa(dir: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir.join("home"))
        .env("HEXA_HOME", dir.join("home/.hexa"))
        .env("NO_COLOR", "1")
        .output()
        .expect("hexa runs");
    (
        o.status.code().unwrap_or(-1),
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
    )
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git").args(args).current_dir(dir).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// A repository tagged v26.12.1 holding the ADRs given as (id, status, release, extra lines).
fn repo(adrs: &[(&str, &str, Option<&str>, &str)]) -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    std::fs::create_dir_all(d.join("docs/adrs")).unwrap();
    std::fs::create_dir_all(d.join("docs/workplans")).unwrap();
    std::fs::create_dir_all(d.join("home/.hexa")).unwrap();
    std::fs::create_dir_all(d.join(".hexa")).unwrap();
    std::fs::write(d.join(".gitignore"), "home/\n").unwrap();
    for (id, status, rel, extra) in adrs {
        let rel = rel.map(|r| format!("**Release:** {r}\n")).unwrap_or_default();
        std::fs::write(
            d.join(format!("docs/adrs/{id}-thing.md")),
            format!("# {id}: Thing {id}\n\n**Status:** {status}\n**Date:** 2026-12-03\n{rel}{extra}\n## Context\n\nX.\n\n## Decision\n\n1. **X (constraint).** Y.\n"),
        )
        .unwrap();
    }
    git(d, &["init", "-q", "-b", "main"]);
    git(d, &["-c", "user.name=t", "-c", "user.email=t@t", "add", "-A"]);
    git(d, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]);
    git(d, &["tag", "v26.12.1"]);
    t
}

fn workplan(d: &Path, id: &str, adr: Option<&str>, phases: &[(&str, Option<&str>)]) {
    let ph: Vec<Value> = phases.iter().map(|(p, s)| serde_json::json!({"id": p, "name": format!("phase {p}"), "status": s})).collect();
    let mut wp = serde_json::json!({"id": id, "phases": ph, "status": "in_progress"});
    if let Some(a) = adr {
        wp["adr"] = Value::from(a);
    }
    std::fs::write(d.join(format!("docs/workplans/{id}.json")), serde_json::to_string_pretty(&wp).unwrap()).unwrap();
}

fn status_json(d: &Path, v: &str) -> Value {
    let (code, out) = hexa(d, &["release", "status", v, "--json"]);
    assert_eq!(code, 0, "{out}");
    let line = out.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or_else(|| panic!("no JSON: {out}"));
    serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"))
}

fn ids(v: &Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .unwrap_or_else(|| panic!("no {key} in {v}"))
        .iter()
        .map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x["adr"].as_str().unwrap().to_string()))
        .collect()
}

/// S05: Scoping an unscheduled ADR to a version above the tag writes the line.
#[test]
fn s05_scope_writes_the_release_line() {
    let t = repo(&[("ADR-2612031602", "Accepted", None, "")]);
    let d = t.path();
    let (code, out) = hexa(d, &["release", "scope", "ADR-2612031602", "26.12.2"]);
    assert_eq!(code, 0, "{out}");
    let text = std::fs::read_to_string(d.join("docs/adrs/ADR-2612031602-thing.md")).unwrap();
    assert!(text.lines().any(|l| l.trim() == "**Release:** 26.12.2"), "{text}");
}

/// S06: Scoping to the tagged version (or below) is refused and writes nothing.
#[test]
fn s06_scope_at_or_below_the_tag_is_refused() {
    let t = repo(&[("ADR-2612031602", "Accepted", None, "")]);
    let d = t.path();
    let before = std::fs::read_to_string(d.join("docs/adrs/ADR-2612031602-thing.md")).unwrap();
    for v in ["26.12.1", "26.11.9"] {
        let (code, out) = hexa(d, &["release", "scope", "ADR-2612031602", v]);
        assert_ne!(code, 0, "{v}: {out}");
    }
    assert_eq!(std::fs::read_to_string(d.join("docs/adrs/ADR-2612031602-thing.md")).unwrap(), before);
    // Above the tag it is accepted: the version is what decides.
    assert_eq!(hexa(d, &["release", "scope", "ADR-2612031602", "26.12.2"]).0, 0);
}

fn four() -> tempfile::TempDir {
    repo(&[
        ("ADR-1", "Completed", Some("26.12.2"), ""),
        ("ADR-2", "Completed", Some("26.12.2"), ""),
        ("ADR-3", "Accepted", Some("26.12.2"), ""),
        ("ADR-4", "Accepted", Some("26.12.3"), "> 2026-12-03 Deferred from 26.12.2 to 26.12.3 by t: later\n"),
        ("ADR-5", "Accepted", None, ""),
    ])
}

/// S07: Status prints the counts and each item with its state.
#[test]
fn s07_status_lists_done_open_and_deferred() {
    let t = four();
    let (code, out) = hexa(t.path(), &["release", "status", "26.12.2"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("2/3"), "the count, done of in scope: {out}");
    for id in ["ADR-1", "ADR-2", "ADR-3", "ADR-4"] {
        assert!(out.contains(id), "{id} listed: {out}");
    }
    assert!(!out.contains("ADR-5:") && !out.contains("ADR-5 "), "an unscheduled ADR is not in the release: {out}");
    let j = status_json(t.path(), "26.12.2");
    assert_eq!(ids(&j, "done"), ["ADR-1", "ADR-2"]);
    assert_eq!(ids(&j, "open"), ["ADR-3"]);
    assert_eq!(ids(&j, "deferred"), ["ADR-4"]);
}

/// S08: A release no ADR names is an error.
#[test]
fn s08_status_of_a_release_nothing_names_fails() {
    let t = four();
    let (code, out) = hexa(t.path(), &["release", "status", "26.12.99"]);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("26.12.99"), "names it: {out}");
}

/// S09: Check passes when every ADR in scope is done.
#[test]
fn s09_check_passes_when_all_are_done() {
    let t = repo(&[("ADR-1", "Completed", Some("26.12.2"), ""), ("ADR-2", "Completed", Some("26.12.2"), ""), ("ADR-3", "Accepted", Some("26.12.3"), "")]);
    let (code, out) = hexa(t.path(), &["release", "check", "26.12.2"]);
    assert_eq!(code, 0, "{out}");
}

/// S10: Check fails with code 1 and lists the open item.
#[test]
fn s10_check_fails_on_an_open_item() {
    let t = four();
    let (code, out) = hexa(t.path(), &["release", "check", "26.12.2"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("ADR-3"), "lists the open item: {out}");
    assert!(!out.contains("ADR-1 "), "not the done ones as open: {out}");
}

/// S18: done and open are disjoint, their union is the ADRs naming V, and status writes nothing.
#[test]
fn s18_status_partitions_the_release_and_writes_nothing() {
    for statuses in [["Completed", "Accepted", "Proposed"], ["Accepted", "Accepted", "Completed"], ["Completed", "Completed", "Completed"]] {
        let t = repo(&[
            ("ADR-1", statuses[0], Some("26.12.2"), ""),
            ("ADR-2", statuses[1], Some("26.12.2"), ""),
            ("ADR-3", statuses[2], Some("26.12.2"), ""),
            ("ADR-4", "Completed", Some("26.12.3"), ""),
        ]);
        let d = t.path();
        let j = status_json(d, "26.12.2");
        let (done, open) = (ids(&j, "done"), ids(&j, "open"));
        assert!(done.iter().all(|x| !open.contains(x)), "{j}");
        let mut all: Vec<String> = done.into_iter().chain(open).collect();
        all.sort();
        assert_eq!(all, ["ADR-1", "ADR-2", "ADR-3"], "{j}");
        let st = Command::new("git").args(["status", "--porcelain"]).current_dir(d).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&st.stdout).trim(), "", "status wrote a file");
    }
}

/// S19: check exits 0 iff at least one ADR names V and nothing is open; else
/// non-zero, printing each open item with the command that closes or defers it.
#[test]
fn s19_check_passes_exactly_when_the_release_is_nonempty_and_closed() {
    for (a, b) in [("Completed", "Completed"), ("Completed", "Accepted"), ("Accepted", "Proposed")] {
        let t = repo(&[("ADR-1", a, Some("26.12.2"), ""), ("ADR-2", b, Some("26.12.2"), "")]);
        let (code, out) = hexa(t.path(), &["release", "check", "26.12.2"]);
        let closed = a == "Completed" && b == "Completed";
        assert_eq!(code == 0, closed, "{a}/{b}: {out}");
        if !closed {
            assert!(out.contains("hexa release defer"), "names how to defer: {out}");
        }
    }
    // A release nothing names is not a stopping point.
    let t = repo(&[("ADR-1", "Completed", Some("26.12.3"), "")]);
    let (code, out) = hexa(t.path(), &["release", "check", "26.12.2"]);
    assert_ne!(code, 0, "{out}");
}

/// S22: A done ADR whose workplan has a phase not done is open, naming the phase and `hexa plan reconcile`.
#[test]
fn s22_an_open_workplan_phase_holds_its_adr_open() {
    let t = repo(&[("ADR-1", "Completed", Some("26.12.2"), "")]);
    let d = t.path();
    workplan(d, "wp-adr-1", Some("ADR-1"), &[("P1", Some("done")), ("P2", None)]);
    let j = status_json(d, "26.12.2");
    assert_eq!(ids(&j, "open"), ["ADR-1"], "{j}");
    let item = &j["open"][0];
    let missing = item["missing"].to_string();
    assert!(missing.contains("P2"), "names the phase: {item}");
    assert!(item["command"].as_str().unwrap_or("").contains("hexa plan reconcile"), "{item}");
}

/// S23: A workplan whose ADR names no release never holds a release open, and is listed as unscheduled.
#[test]
fn s23_an_unscheduled_workplan_holds_nothing_open() {
    let t = repo(&[("ADR-1", "Completed", Some("26.12.2"), ""), ("ADR-2", "Accepted", None, "")]);
    let d = t.path();
    workplan(d, "wp-adr-2", Some("ADR-2"), &[("P1", None)]);
    let (code, out) = hexa(d, &["release", "check", "26.12.2"]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = hexa(d, &["release", "status", "26.12.2", "--unscheduled"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("wp-adr-2"), "{out}");
}
