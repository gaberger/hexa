//! The forge follows the remote the default branch tracks, as the supervisor
//! does. On 2026-12-03 this repository's main tracked `github` while an old
//! `origin` (git.local) remained: the supervisor pushed its branches to GitHub
//! but looked for its forge at git.local, could open no pull request, and its
//! branches piled up as work for the operator.

use std::path::Path;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git").args(args).current_dir(dir).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

fn forge_status(repo: &Path, home: &Path) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["forge", "status"])
        .current_dir(repo)
        .env("HOME", home)
        .env("HEXA_HOME", home.join(".hexa"))
        .env("HEXA_OUTPUT", "text")
        .env("NO_COLOR", "1")
        .env("GH_TOKEN", "")
        .output()
        .unwrap();
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// A repository whose main tracks `github`, with an old `origin` beside it,
/// and both hosts registered as forges.
fn two_remotes() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let repo = t.path().join("repo");
    let home = t.path().join("home");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(home.join(".hexa")).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["remote", "add", "origin", "https://git.local/gary/hexa.git"]);
    git(&repo, &["remote", "add", "github", "https://github.com/someone/hexa.git"]);
    git(&repo, &["config", "branch.main.remote", "github"]);
    git(&repo, &["config", "branch.main.merge", "refs/heads/main"]);
    std::fs::write(
        home.join(".hexa/forges.json"),
        r#"[{"host":"git.local","kind":"forgejo","token_env":"GITLOCAL_TOKEN"},{"host":"github.com","kind":"github"}]"#,
    )
    .unwrap();
    (t, repo, home)
}

#[test]
fn the_forge_is_the_tracked_remotes_not_origins() {
    let (_t, repo, home) = two_remotes();
    let out = forge_status(&repo, &home);
    let first = out.lines().find(|l| l.contains("forge")).unwrap_or("");
    assert!(first.contains("github"), "main tracks github, so the forge is GitHub's:\n{out}");
    assert!(!first.contains("git.local"), "not the stale origin's:\n{out}");
}

#[test]
fn with_no_tracked_remote_the_forge_is_origins() {
    let (_t, repo, home) = two_remotes();
    git(&repo, &["config", "--unset", "branch.main.remote"]);
    let out = forge_status(&repo, &home);
    let first = out.lines().find(|l| l.contains("forge")).unwrap_or("");
    assert!(first.contains("git.local"), "origin, as before:\n{out}");
}
