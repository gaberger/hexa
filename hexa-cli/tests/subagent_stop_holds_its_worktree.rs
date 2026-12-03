//! A subagent does not stop with its worktree's work open (ADR-2611161800 §5,
//! slice 5): SubagentStop holds a subagent to its worktree as the Stop hook
//! holds a session. Uncommitted changes in the worktree, or a branch with
//! commits on no base that was never pushed, send the subagent back, three
//! times in a row at most. A branch pushed as it stands waits on its pull
//! request and is said, not blocked on. The task is closed only when the
//! stop goes through.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Run {
    out: String,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

struct Repo {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
    wt: PathBuf,
}

impl Repo {
    /// main, pushed to a bare origin, and one worktree on `feat` at main.
    fn new() -> Repo {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        git(&root, &["init", "-q", "--bare", "origin.git"]);
        git(&root, &["clone", "-q", "origin.git", "work"]);
        let dir = root.join("work");
        git(&dir, &["checkout", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        std::fs::write(dir.join(".gitignore"), ".hexa/\n").unwrap();
        std::fs::create_dir_all(dir.join(".hexa")).unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        git(&dir, &["push", "-q", "-u", "origin", "main"]);
        let wt = root.join("wt");
        git(&dir, &["worktree", "add", "-q", "-b", "feat", wt.to_str().unwrap(), "main"]);
        Repo { _tmp: tmp, dir, home, wt }
    }

    fn hexa(&self, args: &[&str], stdin: Option<&str>) -> Run {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
        c.args(args)
            .current_dir(&self.dir)
            .env("HOME", &self.home)
            .env("HEXA_HOME", self.home.join(".hexa"))
            .env("CLAUDE_PROJECT_DIR", &self.dir)
            .env_remove("HEXA_SESSION_PID")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("CLAUDE_SESSION_ID")
            .env_remove("HEXA_TASK")
            .env_remove("HEXA_INTERNAL")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@x")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@x")
            .env("NO_COLOR", "1")
            .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().expect("run hexa");
        if let Some(s) = stdin {
            child.stdin.take().unwrap().write_all(s.as_bytes()).unwrap();
        }
        let o = child.wait_with_output().unwrap();
        Run { out: format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)) }
    }

    /// A task owned by `owner`, working in the worktree, with a passing gate.
    fn register(&self, owner: &str) {
        let r = self.hexa(
            &["agent", "register", "--task", "sub", "--lease", "a.txt", "--owner", owner, "--worktree", self.wt.to_str().unwrap(), "--gate", "true"],
            None,
        );
        assert!(r.out.contains("sub") || !r.out.contains("error"), "registered: {}", r.out);
    }

    fn stop(&self, agent_id: &str, cwd: Option<&Path>) -> Run {
        let mut v = serde_json::json!({ "hook_event_name": "SubagentStop", "agent_id": agent_id, "agent_type": "general-purpose", "stop_hook_active": false });
        if let Some(c) = cwd {
            v["cwd"] = serde_json::json!(c);
        }
        self.hexa(&["hook", "subagent-stop"], Some(&v.to_string()))
    }

    fn task_status(&self) -> String {
        let r = self.hexa(&["agent", "list", "--json"], None);
        let v: serde_json::Value = serde_json::from_str(&r.out).unwrap_or_else(|e| panic!("agent list --json ({e}): {}", r.out));
        v["tasks"][0]["status"].as_str().unwrap_or("").to_string()
    }
}

fn blocked(r: &Run) -> bool {
    r.out.contains("\"decision\":\"block\"")
}

/// Uncommitted work in its worktree sends the subagent back three times,
/// naming the file; the fourth stop goes through, says what is open, and
/// only then is the task closed.
#[test]
fn uncommitted_work_in_the_worktree_sends_the_subagent_back_three_times_at_most() {
    let r = Repo::new();
    r.register("sub-1");
    std::fs::write(r.wt.join("a.txt"), "changed\n").unwrap();
    for n in 1..=3 {
        let s = r.stop("sub-1", None);
        assert!(blocked(&s), "stop {n} is sent back: {}", s.out);
        assert!(s.out.contains("a.txt"), "with the file in the reason: {}", s.out);
        assert_ne!(r.task_status(), "done", "a sent-back subagent's task stays open");
    }
    let fourth = r.stop("sub-1", None);
    assert!(!blocked(&fourth), "the fourth stop goes through: {}", fourth.out);
    assert!(fourth.out.contains("a.txt"), "and still says what is open: {}", fourth.out);
    assert_eq!(r.task_status(), "done", "the stop that goes through closes the task by its gate");
}

/// A branch with a commit on no base, never pushed, is open work too.
#[test]
fn an_unlanded_branch_never_pushed_sends_the_subagent_back() {
    let r = Repo::new();
    r.register("sub-2");
    std::fs::write(r.wt.join("b.txt"), "new\n").unwrap();
    git(&r.wt, &["add", "b.txt"]);
    git(&r.wt, &["commit", "-q", "-m", "work"]);
    let s = r.stop("sub-2", None);
    assert!(blocked(&s), "{}", s.out);
    assert!(s.out.contains("feat"), "the branch is named: {}", s.out);
}

/// A branch pushed as it stands waits on its pull request: said, not
/// blocked on, and the task closes.
#[test]
fn a_clean_branch_pushed_as_it_stands_lets_the_subagent_stop() {
    let r = Repo::new();
    r.register("sub-3");
    std::fs::write(r.wt.join("b.txt"), "new\n").unwrap();
    git(&r.wt, &["add", "b.txt"]);
    git(&r.wt, &["commit", "-q", "-m", "work"]);
    git(&r.wt, &["push", "-q", "-u", "origin", "feat"]);
    let s = r.stop("sub-3", None);
    assert!(!blocked(&s), "{}", s.out);
    assert!(s.out.contains("origin/feat"), "the pull request it waits on is said: {}", s.out);
    assert_eq!(r.task_status(), "done");
}

/// With no task naming it, the worktree is the one the payload's `cwd` is in.
#[test]
fn the_payload_cwd_names_the_worktree_when_no_task_does() {
    let r = Repo::new();
    std::fs::write(r.wt.join("a.txt"), "changed\n").unwrap();
    let s = r.stop("sub-4", Some(&r.wt));
    assert!(blocked(&s), "{}", s.out);
    assert!(s.out.contains("a.txt"), "{}", s.out);
}

/// A subagent working in the main checkout is not held by this hook: the
/// session's own Stop hook holds that tree.
#[test]
fn a_subagent_in_the_main_checkout_is_not_held_here() {
    let r = Repo::new();
    std::fs::write(r.dir.join("a.txt"), "changed\n").unwrap();
    let s = r.stop("sub-5", Some(&r.dir));
    assert!(!blocked(&s), "{}", s.out);
}
