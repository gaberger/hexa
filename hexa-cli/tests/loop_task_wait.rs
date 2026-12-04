//! A loop task can wait on something outside the session, and the Stop hook
//! goes quiet on an open set it has already let through (gap
//! `stop-hook-repeats-waiting-work`).
//!
//! On 2026-12-04, in the datum session, a task waiting on a pull request in
//! the merge queue was "open", so `hexa hook stop` blocked every turn, three
//! times, let the stop through, forgot it had, and blocked three times more.
//! The agent answered each block with the same status, into the chat. The
//! owner: "all hexa workflow status should be on the hexa panel, any chat
//! between me and the agent should be clear and concise".

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SESSION: &str = "loop-task-wait-session";

fn hexa_in(dir: &Path, home: &Path, args: &[&str], stdin: Option<&str>) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
    c.args(args)
        .current_dir(dir)
        .env("HOME", home)
        .env("HEXA_HOME", home.join(".hexa"))
        .env("CLAUDE_PROJECT_DIR", dir)
        .env("HEXA_SESSION_ID", SESSION)
        .env("HEXA_NO_CLAUDE_MODS", "1")
        .env_remove("HEXA_SESSION_PID")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("CLAUDE_SESSION_ID")
        .env_remove("HEXA_TASK")
        .env_remove("HEXA_INTERNAL")
        .env("NO_COLOR", "1")
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().expect("run hexa");
    if let Some(s) = stdin {
        use std::io::Write;
        child.stdin.take().unwrap().write_all(s.as_bytes()).unwrap();
    }
    let o = child.wait_with_output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// A clone on main, pushed, with a bare origin beside it: nothing is open but the loop.
struct Repo {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
}

impl Repo {
    fn new() -> Repo {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let home = root.join("home");
        std::fs::create_dir_all(&home).unwrap();
        git(&root, &["init", "-q", "--bare", "origin.git"]);
        git(&root, &["clone", "-q", "origin.git", "work"]);
        let dir = root.join("work");
        git(&dir, &["checkout", "-q", "-b", "main"]);
        std::fs::write(dir.join(".gitignore"), ".hexa/\n").unwrap();
        std::fs::create_dir_all(dir.join(".hexa")).unwrap();
        std::fs::create_dir_all(dir.join("docs/adrs")).unwrap();
        std::fs::write(
            dir.join("docs/adrs/ADR-2601010000-a-decision.md"),
            "# ADR-2601010000: A decision\n\n**Status:** Accepted\n**Date:** 2026-01-01\n",
        )
        .unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        git(&dir, &["push", "-q", "-u", "origin", "main"]);
        Repo { _tmp: tmp, dir, home }
    }

    fn hexa(&self, args: &[&str]) -> String {
        hexa_in(&self.dir, &self.home, args, None)
    }

    fn stop(&self) -> String {
        let stop = serde_json::json!({ "session_id": SESSION, "stop_hook_active": false, "hook_event_name": "Stop" }).to_string();
        hexa_in(&self.dir, &self.home, &["hook", "stop"], Some(&stop))
    }
}

fn blocked(out: &str) -> bool {
    out.contains("\"decision\":\"block\"")
}

fn hex_lines(out: &str) -> usize {
    out.lines().filter(|l| l.starts_with("[HEX]")).count()
}

#[test]
fn a_waiting_task_is_marked_with_what_it_waits_on() {
    let r = Repo::new();
    r.hexa(&["loop", "task", "add", "merge the pull request"]);
    let out = r.hexa(&["loop", "task", "wait", "1", "--on", "PR #12 in the merge queue"]);
    assert!(out.contains("[~] 1 merge the pull request (waiting on PR #12 in the merge queue)"), "{out}");
    let status = r.hexa(&["status", "--json"]);
    assert!(status.contains("\"waiting_on\"") && status.contains("PR #12 in the merge queue"), "status --json carries what it waits on: {status}");
}

#[test]
fn a_wait_needs_what_it_waits_on() {
    let r = Repo::new();
    r.hexa(&["loop", "task", "add", "merge the pull request"]);
    let out = r.hexa(&["loop", "task", "wait", "1", "--on", "  "]);
    assert!(!out.contains("[~]"), "an empty --on records nothing: {out}");
}

#[test]
fn start_done_and_undo_each_end_the_wait() {
    for (verb, mark) in [("start", "[>]"), ("done", "[x]"), ("undo", "[ ]")] {
        let r = Repo::new();
        r.hexa(&["loop", "task", "add", "merge the pull request"]);
        r.hexa(&["loop", "task", "add", "a second step"]);
        r.hexa(&["loop", "task", "wait", "1", "--on", "the merge queue"]);
        let out = r.hexa(&["loop", "task", verb, "1"]);
        assert!(out.contains(&format!("{mark} 1 merge the pull request")), "{verb}: {out}");
        assert!(!out.contains("waiting on"), "{verb} ends the wait: {out}");
    }
}

#[test]
fn a_session_whose_open_work_only_waits_is_not_sent_back() {
    let r = Repo::new();
    r.hexa(&["loop", "task", "add", "merge the pull request"]);
    r.hexa(&["loop", "task", "wait", "1", "--on", "PR #12 in the merge queue"]);
    let out = r.stop();
    assert!(!blocked(&out), "waiting on something outside the session is not unfinished work: {out}");
    assert!(hex_lines(&out) <= 1, "one line at most: {out}");
}

#[test]
fn a_waiting_task_holds_back_the_adr_close_out() {
    let r = Repo::new();
    r.hexa(&["loop", "adr", "ADR-2601010000"]);
    r.hexa(&["loop", "task", "add", "merge the pull request"]);
    r.hexa(&["loop", "task", "wait", "1", "--on", "PR #12 in the merge queue"]);
    r.hexa(&["loop", "task", "done", "2"]); // Land on main: everything is on main
    let out = r.stop();
    assert!(!blocked(&out), "the ADR cannot close while its work waits: {out}");
}

#[test]
fn once_the_work_stops_waiting_the_adr_close_out_blocks_again() {
    let r = Repo::new();
    r.hexa(&["loop", "adr", "ADR-2601010000"]);
    r.hexa(&["loop", "task", "add", "merge the pull request"]);
    r.hexa(&["loop", "task", "wait", "1", "--on", "PR #12 in the merge queue"]);
    r.hexa(&["loop", "task", "done", "2"]);
    r.hexa(&["loop", "task", "done", "1"]);
    let out = r.stop();
    assert!(blocked(&out) && out.contains("ADR-2601010000"), "the close-out is the session's to do now: {out}");
}

#[test]
fn an_open_set_already_let_through_does_not_block_again() {
    let r = Repo::new();
    r.hexa(&["loop", "task", "add", "a step the session can do"]);
    for i in 1..=3 {
        assert!(blocked(&r.stop()), "block {i} of 3");
    }
    let through = r.stop();
    assert!(!blocked(&through), "the fourth stop is let through: {through}");
    for i in 0..3 {
        let out = r.stop();
        assert!(!blocked(&out), "an unchanged set is not blocked again ({i}): {out}");
        assert!(hex_lines(&out) <= 1, "and is said in one line at most: {out}");
    }
}

#[test]
fn a_changed_open_set_blocks_again() {
    let r = Repo::new();
    r.hexa(&["loop", "task", "add", "a step the session can do"]);
    for _ in 0..4 {
        r.stop();
    }
    assert!(!blocked(&r.stop()), "quiet on the set it let through");
    r.hexa(&["loop", "task", "add", "a new step"]);
    assert!(blocked(&r.stop()), "a new open item is news: the session is sent back");
}

#[test]
fn the_old_numeric_count_is_still_read() {
    let r = Repo::new();
    r.hexa(&["loop", "task", "add", "a step the session can do"]);
    std::fs::write(r.dir.join(".hexa/stop-blocks.json"), serde_json::json!({ SESSION: 3 }).to_string()).unwrap();
    let out = r.stop();
    assert!(!blocked(&out), "three blocks already counted: this stop is let through: {out}");
    assert!(!blocked(&r.stop()), "and the set it let through stays quiet");
}
