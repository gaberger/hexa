//! A release is any MAJOR.MINOR.PATCH, not only hexa's own YY.M.N: a project
//! at 0.x builds toward 0.2.0 (factum, 2026-12-04, "hexa release scope only
//! takes YY.M.N"). It always did parse; the help said otherwise.
//!
//! Ids are assembled at run time: the citation checker scans source.

use std::path::Path;
use std::process::Command;

fn hexa(dir: &Path, args: &[&str]) -> (i32, String) {
    let home = dir.join(".test-home");
    std::fs::create_dir_all(&home).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(args)
        .current_dir(dir)
        .env("HOME", &home)
        .env("HEXA_HOME", home.join(".hexa"))
        .env("HEXA_NO_CLAUDE_MODS", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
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

#[test]
fn a_zero_major_project_scopes_and_shows_its_release() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    let id = format!("ADR-{}", "2701010000");
    std::fs::create_dir_all(d.join("docs/adrs")).unwrap();
    std::fs::write(d.join(".gitignore"), ".test-home/\n").unwrap();
    std::fs::write(d.join(format!("docs/adrs/{id}-x.md")), format!("# {id}: X\n\n**Status:** Accepted\n**Date:** 2026-12-01\n\n## Decision\n\n1. **X.** Y.\n")).unwrap();
    git(d, &["init", "-q", "-b", "main"]);
    git(d, &["add", "-A"]);
    git(d, &["commit", "-qm", "i"]);
    git(d, &["tag", "v0.1.0"]);
    let (code, out) = hexa(d, &["release", "scope", &id, "0.2.0"]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = hexa(d, &["release", "status", "--json"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("\"version\":\"0.2.0\"") && out.contains("\"is_open\":true"), "{out}");
}

#[test]
fn the_help_says_a_release_is_any_major_minor_patch() {
    let t = tempfile::tempdir().unwrap();
    for args in [&["release", "scope", "--help"][..], &["adr", "list", "--help"][..]] {
        let (_, out) = hexa(t.path(), args);
        assert!(!out.contains("YY.M.N"), "{args:?} says only YY.M.N: {out}");
        assert!(out.contains("0.2.0"), "{args:?} gives a semver example: {out}");
    }
}
