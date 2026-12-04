//! Every `hexa adr` verb that lists ADRs takes `--release <V|open|unscheduled>`
//! and shows each ADR's release; `hexa adr accept --release <V>` schedules the
//! ADR as it is accepted; `hexa adr doctor` flags a `**Release:**` line it
//! cannot read; `hexa adr schema` names the field.
//!
//! Asked for on 2026-12-04: "can we wire hexa adr and all subcommands with a
//! release tag?" A release (ADR-2612031602) is the set of ADRs that name it;
//! until now only `hexa release` and `hexa adr features` knew it.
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

fn adr(n: u32) -> String {
    format!("ADR-{}", 2701080000 + n)
}

/// Four ADRs, all about a widget, all with a gate and a feature, in a repo
/// tagged v26.12.2: A in 26.12.3 (the open release), B in 26.12.4, C in none,
/// D with a `**Release:**` line that names no version. A and B are old
/// Proposed ADRs, so `adr status` has a finding for each.
fn repo() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    std::fs::create_dir_all(r.join("docs/adrs")).unwrap();
    std::fs::write(r.join(".gitignore"), ".test-home/\n").unwrap();
    let one = |n: u32, name: &str, status: &str, release: Option<&str>| {
        let id = adr(n);
        let rel = release.map(|v| format!("**Release:** {v}\n")).unwrap_or_default();
        std::fs::write(
            r.join(format!("docs/adrs/{id}-{}.md", name.to_lowercase())),
            format!(
                "# {id}: {name} widget\n\n**Status:** {status}\n**Date:** 2025-01-0{n}\n{rel}\n## Context\n\nThe widget.\n\n## Decision\n\n1. **The {name} widget holds (constraint).** Always.\n\n\
                 ## Features\n\n| Feature | What it does | Phase |\n|---|---|---|\n| {name} widget | It is a widget | |\n\n## Gate\n\n`true`\n"
            ),
        )
        .unwrap();
    };
    one(1, "Alpha", "Proposed", Some("26.12.3"));
    one(2, "Beta", "Proposed", Some("26.12.4"));
    one(3, "Gamma", "Accepted", None);
    one(4, "Delta", "Accepted", Some("soon"));
    git(r, &["init", "-q", "-b", "main"]);
    git(r, &["add", "-A"]);
    // Committed long ago: A and B are Proposed for more than 30 days.
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", "commit", "-qm", "init"])
        .current_dir(r)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_DATE", "2025-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2025-01-01T00:00:00Z")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    git(r, &["tag", "v26.12.2"]);
    d
}

/// The JSON object a verb printed, pretty or on one line, after any text.
fn json(out: &str) -> Value {
    let at = out.find("\n{").map(|i| i + 1).or_else(|| out.starts_with('{').then_some(0)).unwrap_or_else(|| panic!("no JSON: {out}"));
    serde_json::Deserializer::from_str(&out[at..]).into_iter::<Value>().next().unwrap().unwrap_or_else(|e| panic!("{e}: {out}"))
}

fn shows(out: &str, n: u32) -> bool {
    out.contains(&adr(n)) || out.contains(&(2701080000 + n).to_string())
}

#[test]
fn list_filters_by_release_and_shows_each_adrs_release() {
    let d = repo();
    let (code, out) = hexa(d.path(), &["adr", "list", "--release", "26.12.3"]);
    assert_eq!(code, 0, "{out}");
    assert!(shows(&out, 1) && !shows(&out, 2) && !shows(&out, 3), "{out}");
    assert!(out.contains("26.12.3"), "the release is shown: {out}");
    let (_, all) = hexa(d.path(), &["adr", "list"]);
    assert!(all.contains("26.12.4"), "unfiltered rows show their release too: {all}");
}

#[test]
fn open_names_the_open_release_and_unscheduled_names_none() {
    let d = repo();
    let (code, out) = hexa(d.path(), &["adr", "list", "--release", "open"]);
    assert_eq!(code, 0, "{out}");
    assert!(shows(&out, 1) && !shows(&out, 2), "open is 26.12.3, the lowest named above the tag: {out}");
    let (code, out) = hexa(d.path(), &["adr", "list", "--release", "unscheduled"]);
    assert_eq!(code, 0, "{out}");
    assert!(shows(&out, 3) && !shows(&out, 1) && !shows(&out, 2), "{out}");
}

#[test]
fn a_release_that_is_not_a_version_is_refused() {
    let d = repo();
    let (code, out) = hexa(d.path(), &["adr", "list", "--release", "someday"]);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("open") && out.contains("unscheduled"), "it says what it takes: {out}");
}

#[test]
fn search_filters_by_release() {
    let d = repo();
    let (code, out) = hexa(d.path(), &["adr", "search", "widget", "--release", "26.12.4"]);
    assert_eq!(code, 0, "{out}");
    assert!(shows(&out, 2) && !shows(&out, 1) && !shows(&out, 3), "{out}");
}

#[test]
fn board_filters_by_release_and_each_row_carries_it() {
    let d = repo();
    let (code, out) = hexa(d.path(), &["adr", "board", "--json", "--release", "26.12.3"]);
    assert_eq!(code, 0, "{out}");
    let v: Value = json(&out);
    let ids: Vec<&str> = v["adrs"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec![adr(1).as_str()], "{v}");
    assert_eq!(v["adrs"][0]["release"], "26.12.3", "{v}");
}

#[test]
fn features_filter_by_release() {
    let d = repo();
    let (code, out) = hexa(d.path(), &["adr", "features", "--json", "--release", "26.12.4"]);
    assert_eq!(code, 0, "{out}");
    let v: Value = json(&out);
    let adrs: Vec<&str> = v["features"].as_array().unwrap().iter().map(|f| f["adr"].as_str().unwrap()).collect();
    assert_eq!(adrs, vec![adr(2).as_str()], "{v}");
}

#[test]
fn status_filters_its_findings_by_release() {
    let d = repo();
    let (code, out) = hexa(d.path(), &["adr", "status", "--json", "--release", "26.12.3"]);
    assert_eq!(code, 0, "{out}");
    assert!(shows(&out, 1) && !shows(&out, 2), "{out}");
}

#[test]
fn gates_run_only_the_release() {
    let d = repo();
    let (code, out) = hexa(d.path(), &["adr", "gates", "--dry-run", "--release", "26.12.4"]);
    assert_eq!(code, 0, "{out}");
    assert!(shows(&out, 2) && !shows(&out, 1) && !shows(&out, 3), "{out}");
}

#[test]
fn abandoned_filters_by_release() {
    let d = repo();
    let (code, out) = hexa(d.path(), &["adr", "abandoned", "--release", "26.12.4"]);
    assert_eq!(code, 0, "{out}");
    assert!(!shows(&out, 1) && !shows(&out, 3), "{out}");
}

#[test]
fn accept_with_a_release_schedules_the_adr() {
    let d = repo();
    let (code, out) = hexa(d.path(), &["adr", "accept", &adr(2), "-r", "it is decided", "--by", "a reviewer", "--release", "26.12.3"]);
    assert_eq!(code, 0, "{out}");
    let text = std::fs::read_to_string(d.path().join("docs/adrs").join(format!("{}-beta.md", adr(2)))).unwrap();
    assert!(text.contains("**Status:** Accepted") && text.contains("**Release:** 26.12.3") && !text.contains("26.12.4"), "{text}");
}

#[test]
fn accept_with_a_shipped_release_is_refused_and_accepts_nothing() {
    let d = repo();
    let path = d.path().join("docs/adrs").join(format!("{}-beta.md", adr(2)));
    let before = std::fs::read_to_string(&path).unwrap();
    let (code, out) = hexa(d.path(), &["adr", "accept", &adr(2), "-r", "it is decided", "--by", "a reviewer", "--release", "26.12.1"]);
    assert_ne!(code, 0, "{out}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before, "{out}");
}

#[test]
fn doctor_flags_a_release_line_it_cannot_read() {
    let d = repo();
    let (_, out) = hexa(d.path(), &["adr", "doctor", "--json"]);
    let v: Value = json(&out);
    let hit = v["findings"].as_array().into_iter().flatten().any(|f| f.to_string().contains(&adr(4)) && f.to_string().to_lowercase().contains("release"));
    assert!(hit, "{out}");
    let clean = v["findings"].as_array().into_iter().flatten().any(|f| f.to_string().contains(&adr(1)) && f.to_string().to_lowercase().contains("release"));
    assert!(!clean, "a readable Release line is no finding: {out}");
}

#[test]
fn schema_names_the_release_field() {
    let d = repo();
    let (_, out) = hexa(d.path(), &["adr", "schema"]);
    assert!(out.contains("Release"), "{out}");
}
