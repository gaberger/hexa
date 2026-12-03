//! ADR-2612031602 §7, end to end: `hexa go` ranks the open release first,
//! and `hexa status` and `hexa finish` count it (S13, S14, S21). Written
//! before the code, from the accepted scenarios.

use std::path::Path;

/// An ADR as the fixture writes it: id, status, release, extra header lines.
type Adr<'a> = (&'a str, &'a str, Option<&'a str>, &'a str);
use std::process::Command;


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


/// The first suggested step `hexa go` prints: its first `→` line.
fn first_step(out: &str) -> String {
    out.lines().find(|l| l.trim_start().starts_with('→')).unwrap_or_else(|| panic!("no step: {out}")).to_string()
}

/// S13: With one open ADR in the open release, `hexa go` lists it first.
#[test]
fn s13_go_lists_the_open_release_item_first() {
    let t = repo(&[("ADR-1", "Completed", Some("26.12.2"), ""), ("ADR-2", "Accepted", Some("26.12.2"), ""), ("ADR-3", "Accepted", None, "")]);
    let (code, out) = hexa(t.path(), &["go"]);
    assert_eq!(code, 0, "{out}");
    let first = first_step(&out);
    assert!(first.contains("ADR-2") && first.contains("26.12.2"), "the open item, and its release, first: {out}");
}

/// S14: An ADR in a later release than the open one is not listed.
#[test]
fn s14_go_does_not_list_a_later_release() {
    let t = repo(&[("ADR-1", "Accepted", Some("26.12.2"), ""), ("ADR-9", "Accepted", Some("26.12.3"), "")]);
    let (code, out) = hexa(t.path(), &["go"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("ADR-1"), "{out}");
    assert!(!out.contains("ADR-9"), "a later release is not suggested: {out}");
}

/// S21: Whatever else is accepted and unbuilt, the step suggested first is
/// one of the open release's open items.
#[test]
fn s21_the_first_step_is_always_an_open_item_of_the_open_release() {
    let sets: [&[Adr]; 3] = [
        &[("ADR-1", "Accepted", Some("26.12.2"), ""), ("ADR-2", "Accepted", None, ""), ("ADR-3", "Accepted", Some("26.12.4"), "")],
        &[("ADR-1", "Completed", Some("26.12.2"), ""), ("ADR-2", "Proposed", Some("26.12.2"), ""), ("ADR-3", "Accepted", None, "")],
        &[("ADR-1", "Accepted", None, ""), ("ADR-2", "Accepted", None, ""), ("ADR-3", "Accepted", Some("26.12.3"), "")],
    ];
    let open_items = [vec!["ADR-1"], vec!["ADR-2"], vec!["ADR-3"]];
    for (set, want) in sets.iter().zip(open_items) {
        let t = repo(set);
        let (code, out) = hexa(t.path(), &["go"]);
        assert_eq!(code, 0, "{out}");
        let first = first_step(&out);
        assert!(want.iter().any(|w| first.contains(w)), "{set:?}: first step {first:?} is not one of {want:?}: {out}");
        for other in ["ADR-1", "ADR-2", "ADR-3"].iter().filter(|x| !want.contains(x)) {
            assert!(!first.contains(other), "{set:?}: {first}");
        }
    }
}

/// §7: `hexa status` and `hexa finish` say `<v>: <done>/<total> done`.
#[test]
fn status_and_finish_count_the_open_release() {
    let t = repo(&[("ADR-1", "Completed", Some("26.12.2"), ""), ("ADR-2", "Accepted", Some("26.12.2"), "")]);
    for verb in ["status", "finish"] {
        let (_, out) = hexa(t.path(), &[verb]);
        assert!(out.contains("26.12.2: 1/2 done"), "hexa {verb}: {out}");
    }
}
