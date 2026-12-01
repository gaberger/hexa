//! A remote run proves which commit it ran by a line printed from inside the
//! checkout, not by the commit id turning up somewhere in its output
//! (ADR-2611191120 §5, the addendum's open item). A runner that refuses and
//! echoes its arguments has not run the commit, and is told apart from one
//! that ran it and lost its markers.

use std::path::{Path, PathBuf};
use std::process::Command;

use hexa_core::ports::test_runner::{batch_script_for, runner_ran};

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A repository with two commits; the first and second ids, HEAD at the second.
struct Repo {
    dir: PathBuf,
    first: String,
    second: String,
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn repo(name: &str) -> Repo {
    let dir = std::env::temp_dir().join(format!("hexa-runner-ran-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q"]);
    std::fs::write(dir.join("a.txt"), "one\n").unwrap();
    git(&dir, &["add", "a.txt"]);
    git(&dir, &["commit", "-qm", "one"]);
    let first = git(&dir, &["rev-parse", "HEAD"]);
    std::fs::write(dir.join("a.txt"), "two\n").unwrap();
    git(&dir, &["commit", "-qam", "two"]);
    let second = git(&dir, &["rev-parse", "HEAD"]);
    Repo { dir, first, second }
}

fn bash_in(dir: &Path, script: &str) -> String {
    let o = Command::new("bash").arg("-c").arg(script).current_dir(dir).output().expect("bash runs");
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// The batch run in a checkout of the commit it was sent proves it ran it.
#[test]
fn a_batch_run_in_a_checkout_of_its_commit_proves_it_ran_it() {
    let r = repo("ran");
    let out = bash_in(&r.dir, &batch_script_for("tag1", &r.second, &["true".to_string()]));
    assert!(runner_ran(&out, "tag1", &r.second), "the checkout's own HEAD is the proof:\n{out}");
}

/// A runner that refuses and echoes its arguments names the commit and the
/// whole script, and has run nothing.
#[test]
fn an_echoed_refusal_naming_the_commit_is_not_a_run() {
    let r = repo("echo");
    let script = batch_script_for("tag2", &r.second, &["true".to_string()]);
    let out = format!("error: unknown option --frobnicate\nusage: remote-gate --commit {} --extra {script}\n", r.second);
    assert!(!runner_ran(&out, "tag2", &r.second), "an echo of the arguments is not a run:\n{out}");
}

/// The batch run in a checkout of another commit did not run the one sent.
#[test]
fn a_batch_run_on_another_commit_did_not_run_this_one() {
    let r = repo("other");
    // The runner says it is testing the commit sent, and runs the batch in a
    // checkout of another.
    let script = format!("echo 'runner: testing {}'\n{}", r.first, batch_script_for("tag3", &r.first, &["true".to_string()]));
    let out = bash_in(&r.dir, &script);
    assert!(out.contains(&r.first), "the runner's own line names the commit:\n{out}");
    assert!(!runner_ran(&out, "tag3", &r.first), "HEAD is {}, not the commit sent:\n{out}", r.second);
}

/// Another run's proof line does not count for this run.
#[test]
fn another_runs_tag_does_not_count() {
    let r = repo("tag");
    let out = bash_in(&r.dir, &batch_script_for("tag4", &r.second, &["true".to_string()]));
    assert!(!runner_ran(&out, "tag5", &r.second), "{out}");
}
