//! Every harden run writes what it did not fix (ADR-2609160300 §3):
//! `.hexa/harden/deferred.md` lists every candidate confirmed and not fixed,
//! and every candidate refuted, each with the evidence that decided it. A run
//! that left nothing writes the file anyway and says so.
//!
//! A fake `claude` answers each lens with two findings. The verifier confirms
//! `bug-a` and refutes `bug-b` with a reason; the fixer for `bug-a` edits
//! nothing, so it stays unfixed.

use std::path::{Path, PathBuf};
use std::process::Command;

const PASSING: &str = "echo 'test result: ok. 1 passed; 0 failed; 0 ignored'";

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// One `claude -p` answer whose result is `inner`.
fn answer(inner: &str) -> String {
    serde_json::json!({ "type": "result", "subtype": "success", "is_error": false, "result": inner, "model": "fake-model",
        "usage": { "input_tokens": 1, "output_tokens": 1 } })
    .to_string()
}

struct Fixture {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
    claude: PathBuf,
}

impl Fixture {
    fn new(findings: &str) -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work");
        let home = tmp.path().join("home");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join(".gitignore"), ".hexa/\n").unwrap();
        std::fs::write(dir.join("src/target.rs"), "pub fn add(a: i32, b: i32) -> i32 { a + b }\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        let hunt = answer(findings);
        let real = answer(r#"{"is_real":true,"reasoning":"the overflow is real"}"#);
        let refuted = answer(r#"{"is_real":false,"reasoning":"REFUTE-REASON: the caller bounds the input"}"#);
        let claude = tmp.path().join("fake-claude");
        let script = format!(
            "#!/bin/sh\n\
             case \"$1\" in --help) echo '--permission-mode <mode> (choices: \"dontAsk\")'; exit 0;; esac\n\
             case \"$*\" in\n\
             *'adversarial code reviewer'*) cat <<'EOF_A'\n{hunt}\nEOF_A\n;;\n\
             *'SKEPTICALLY verify'*'title: bug-b'*) cat <<'EOF_B'\n{refuted}\nEOF_B\n;;\n\
             *'SKEPTICALLY verify'*) cat <<'EOF_C'\n{real}\nEOF_C\n;;\n\
             *) cat <<'EOF_D'\n{done}\nEOF_D\n;;\n\
             esac\n",
            done = answer("I looked and changed nothing")
        );
        std::fs::write(&claude, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        Fixture { _tmp: tmp, dir, home, claude }
    }

    fn harden(&self) -> String {
        let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(["harden", "src/target.rs", "--gate", PASSING])
            .current_dir(&self.dir)
            .env("HOME", &self.home)
            .env("HEXA_HOME", self.home.join(".hexa"))
            .env("HEXA_PROJECT_ROOT", &self.dir)
            .env("CLAUDE_PROJECT_DIR", &self.dir)
            .env("HEXA_CLAUDE_BINARY", &self.claude)
            .env_remove("HEXA_EVENTS")
            .env_remove("HEXA_TASK")
            .env_remove("HEXA_INTERNAL")
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
    }

    fn deferred(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join(".hexa/harden/deferred.md")).ok()
    }
}

const TWO: &str = r#"{"findings":[{"title":"bug-a","location":"src/target.rs:1","description":"add overflows","lens":"edges"},{"title":"bug-b","location":"src/target.rs:1 add","description":"negative input","lens":"edges"}]}"#;

/// The refuted candidate is listed with the reason that refuted it, and the
/// confirmed one that was not fixed is listed with why.
#[test]
fn the_record_lists_the_refuted_with_their_reason_and_the_unfixed() {
    let f = Fixture::new(TWO);
    let said = f.harden();
    let d = f.deferred().unwrap_or_else(|| panic!("no .hexa/harden/deferred.md:\n{said}"));
    assert!(d.contains("bug-b") && d.contains("REFUTE-REASON"), "the refuted claim and its reason:\n{d}");
    assert!(d.contains("bug-a"), "the confirmed claim that was not fixed:\n{d}");
    assert!(said.contains("deferred.md"), "the run says where the record is:\n{said}");
}

/// A run that left nothing still writes the record, and says so.
#[test]
fn a_run_that_left_nothing_writes_the_record_and_says_so() {
    let f = Fixture::new(r#"{"findings":[]}"#);
    let said = f.harden();
    let d = f.deferred().unwrap_or_else(|| panic!("no .hexa/harden/deferred.md:\n{said}"));
    assert!(d.to_lowercase().contains("nothing deferred"), "{d}");
}
