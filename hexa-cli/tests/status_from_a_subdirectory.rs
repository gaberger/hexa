//! `hexa status` names the project root, whatever directory it runs in.
//!
//! On 2026-12-04 the factum session ran the hexa panel with its shell in
//! `crates/factum-conformance/src`. `hexa status --json` reported that
//! directory as the project, so the panel read `docs/adrs` under it, found no
//! ADR file, titled the ADR with its bare id, asked for an acceptance already
//! given, and its Open view said "No file for ADR-… in docs/adrs".

use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

fn status_in(dir: &Path, home: &Path) -> serde_json::Value {
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["status", "--json"])
        .current_dir(dir)
        .env("HOME", home)
        .env("HEXA_HOME", home.join(".hexa"))
        .env("HEXA_NO_CLAUDE_MODS", "1")
        .env("HEXA_SESSION_ID", "status-from-a-subdirectory")
        .env_remove("CLAUDE_PROJECT_DIR")
        .env_remove("HEXA_SESSION_PID")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("CLAUDE_SESSION_ID")
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    serde_json::from_str(&out).unwrap_or_else(|e| panic!("status --json is JSON ({e}): {out}"))
}

/// A hexa project in a git repository, with a nested source directory.
fn project() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap().join("proj");
    let home = std::fs::canonicalize(tmp.path()).unwrap().join("home");
    std::fs::create_dir_all(root.join(".hexa")).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(root.join(".hexa/project.json"), r#"{"name":"proj"}"#).unwrap();
    std::fs::create_dir_all(root.join("docs/adrs")).unwrap();
    std::fs::write(root.join("docs/adrs/ADR-2601010000-a.md"), "# ADR-2601010000: A\n\n**Status:** Accepted\n").unwrap();
    std::fs::create_dir_all(root.join("crates/conformance/src")).unwrap();
    std::fs::write(root.join("crates/conformance/src/lib.rs"), "\n").unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "init"]);
    (tmp, root, home)
}

#[test]
fn status_names_the_project_root_from_a_subdirectory() {
    let (_tmp, root, home) = project();
    let sub = root.join("crates/conformance/src");
    let s = status_in(&sub, &home);
    assert_eq!(s["project"], root.display().to_string(), "the project is the directory holding .hexa/, not the shell's: {s}");
    assert_eq!(s["hexa_dir"], true, "{s}");
}

#[test]
fn status_at_the_root_is_unchanged() {
    let (_tmp, root, home) = project();
    let s = status_in(&root, &home);
    assert_eq!(s["project"], root.display().to_string(), "{s}");
}

#[test]
fn a_directory_with_no_hexa_project_above_it_is_its_own_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = std::fs::canonicalize(tmp.path()).unwrap().join("plain/sub");
    let home = std::fs::canonicalize(tmp.path()).unwrap().join("home");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let s = status_in(&dir, &home);
    assert_eq!(s["project"], dir.display().to_string(), "nothing above to walk to: {s}");
    assert_eq!(s["hexa_dir"], false, "{s}");
}
