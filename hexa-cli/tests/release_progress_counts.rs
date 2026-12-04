//! ADR-2612041155 §8, scenarios S19 and S20, written from the accepted
//! scenarios: `hexa release status --json` gives each open ADR its counts
//! (scenarios, tested, built done of total) and the release the time of its
//! last tag, and keeps every field it gave before.
//!
//! Ids are assembled at run time: the citation checker scans source, and a
//! literal id here would claim a decision exists.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

fn hexa(dir: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir.join(".test-home"))
        .env("HEXA_HOME", dir.join(".test-home/.hexa"))
        .env("HEXA_NO_CLAUDE_MODS", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("NO_COLOR", "1")
        .output()
        .expect("hexa runs");
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).to_string())
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_COMMITTER_DATE", "2026-12-02T10:00:00Z")
        .env("GIT_AUTHOR_DATE", "2026-12-02T10:00:00Z")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// One open ADR in 26.12.3 with 15 scenarios, 5 of them with a test, and one
/// phase, unbuilt; the repo tagged v26.12.2 (an annotated tag, dated).
fn status() -> Value {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    let id = format!("ADR-{}", "2701090000");
    std::fs::create_dir_all(d.join("docs/adrs")).unwrap();
    std::fs::create_dir_all(d.join("docs/specs")).unwrap();
    std::fs::create_dir_all(d.join(".test-home/.hexa")).unwrap();
    std::fs::write(d.join(".gitignore"), ".test-home/\n").unwrap();
    std::fs::write(
        d.join(format!("docs/adrs/{id}-x.md")),
        format!("# {id}: X\n\n**Status:** Accepted\n**Date:** 2026-12-03\n**Release:** 26.12.3\n\n## Decision\n\n1. **X.** Y.\n"),
    )
    .unwrap();
    let specs: Vec<Value> = (1..=15)
        .map(|i| {
            let mut s = serde_json::json!({"id": format!("S{i:02}"), "decision": ["§1"], "kind": "example", "description": "d", "given": "g", "when": "w", "then": "t"});
            if i <= 5 {
                s["test"] = Value::from(format!("tests/x.rs::t{i}"));
            }
            s
        })
        .collect();
    std::fs::write(d.join(format!("docs/specs/{id}.json")), serde_json::to_string(&serde_json::json!({"adr": id, "feature": "f", "specs": specs})).unwrap()).unwrap();
    git(d, &["init", "-q", "-b", "main"]);
    git(d, &["add", "-A"]);
    git(d, &["commit", "-qm", "init"]);
    git(d, &["tag", "-a", "v26.12.2", "-m", "Release v26.12.2"]);
    let (code, out) = hexa(d, &["release", "status", "26.12.3", "--json"]);
    assert_eq!(code, 0, "{out}");
    let line = out.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or_else(|| panic!("no JSON: {out}"));
    serde_json::from_str(line).unwrap()
}

#[test]
fn s19_release_status_gives_each_open_adr_its_counts() {
    let v = status();
    let o = &v["open"][0];
    assert_eq!(o["progress"], serde_json::json!({"scenarios": 15, "tested": 5, "built_done": 0, "built_total": 1}), "{v}");
    let at = v["latest_tag_at"].as_str().unwrap_or_else(|| panic!("latest_tag_at: {v}"));
    assert!(at.starts_with("2026-12-02"), "the tag's own time: {v}");
}

#[test]
fn s20_every_field_release_status_gave_before_is_still_there() {
    let v = status();
    assert_eq!(v["version"], "26.12.3", "{v}");
    let o = &v["open"][0];
    for key in ["adr", "title", "missing", "command"] {
        assert!(o.get(key).is_some(), "open[].{key} is kept: {v}");
    }
    for key in ["done", "done_items", "deferred_items", "latest_tag", "next_version", "unscheduled_adrs", "unscheduled_workplans", "is_open"] {
        assert!(v.get(key).is_some(), "{key} is kept: {v}");
    }
}
