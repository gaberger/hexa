//! `hexa dev worktree remove <branch>`: remove one worktree and its branch,
//! and only when nothing would be lost. hexa-panel offers it as a button on a
//! worktree it reads as safe to remove.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(dir).output().expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A repository on `main` with one commit, and a worktree on `branch` beside it.
fn repo_with_worktree(branch: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "t@example.com"]);
    git(&repo, &["config", "user.name", "t"]);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    git(&repo, &["add", "a.txt"]);
    git(&repo, &["commit", "-q", "-m", "a"]);
    let wt = root.path().join("wt");
    git(&repo, &["worktree", "add", "-q", "-b", branch, wt.to_str().unwrap()]);
    (root, repo, wt)
}

fn remove(repo: &Path, branch: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["dev", "worktree", "remove", branch])
        .current_dir(repo)
        .env("HEXA_OUTPUT", "text")
        .output()
        .expect("hexa runs")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn has_branch(repo: &Path, branch: &str) -> bool {
    !git(repo, &["branch", "--list", branch]).is_empty()
}

#[test]
fn a_worktree_with_nothing_of_its_own_is_removed_with_its_branch() {
    let (_root, repo, wt) = repo_with_worktree("agent/done");
    let out = remove(&repo, "agent/done");
    assert!(out.status.success(), "{}", text(&out));
    assert!(!wt.exists(), "the worktree folder is gone");
    assert!(!has_branch(&repo, "agent/done"), "the branch is gone");
}

#[test]
fn a_worktree_with_uncommitted_files_is_refused_and_kept() {
    let (_root, repo, wt) = repo_with_worktree("agent/dirty");
    std::fs::write(wt.join("b.txt"), "unsaved\n").unwrap();
    let out = remove(&repo, "agent/dirty");
    assert!(!out.status.success(), "refused: {}", text(&out));
    assert!(text(&out).contains("uncommitted"), "it says why: {}", text(&out));
    assert!(wt.join("b.txt").exists() && has_branch(&repo, "agent/dirty"), "nothing was removed");
}

#[test]
fn a_branch_with_commits_not_on_main_is_refused_and_kept() {
    let (_root, repo, wt) = repo_with_worktree("agent/ahead");
    std::fs::write(wt.join("c.txt"), "c\n").unwrap();
    git(&wt, &["add", "c.txt"]);
    git(&wt, &["commit", "-q", "-m", "c"]);
    let out = remove(&repo, "agent/ahead");
    assert!(!out.status.success(), "refused: {}", text(&out));
    assert!(text(&out).contains("not on main"), "it says why: {}", text(&out));
    assert!(wt.exists() && has_branch(&repo, "agent/ahead"), "nothing was removed");
}

#[test]
fn main_and_unknown_branches_are_refused() {
    let (_root, repo, _wt) = repo_with_worktree("agent/x");
    for b in ["main", "no/such-branch"] {
        let out = remove(&repo, b);
        assert!(!out.status.success(), "{b} refused: {}", text(&out));
    }
    assert!(has_branch(&repo, "main"));
}

/// `--discard` drops a branch whose commits are not on main: a superseded
/// branch (an agent's or the supervisor's) has no other way out but a merge.
/// The copy on the remote main tracks goes too, or the next fetch brings it
/// back, and the output names the commit so it can be restored.
#[test]
fn discard_drops_a_branch_with_commits_not_on_main_here_and_on_the_remote() {
    let (root, repo, wt) = repo_with_worktree("supervise/x");
    let bare = root.path().join("remote.git");
    git(root.path(), &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()]);
    git(&repo, &["remote", "add", "github", bare.to_str().unwrap()]);
    git(&repo, &["push", "-q", "-u", "github", "main"]);
    std::fs::write(wt.join("c.txt"), "c\n").unwrap();
    git(&wt, &["add", "c.txt"]);
    git(&wt, &["commit", "-q", "-m", "c"]);
    let head = git(&wt, &["rev-parse", "--short", "HEAD"]);
    git(&wt, &["push", "-q", "github", "supervise/x"]);
    let out = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["dev", "worktree", "remove", "supervise/x", "--discard"])
        .current_dir(&repo)
        .env("HEXA_OUTPUT", "text")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    assert!(!wt.exists() && !has_branch(&repo, "supervise/x"), "gone here: {}", text(&out));
    assert!(git(&bare, &["branch", "--list", "supervise/x"]).is_empty(), "gone on the remote: {}", text(&out));
    assert!(text(&out).contains(&head), "it names the commit to restore: {}", text(&out));
}

/// `--discard` still never drops uncommitted files.
#[test]
fn discard_still_refuses_uncommitted_files() {
    let (_root, repo, wt) = repo_with_worktree("agent/dirty2");
    std::fs::write(wt.join("b.txt"), "unsaved\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["dev", "worktree", "remove", "agent/dirty2", "--discard"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(!out.status.success() && wt.join("b.txt").exists(), "{}", text(&out));
}
