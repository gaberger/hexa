//! The supervisor removes stale worktrees, and asks the person about the rest:
//! the verb (S04-S06), the supervisor's pass (S13) and its questions (S09,
//! S10, S14). Written by hand from the accepted scenarios and the decision
//! text, before the code; the classification and the switch (S01-S03, S07,
//! S08) are in `adr_2612031730_spec.rs`, the panel's scenarios in the
//! hexa-panel mod's `worktree_cleanup.test.tsx`.
//!
//! Every test builds a throwaway repository with worktrees of each kind:
//! - Remove: a branch merged into main, clean; and a supervisor `view-<ADR>`
//!   checkout under its state directory, detached at a commit whose branch
//!   was deleted (the case that started the decision);
//! - Prune: a worktree whose directory is gone;
//! - Ask: a clean branch with commits not on main, the last one 60 days old;
//! - Keep: the main checkout, a branch with uncommitted files, and a branch
//!   with commits not on main made today.
//!
//! Ids are assembled at run time: the citation checker scans source, and a
//! literal id here would claim a decision exists.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

const OK: &str = "echo 'test result: ok. 1 passed; 0 failed'";

/// Seconds in a day.
const DAY: u64 = 86_400;

/// An ADR id that exists nowhere, for the supervisor's own checkout.
fn view_id() -> String {
    format!("ADR-{}", 2701010000u64 + 42)
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// A commit date `days` (and an hour) in the past, in git's `@<epoch>` form.
fn days_ago(days: u64) -> String {
    format!("@{} +0000", now_secs() - days * DAY - 3_600)
}

fn git_at(dir: &Path, args: &[&str], date: Option<&str>) -> String {
    let mut c = Command::new("git");
    c.args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "person")
        .env("GIT_AUTHOR_EMAIL", "person@example.com")
        .env("GIT_COMMITTER_NAME", "person")
        .env("GIT_COMMITTER_EMAIL", "person@example.com");
    if let Some(d) = date {
        c.env("GIT_AUTHOR_DATE", d).env("GIT_COMMITTER_DATE", d);
    }
    let o = c.output().expect("git runs");
    assert!(
        o.status.success(),
        "git {args:?} in {}: {}{}",
        dir.display(),
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn git(dir: &Path, args: &[&str]) -> String {
    git_at(dir, args, None)
}

/// `n` commits in `dir`, each adding a file, dated `date` (None: now).
fn commits(dir: &Path, tag: &str, n: usize, date: Option<&str>) {
    for i in 0..n {
        let f = format!("{tag}-{i}.txt");
        std::fs::write(dir.join(&f), format!("{tag} {i}\n")).unwrap();
        git_at(dir, &["add", &f], date);
        git_at(dir, &["commit", "-q", "-m", &format!("{tag} {i}")], date);
    }
}

/// What a worktree is, as the decision classifies it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Want {
    Remove,
    Prune,
    Ask,
    Keep,
}

impl Want {
    fn name(self) -> &'static str {
        match self {
            Want::Remove => "Remove",
            Want::Prune => "Prune",
            Want::Ask => "Ask",
            Want::Keep => "Keep",
        }
    }
}

/// One worktree the fixture made.
#[derive(Clone, Debug)]
struct Wt {
    path: PathBuf,
    branch: Option<String>,
    want: Want,
}

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    repo: PathBuf,
    state: PathBuf,
    wts: Vec<Wt>,
}

impl Fx {
    /// A project on `main` (two commits, 90 days old), pushed to a bare
    /// remote, with no worktree yet.
    fn new() -> Fx {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        std::fs::create_dir_all(root.join("home/.hexa")).unwrap();
        let state = root.join("state");
        std::fs::create_dir_all(&state).unwrap();
        let bare = root.join("remote.git");
        git(
            &root,
            &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
        );
        let repo = root.join("repo");
        git(&root, &["init", "-q", "-b", "main", repo.to_str().unwrap()]);
        git(&repo, &["config", "user.name", "person"]);
        git(&repo, &["config", "user.email", "person@example.com"]);
        std::fs::create_dir_all(repo.join(".hexa")).unwrap();
        std::fs::write(repo.join(".gitignore"), "/target\n.hexa/*.jsonl\n").unwrap();
        std::fs::write(repo.join("notes.txt"), "hello\n").unwrap();
        // The supervisor's settings: a budget, and no step other than the one
        // under test that could touch a branch.
        let project = json!({
            "gate": {"full": OK},
            "supervise": {
                "budget_usd_per_day": 5.0,
                "do_args": ["--fast", "--model", "stub"],
                "delegate": {"merge": false, "delete_own_branch": false, "prune_worktrees": true},
            },
        });
        std::fs::write(
            repo.join(".hexa/project.json"),
            serde_json::to_string_pretty(&project).unwrap(),
        )
        .unwrap();
        let old = days_ago(90);
        git_at(&repo, &["add", "-A"], Some(&old));
        git_at(&repo, &["commit", "-q", "-m", "seed"], Some(&old));
        commits(&repo, "main", 1, Some(&old));
        git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
        git(&repo, &["push", "-q", "-u", "origin", "main"]);
        Fx {
            _tmp: tmp,
            root,
            repo,
            state,
            wts: vec![],
        }
    }

    fn hexa(&self, dir: &Path, args: &[&str]) -> (bool, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(args)
            .current_dir(dir)
            .env("HOME", self.root.join("home"))
            .env("HEXA_HOME", self.root.join("home/.hexa"))
            .env("HEXA_SUPERVISE_STATE", &self.state)
            .env("HEXA_COMPLETION_COMMAND", "false")
            .env("CARGO_TARGET_DIR", self.root.join("target"))
            .env("HEXA_OUTPUT", "text")
            .env("NO_COLOR", "1")
            .env("GIT_AUTHOR_NAME", "person")
            .env("GIT_AUTHOR_EMAIL", "person@example.com")
            .env("GIT_COMMITTER_NAME", "person")
            .env("GIT_COMMITTER_EMAIL", "person@example.com")
            .env_remove("NOTIFY_SOCKET")
            .output()
            .expect("hexa runs");
        (
            o.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
        )
    }

    fn add_branch_worktree(&mut self, name: &str, branch: &str, want: Want) -> PathBuf {
        let path = self.root.join(name);
        git(
            &self.repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                branch,
                path.to_str().unwrap(),
            ],
        );
        self.wts.push(Wt {
            path: path.clone(),
            branch: Some(branch.into()),
            want,
        });
        path
    }

    /// Remove: a branch with a commit, merged into main, clean.
    fn merged(&mut self, branch: &str) -> PathBuf {
        let p = self.add_branch_worktree("wt-merged", branch, Want::Remove);
        commits(&p, "merged", 1, Some(&days_ago(30)));
        git(
            &self.repo,
            &["merge", "-q", "--no-ff", "-m", "merge it", branch],
        );
        p
    }

    /// Remove: the supervisor's read-only `view-<ADR>` checkout, detached at a
    /// commit not on main whose branch was deleted.
    fn view(&mut self) -> PathBuf {
        let branch = format!("supervise/{}", view_id());
        let tip = self.root.join("tip");
        git(
            &self.repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                &branch,
                tip.to_str().unwrap(),
            ],
        );
        commits(&tip, "view", 1, Some(&days_ago(2)));
        let head = git(&tip, &["rev-parse", "HEAD"]);
        git(&self.repo, &["worktree", "remove", tip.to_str().unwrap()]);
        let path = self.state.join(format!("view-{}", view_id()));
        git(
            &self.repo,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                path.to_str().unwrap(),
                &head,
            ],
        );
        git(&self.repo, &["branch", "-D", &branch]);
        self.wts.push(Wt {
            path: path.clone(),
            branch: None,
            want: Want::Remove,
        });
        path
    }

    /// Prune: a worktree whose directory is gone.
    fn gone(&mut self, branch: &str) -> PathBuf {
        let p = self.add_branch_worktree("wt-gone", branch, Want::Prune);
        std::fs::remove_dir_all(&p).unwrap();
        p
    }

    /// Ask: clean, `n` commits not on main, the last one 60 days old.
    fn stale(&mut self, name: &str, branch: &str, n: usize) -> PathBuf {
        let p = self.add_branch_worktree(name, branch, Want::Ask);
        commits(&p, name, n, Some(&days_ago(60)));
        p
    }

    /// Keep: commits not on main, made today.
    fn young(&mut self, branch: &str) -> PathBuf {
        let p = self.add_branch_worktree("wt-young", branch, Want::Keep);
        commits(&p, "young", 2, None);
        p
    }

    /// Keep: uncommitted files, though its branch holds nothing main lacks.
    fn dirty(&mut self, branch: &str) -> PathBuf {
        let p = self.add_branch_worktree("wt-dirty", branch, Want::Keep);
        std::fs::write(p.join("unsaved.txt"), "not committed\n").unwrap();
        p
    }

    /// Keep: commits not on main, 60 days old, and uncommitted files.
    fn stale_and_dirty(&mut self, branch: &str) -> PathBuf {
        let p = self.add_branch_worktree("wt-stale-dirty", branch, Want::Keep);
        commits(&p, "sd", 2, Some(&days_ago(60)));
        std::fs::write(p.join("unsaved.txt"), "not committed\n").unwrap();
        p
    }

    /// One worktree of every kind.
    fn every_kind() -> Fx {
        let mut fx = Fx::new();
        fx.merged("agent/merged");
        fx.view();
        fx.gone("agent/gone");
        fx.stale("wt-stale", "agent/stale", 3);
        fx.young("agent/young");
        fx.dirty("agent/dirty");
        fx.stale_and_dirty("agent/stale-dirty");
        fx
    }

    /// The paths `git worktree list` holds, the main checkout first.
    fn listed(&self) -> Vec<String> {
        git(&self.repo, &["worktree", "list", "--porcelain"])
            .lines()
            .filter_map(|l| l.strip_prefix("worktree "))
            .map(String::from)
            .collect()
    }

    fn is_listed(&self, p: &Path) -> bool {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        self.listed().iter().any(|l| {
            Path::new(l)
                .file_name()
                .is_some_and(|n| n.to_string_lossy() == name)
        })
    }

    fn has_branch(&self, b: &str) -> bool {
        !git(&self.repo, &["branch", "--list", b]).is_empty()
    }

    /// What a worktree that must survive holds: its head, its branch's tip,
    /// its status and its files.
    fn snapshot(&self, w: &Wt) -> String {
        let head = git(&w.path, &["rev-parse", "HEAD"]);
        let tip = w
            .branch
            .as_ref()
            .map(|b| git(&self.repo, &["rev-parse", &format!("refs/heads/{b}")]))
            .unwrap_or_default();
        let status = git(&w.path, &["status", "--porcelain"]);
        let mut files: Vec<String> = std::fs::read_dir(&w.path)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n != ".git")
            .collect();
        files.sort();
        format!("head {head}\ntip {tip}\nstatus {status}\nfiles {files:?}")
    }

    /// One supervisor pass over this project; its output.
    fn pass(&self) -> String {
        let (_, out) = self.hexa(
            &self.repo,
            &[
                "supervise",
                "run",
                "--json",
                "--project",
                self.repo.to_str().unwrap(),
            ],
        );
        out
    }

    /// The open questions in the project's checkout.
    fn asks(&self) -> Vec<Value> {
        let (ok, out) = self.hexa(&self.repo, &["ask", "list", "--json"]);
        assert!(ok, "hexa ask list: {out}");
        let line = out
            .lines()
            .rev()
            .find(|l| l.starts_with('['))
            .unwrap_or_else(|| panic!("no JSON list: {out}"));
        serde_json::from_str::<Vec<Value>>(line).unwrap()
    }

    fn asks_with_id(&self, id: &str) -> Vec<Value> {
        self.asks().into_iter().filter(|a| a["id"] == id).collect()
    }

    /// The questions filed about worktrees, by id.
    fn worktree_asks(&self) -> Vec<Value> {
        self.asks()
            .into_iter()
            .filter(|a| a["id"].as_str().is_some_and(|i| i.starts_with("worktree-")))
            .collect()
    }
}

/// The line of `out` that names `w` (by its branch or its folder), if any.
fn line_naming<'a>(out: &'a str, w: &Wt) -> Option<&'a str> {
    let dir = w.path.file_name().unwrap().to_string_lossy().to_string();
    out.lines()
        .find(|l| l.contains(&dir) || w.branch.as_ref().is_some_and(|b| l.contains(b.as_str())))
}

/// Whether a dry-run line lists `w` as Remove and gives a reason beyond its
/// name and class.
fn listed_as_remove_with_why(line: &str, w: &Wt) -> bool {
    if !line.contains("Remove") {
        return false;
    }
    let mut rest = line
        .replace(&w.path.to_string_lossy().to_string(), " ")
        .replace("Remove", " ");
    if let Some(b) = &w.branch {
        rest = rest.replace(b.as_str(), " ");
    }
    rest = rest.replace(
        &w.path.file_name().unwrap().to_string_lossy().to_string(),
        " ",
    );
    rest.split(|c: char| !c.is_alphabetic())
        .filter(|t| t.len() >= 3)
        .count()
        >= 2
}

fn numbers_in(s: &str) -> Vec<u64> {
    s.split(|c: char| !c.is_ascii_digit())
        .filter_map(|t| t.parse().ok())
        .collect()
}

/// S04: the dry run lists a worktree classified Remove with its class and why.
#[test]
fn s04_the_dry_run_lists_a_remove_worktree_with_its_class_and_why() {
    let mut fx = Fx::new();
    fx.merged("agent/merged");
    fx.view();
    let (ok, out) = fx.hexa(&fx.repo, &["dev", "worktree", "cleanup"]);
    assert!(ok, "the dry run succeeds: {out}");
    for w in fx.wts.clone() {
        let line = line_naming(&out, &w)
            .unwrap_or_else(|| panic!("the dry run lists {}:\n{out}", w.path.display()));
        assert!(
            listed_as_remove_with_why(line, &w),
            "{} is listed as Remove, with why: {line:?}\n{out}",
            w.path.display()
        );
    }
}

/// S05: without --force nothing is removed, though the dry run did see each
/// worktree it would remove.
#[test]
fn s05_without_force_a_remove_worktree_is_not_removed() {
    let mut fx = Fx::new();
    fx.merged("agent/merged");
    fx.view();
    let before = fx.listed();
    let (ok, out) = fx.hexa(&fx.repo, &["dev", "worktree", "cleanup"]);
    assert!(ok, "the dry run succeeds: {out}");
    for w in &fx.wts {
        assert!(
            w.path.is_dir(),
            "{} is still there: {out}",
            w.path.display()
        );
        if let Some(b) = &w.branch {
            assert!(fx.has_branch(b), "{b} is still there: {out}");
        }
        // Not vacuous: it was seen, and classified Remove.
        let line = line_naming(&out, w)
            .unwrap_or_else(|| panic!("the dry run lists {}:\n{out}", w.path.display()));
        assert!(line.contains("Remove"), "listed as Remove: {line:?}");
    }
    assert_eq!(fx.listed(), before, "git still lists every worktree");
}

/// S06: --force prunes the Prune entries and removes the Remove worktrees;
/// Ask and Keep stay. The dry run's `--json` gives each worktree its class.
#[test]
fn s06_force_prunes_prune_entries_and_removes_remove_worktrees_only() {
    let fx = Fx::every_kind();
    // The classes cleanup reports, as a list of {path, branch, class, why}.
    let (ok, out) = fx.hexa(&fx.repo, &["dev", "worktree", "cleanup", "--json"]);
    assert!(ok, "the dry run succeeds: {out}");
    let line = out
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('['))
        .unwrap_or_else(|| panic!("--json gives a list:\n{out}"));
    let list: Vec<Value> = serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"));
    for w in &fx.wts {
        let dir = w.path.file_name().unwrap().to_string_lossy().to_string();
        let e = list
            .iter()
            .find(|e| {
                e["path"].as_str().is_some_and(|p| {
                    Path::new(p)
                        .file_name()
                        .is_some_and(|n| n.to_string_lossy() == dir)
                })
            })
            .unwrap_or_else(|| panic!("{dir} is in the list: {line}"));
        assert!(
            e["class"]
                .as_str()
                .is_some_and(|c| c.eq_ignore_ascii_case(w.want.name())),
            "{dir} is {}: {e}",
            w.want.name()
        );
        if w.want != Want::Prune {
            assert!(
                e["why"].as_str().is_some_and(|y| !y.trim().is_empty()),
                "{dir} says why: {e}"
            );
        }
    }
    let kept: Vec<(Wt, String)> = fx
        .wts
        .iter()
        .filter(|w| matches!(w.want, Want::Ask | Want::Keep))
        .map(|w| (w.clone(), fx.snapshot(w)))
        .collect();

    let (ok, out) = fx.hexa(&fx.repo, &["dev", "worktree", "cleanup", "--force"]);
    assert!(ok, "--force succeeds: {out}");
    for w in &fx.wts {
        match w.want {
            Want::Prune => assert!(
                !fx.is_listed(&w.path),
                "the entry for {} is pruned: {out}",
                w.path.display()
            ),
            Want::Remove => {
                assert!(
                    !w.path.exists() && !fx.is_listed(&w.path),
                    "{} is removed: {out}",
                    w.path.display()
                );
                if let Some(b) = &w.branch {
                    assert!(
                        !fx.has_branch(b),
                        "the merged branch {b} goes with it: {out}"
                    );
                }
            }
            Want::Ask | Want::Keep => {
                assert!(
                    w.path.is_dir() && fx.is_listed(&w.path),
                    "{} stays: {out}",
                    w.path.display()
                );
                assert!(
                    fx.has_branch(w.branch.as_deref().unwrap()),
                    "its branch stays: {out}"
                );
            }
        }
    }
    for (w, snap) in kept {
        assert_eq!(
            fx.snapshot(&w),
            snap,
            "{} is unchanged: {out}",
            w.path.display()
        );
    }
    assert!(
        fx.listed()
            .first()
            .is_some_and(|m| Path::new(m).ends_with("repo")),
        "the main checkout stays"
    );
}

/// S09: a pass files a question for a worktree classified Ask, under id
/// `worktree-<branch>`, naming the branch, its commits not on main and the
/// days since the last one.
#[test]
fn s09_a_pass_asks_about_an_ask_worktree() {
    let mut fx = Fx::new();
    fx.stale("wt-ask", "supervise/ADR-1", 3);
    let out = fx.pass();
    let asks = fx.asks_with_id("worktree-supervise/ADR-1");
    assert_eq!(
        asks.len(),
        1,
        "one question, worktree-supervise/ADR-1: {:?}\n{out}",
        fx.asks()
    );
    let q = asks[0]["question"].as_str().unwrap_or_default();
    assert!(q.contains("supervise/ADR-1"), "names the branch: {q}");
    let n = numbers_in(q);
    assert!(n.contains(&3), "says 3 commits are not on main: {q}");
    assert!(n.contains(&60), "says the last commit is 60 days old: {q}");
    assert!(
        fx.wts[0].path.is_dir() && fx.has_branch("supervise/ADR-1"),
        "asking removes nothing"
    );
}

/// S10: no question for a worktree classified Keep, while the same pass does
/// ask about an Ask worktree beside it.
#[test]
fn s10_a_pass_files_no_question_for_a_keep_worktree() {
    let mut fx = Fx::new();
    fx.young("agent/young");
    fx.dirty("agent/dirty");
    fx.stale_and_dirty("agent/stale-dirty");
    fx.stale("wt-ask", "agent/stale", 2);
    let out = fx.pass();
    let asks = fx.asks();
    for b in ["agent/young", "agent/dirty", "agent/stale-dirty"] {
        assert!(
            fx.asks_with_id(&format!("worktree-{b}")).is_empty(),
            "no question for {b}: {asks:?}\n{out}"
        );
        assert!(
            !asks.iter().any(|a| a["question"]
                .as_str()
                .is_some_and(|q| q.contains(&format!("{b} ")) || q.ends_with(b))),
            "no question names {b}: {asks:?}"
        );
    }
    // The pass does ask, so its silence about Keep is a decision.
    assert_eq!(
        fx.asks_with_id("worktree-agent/stale").len(),
        1,
        "it asks about the Ask worktree: {asks:?}\n{out}"
    );
}

/// S13: every pass removes exactly what classify calls Remove or Prune; Ask
/// and Keep worktrees keep their files, branch and commits.
#[test]
fn s13_a_pass_removes_exactly_remove_and_prune_worktrees() {
    let fx = Fx::every_kind();
    let kept: Vec<(Wt, String)> = fx
        .wts
        .iter()
        .filter(|w| matches!(w.want, Want::Ask | Want::Keep))
        .map(|w| (w.clone(), fx.snapshot(w)))
        .collect();
    for n in 1..=2 {
        let out = fx.pass();
        for w in &fx.wts {
            match w.want {
                Want::Remove | Want::Prune => {
                    assert!(
                        !w.path.exists() && !fx.is_listed(&w.path),
                        "pass {n}: {} ({:?}) is gone:\n{out}",
                        w.path.display(),
                        w.want
                    )
                }
                Want::Ask | Want::Keep => assert!(
                    w.path.is_dir() && fx.is_listed(&w.path),
                    "pass {n}: {} stays:\n{out}",
                    w.path.display()
                ),
            }
        }
        for (w, snap) in &kept {
            assert_eq!(
                &fx.snapshot(w),
                snap,
                "pass {n}: {} is unchanged",
                w.path.display()
            );
            assert!(
                fx.has_branch(w.branch.as_deref().unwrap()),
                "pass {n}: its branch stays"
            );
        }
        assert!(
            fx.repo.join("notes.txt").is_file(),
            "the main checkout stays"
        );
    }
}

/// S14: one open question per Ask worktree, per branch and head, with the
/// three options; a new commit replaces it with one question; nothing else
/// gets one.
#[test]
fn s14_one_question_per_ask_worktree_per_branch_and_head() {
    let mut fx = Fx::every_kind();
    let other = fx.stale("wt-stale-2", "supervise/old", 1);
    let ask_branches = ["agent/stale", "supervise/old"];
    let check = |fx: &Fx, pass: &str| {
        let asks = fx.worktree_asks();
        for b in ask_branches {
            let mine = fx.asks_with_id(&format!("worktree-{b}"));
            assert_eq!(mine.len(), 1, "{pass}: one open question for {b}: {asks:?}");
            let opts = mine[0]["options"].as_array().cloned().unwrap_or_default();
            let opt = |label: &str| {
                opts.iter()
                    .find(|o| o["label"] == label)
                    .and_then(|o| o["command"].as_str().map(String::from))
                    .unwrap_or_else(|| panic!("{pass}: {b} has the option {label}: {opts:?}"))
            };
            assert_eq!(opts.len(), 3, "{pass}: three options: {opts:?}");
            assert_eq!(
                opt("Drop it"),
                format!("hexa dev worktree remove {b} --discard")
            );
            assert_eq!(opt("Merge it"), format!("hexa dev worktree merge {b}"));
            assert_eq!(opt("Keep it"), "");
        }
        assert_eq!(
            asks.len(),
            ask_branches.len(),
            "{pass}: no Remove, Prune or Keep worktree has a question: {asks:?}"
        );
    };
    let out = fx.pass();
    check(&fx, &format!("pass 1\n{out}"));
    let first = fx.asks_with_id("worktree-supervise/old")[0]["question"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let out = fx.pass();
    check(&fx, &format!("pass 2, nothing new\n{out}"));
    // A new commit on the branch, as old as the grace allows: a new question,
    // and still only one.
    commits(&other, "again", 1, Some(&days_ago(45)));
    let out = fx.pass();
    check(
        &fx,
        &format!("pass 3, a new commit on supervise/old\n{out}"),
    );
    let now = fx.asks_with_id("worktree-supervise/old")[0]["question"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert_ne!(now, first, "the question is about the new head");
    assert!(
        numbers_in(&now).contains(&2),
        "it counts 2 commits not on main: {now}"
    );
}
