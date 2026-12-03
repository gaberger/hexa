//! `hexa spec retire <ADR>` (ADR-2611051850 §6, last sentence): a superseded
//! ADR's spec stops guarding its files, and `hexa spec verify` on it says
//! "retired". Only an ADR whose own status says it is superseded or retired
//! can have its spec retired, so the verb cannot be used to drop the seal of
//! a decision that still binds.
//!
//! Ids are assembled at run time: the citation checker scans source, and a
//! literal id here would claim a decision exists.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    code: i32,
    out: String,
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

fn adr_id() -> String {
    format!("ADR-{}", "2701020304")
}

struct Repo {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
}

impl Repo {
    /// One Accepted ADR whose accepted spec seals `tests/s.rs`, committed.
    fn new() -> Repo {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work");
        let home = tmp.path().join("home");
        std::fs::create_dir_all(dir.join("docs/adrs")).unwrap();
        std::fs::create_dir_all(dir.join("docs/specs")).unwrap();
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        std::fs::create_dir_all(dir.join(".hexa")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        git(&dir, &["init", "-q"]);
        let r = Repo { _tmp: tmp, dir, home };
        r.write_adr("Accepted");
        std::fs::write(r.dir.join("tests/s.rs"), "#[test]\nfn s() {}\n").unwrap();
        let sum = {
            use std::io::Read;
            let mut f = std::fs::File::open(r.dir.join("tests/s.rs")).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            sha256(&b)
        };
        let spec = serde_json::json!({
            "adr": adr_id(), "feature": "f", "description": "d",
            "accepted": { "by": "a person", "at": "2027-01-02" },
            "sealed": { "tests/s.rs": sum },
            "specs": [ { "id": "S1", "decision": ["§1"], "kind": "example", "description": "it holds", "given": "g", "when": "w", "then": "t", "test": "tests/s.rs::s" } ]
        });
        std::fs::write(r.spec_path(), serde_json::to_string_pretty(&spec).unwrap() + "\n").unwrap();
        git(&r.dir, &["add", "-A"]);
        git(&r.dir, &["commit", "-q", "-m", "init"]);
        r
    }

    fn spec_path(&self) -> PathBuf {
        self.dir.join(format!("docs/specs/{}.json", adr_id()))
    }

    fn write_adr(&self, status: &str) {
        let a = adr_id();
        std::fs::write(
            self.dir.join(format!("docs/adrs/{a}-the-work.md")),
            format!("# {a}: The work\n\n**Status:** {status}\n**Date:** 2027-01-02\n\n## Context\n\nx\n\n## Decision\n\n1. **It holds.** Always.\n\n## Consequences\n\nx\n"),
        )
        .unwrap();
    }

    fn hexa(&self, args: &[&str]) -> Run {
        let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(args)
            .current_dir(&self.dir)
            .env("HOME", &self.home)
            .env("HEXA_HOME", self.home.join(".hexa"))
            .env("CLAUDE_PROJECT_DIR", &self.dir)
            .env_remove("HEXA_TASK")
            .env_remove("HEXA_INTERNAL")
            .env("NO_COLOR", "1")
            .output()
            .expect("run hexa");
        Run { code: o.status.code().unwrap_or(-1), out: format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)) }
    }

    fn spec(&self) -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(self.spec_path()).unwrap()).unwrap()
    }
}

fn sha256(bytes: &[u8]) -> String {
    let o = Command::new("sha256sum")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            use std::io::Write;
            c.stdin.take().unwrap().write_all(bytes)?;
            c.wait_with_output()
        })
        .unwrap();
    String::from_utf8_lossy(&o.stdout).split_whitespace().next().unwrap().to_string()
}

/// A decision that still binds keeps its seal: retiring its spec is refused,
/// with its status named, and the record is untouched.
#[test]
fn an_accepted_adrs_spec_is_not_retired() {
    let r = Repo::new();
    let before = std::fs::read_to_string(r.spec_path()).unwrap();
    let out = r.hexa(&["spec", "retire", &adr_id()]);
    assert_ne!(out.code, 0, "{}", out.out);
    assert!(out.out.to_lowercase().contains("accepted"), "the refusal names the status: {}", out.out);
    assert_eq!(std::fs::read_to_string(r.spec_path()).unwrap(), before, "the spec is not changed");
}

/// A superseded ADR's spec is retired: the record says so, its sealed file
/// is no longer guarded (it can be leased), and verify says "retired" and
/// passes though the file is gone.
#[test]
fn a_superseded_adrs_spec_is_retired_and_stops_guarding_its_files() {
    let r = Repo::new();
    let leased_before = r.hexa(&["agent", "register", "--task", "t0", "--lease", "tests/s.rs", "--owner", "o0"]);
    assert_ne!(leased_before.code, 0, "a sealed path is never leasable: {}", leased_before.out);

    r.write_adr("Superseded");
    git(&r.dir, &["commit", "-q", "-am", "superseded"]);
    let out = r.hexa(&["spec", "retire", &adr_id()]);
    assert_eq!(out.code, 0, "{}", out.out);
    assert!(out.out.contains("tests/s.rs"), "it says which files it stops guarding: {}", out.out);
    assert!(r.spec()["retired"].is_object(), "the record says it is retired: {}", r.spec());
    assert!(r.spec()["sealed"].is_object(), "the seals stay in the record, as history: {}", r.spec());
    git(&r.dir, &["commit", "-q", "-am", "retire"]);

    let leased = r.hexa(&["agent", "register", "--task", "t1", "--lease", "tests/s.rs", "--owner", "o1"]);
    assert_eq!(leased.code, 0, "a retired spec's file is leasable: {}", leased.out);

    std::fs::remove_file(r.dir.join("tests/s.rs")).unwrap();
    let v = r.hexa(&["spec", "verify", &adr_id()]);
    assert_eq!(v.code, 0, "{}", v.out);
    assert!(v.out.contains("retired"), "verify says retired: {}", v.out);
}

/// Retiring twice changes nothing the second time.
#[test]
fn retiring_twice_is_the_same_as_once() {
    let r = Repo::new();
    r.write_adr("Superseded");
    git(&r.dir, &["commit", "-q", "-am", "superseded"]);
    assert_eq!(r.hexa(&["spec", "retire", &adr_id()]).code, 0);
    let once = std::fs::read_to_string(r.spec_path()).unwrap();
    let again = r.hexa(&["spec", "retire", &adr_id()]);
    assert_eq!(again.code, 0, "{}", again.out);
    assert!(again.out.contains("already retired"), "{}", again.out);
    assert_eq!(std::fs::read_to_string(r.spec_path()).unwrap(), once);
}
