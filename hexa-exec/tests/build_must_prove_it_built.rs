//! `hexa build` must prove it built (ADR-2609121843). A build whose agent
//! changed nothing is not green, however green the gate already was; a
//! degenerate spec fails before a build call is spent on it; the summary
//! line counts the files changed; and a claimed success with nothing to
//! commit fails the run.
//!
//! Observed 2026-09-12: spec 53ch, 0 files changed, `build GREEN`.

#[path = "support/harden_fake.rs"]
mod fake;

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use fake::{repo, subjects};
use hexa_exec::adversarial::{build_verdict, run_build, BuildReport, MIN_SPEC_CHARS};
use hexa_exec::ports::{Frontier, FrontierError};

/// A gate that is green before the build agent runs: one test, passed.
const GATE: &str = "echo 'test result: ok. 1 passed; 0 failed;'";

/// A full spec: long enough to be one.
fn full_spec() -> String {
    "The spec. ".repeat(MIN_SPEC_CHARS / 10 + 10)
}

/// A builder whose synthesize answers `spec`, and whose build agent does
/// `work` in the repository. Counts the build calls.
struct Builder {
    spec: String,
    work: fn(&Path),
    builds: AtomicUsize,
}

impl Builder {
    fn new(spec: String, work: fn(&Path)) -> Arc<Builder> {
        Arc::new(Builder { spec, work, builds: AtomicUsize::new(0) })
    }
}

#[async_trait]
impl Frontier for Builder {
    async fn run(&self, prompt: &str, cwd: &Path, _t: Duration, _s: &str) -> Result<String, FrontierError> {
        if prompt.starts_with("Implement the following spec") {
            self.builds.fetch_add(1, Ordering::SeqCst);
            (self.work)(cwd);
            return Ok("built".to_string());
        }
        if prompt.starts_with("You are the lead architect") {
            return Ok(self.spec.clone());
        }
        Ok("a design".to_string())
    }
}

async fn build(dir: &Path, frontier: Arc<Builder>) -> BuildReport {
    run_build(frontier, "a challenge", "src/lib", GATE, 2, dir, 30, 0).await
}

fn nothing(_: &Path) {}

fn one_file(cwd: &Path) {
    std::fs::create_dir_all(cwd.join("src/lib")).unwrap();
    std::fs::write(cwd.join("src/lib/built.txt"), "built\n").unwrap();
}

/// §1: the gate was already green and the agent wrote nothing.
#[tokio::test]
async fn a_build_that_changed_no_files_is_not_green() {
    let (_tmp, dir) = repo();
    let report = build(&dir, Builder::new(full_spec(), nothing)).await;

    assert!(!report.build_ok, "nothing was built, so the build is not green: {:?}", report.notes);
    assert_eq!(report.files_changed, 0);
    assert!(
        report.notes.iter().any(|n| n.contains("changed no files")),
        "the note names why: {:?}",
        report.notes
    );
    assert_eq!(subjects(&dir), vec!["init"], "nothing was committed");
}

/// §1: an agent that edits and reverts changed nothing either.
#[tokio::test]
async fn a_build_that_edits_and_reverts_is_not_green() {
    let (_tmp, dir) = repo();
    fn edit_and_revert(cwd: &Path) {
        let notes = cwd.join("notes.txt");
        let before = std::fs::read_to_string(&notes).unwrap();
        std::fs::write(&notes, "an edit\n").unwrap();
        std::fs::write(&notes, before).unwrap();
    }
    let report = build(&dir, Builder::new(full_spec(), edit_and_revert)).await;

    assert!(!report.build_ok, "{:?}", report.notes);
    assert_eq!(report.files_changed, 0);
}

/// §1, the control: a build that writes a file is green and counts it.
#[tokio::test]
async fn a_build_that_writes_a_file_is_green_and_counts_it() {
    let (_tmp, dir) = repo();
    let report = build(&dir, Builder::new(full_spec(), one_file)).await;

    assert!(report.build_ok, "{:?}", report.notes);
    assert_eq!(report.files_changed, 1, "{:?}", report.notes);
    assert_eq!(subjects(&dir), vec!["feat: a challenge", "init"]);
}

/// §2: a 53-character spec is a failed synthesize; the build agent is
/// never asked.
#[tokio::test]
async fn a_degenerate_spec_fails_before_the_build_agent_runs() {
    let (_tmp, dir) = repo();
    let spec = "x".repeat(53);
    let b = Builder::new(spec, one_file);
    let report = build(&dir, b.clone()).await;

    assert_eq!(b.builds.load(Ordering::SeqCst), 0, "no build call is spent on a degenerate spec");
    assert!(!report.build_ok);
    assert_eq!(report.spec_chars, 53);
    assert!(
        report.notes.iter().any(|n| n.contains("53") && n.contains(&MIN_SPEC_CHARS.to_string())),
        "the note names the length and the floor: {:?}",
        report.notes
    );
    assert_eq!(subjects(&dir), vec!["init"]);
}

/// §2, the control: a spec at the floor is a spec.
#[tokio::test]
async fn a_spec_at_the_floor_is_built() {
    let (_tmp, dir) = repo();
    let b = Builder::new("s".repeat(MIN_SPEC_CHARS), one_file);
    let report = build(&dir, b.clone()).await;

    assert_eq!(b.builds.load(Ordering::SeqCst), 1);
    assert!(report.build_ok, "{:?}", report.notes);
}

/// §4: the gate passes and the agent changed files, but none under the
/// target, so there is nothing to commit. That is not a success.
#[tokio::test]
async fn a_green_gate_with_nothing_to_commit_fails_the_run() {
    let (_tmp, dir) = repo();
    fn outside_only(cwd: &Path) {
        std::fs::write(cwd.join("stray.txt"), "outside the target\n").unwrap();
    }
    let report = build(&dir, Builder::new(full_spec(), outside_only)).await;

    assert!(!report.build_ok, "{:?}", report.notes);
    assert!(report.notes.iter().any(|n| n.contains("nothing new to commit")), "{:?}", report.notes);
    assert_eq!(subjects(&dir), vec!["init"]);
}

/// §3: the summary line carries the count it implies.
#[test]
fn the_verdict_counts_the_files_changed() {
    let green = BuildReport { build_ok: true, files_changed: 12, ..Default::default() };
    assert_eq!(build_verdict(&green), "GREEN (12 files changed)");

    let one = BuildReport { build_ok: true, files_changed: 1, ..Default::default() };
    assert_eq!(build_verdict(&one), "GREEN (1 file changed)");

    let none = BuildReport { build_ok: false, files_changed: 0, ..Default::default() };
    assert_eq!(build_verdict(&none), "FAILED (no files changed)");

    let red = BuildReport { build_ok: false, files_changed: 3, ..Default::default() };
    assert_eq!(build_verdict(&red), "FAILED (3 files changed)");
}
