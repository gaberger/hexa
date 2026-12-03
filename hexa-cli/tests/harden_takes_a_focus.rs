//! `hexa harden --focus` (ADR-2611152035 §5, P5): the operator names what to
//! look for, as text or as a stored lesson (`--focus lesson:<key>`), and the
//! hunt runs that one check in place of the default lenses. Verify and the
//! gate are kept.
//!
//! A fake `claude` writes every prompt it is given to a log and answers each
//! with no findings.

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

const ANSWER: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"{\"findings\":[]}","model":"fake-model","usage":{"input_tokens":1,"output_tokens":1}}"#;

struct Fixture {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
    claude: PathBuf,
    log: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work");
        let home = tmp.path().join("home");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join(".gitignore"), ".hexa/\n").unwrap();
        std::fs::write(dir.join("src/target.rs"), "pub fn at(v: &[i32], i: usize) -> i32 { v[i] }\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        // One file per call: the hunt lenses run in parallel, and a long prompt
        // appended to a shared file goes out in several writes that interleave.
        let log = tmp.path().join("prompts");
        std::fs::create_dir_all(&log).unwrap();
        let claude = tmp.path().join("fake-claude");
        std::fs::write(
            &claude,
            format!(
                "#!/bin/sh\ncase \"$1\" in --help) echo '--permission-mode <mode> (choices: \"dontAsk\")'; exit 0;; esac\nprintf '%s\\n' \"$*\" > \"$(mktemp '{}/call.XXXXXX')\"\ncat <<'EOF_BODY'\n{ANSWER}\nEOF_BODY\n",
                log.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        Fixture { _tmp: tmp, dir, home, claude, log }
    }

    fn hexa(&self, args: &[&str]) -> (i32, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(args)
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
        (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
    }

    /// The hunt prompts the fake was given.
    fn hunts(&self) -> Vec<String> {
        std::fs::read_dir(&self.log)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .filter(|p| p.contains("adversarial code reviewer"))
            .collect()
    }
}

/// Without a focus the four default lenses hunt.
#[test]
fn without_a_focus_the_default_lenses_hunt() {
    let f = Fixture::new();
    let (code, out) = f.hexa(&["harden", "src/target.rs", "--gate", PASSING]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(f.hunts().len(), 4, "{out}");
}

/// A focus in words is the one check the hunt runs.
#[test]
fn a_focus_in_words_is_the_one_check_the_hunt_runs() {
    let f = Fixture::new();
    let (code, out) = f.hexa(&["harden", "src/target.rs", "--gate", PASSING, "--focus", "FOCUS-WORDS: an index taken from input without a bounds check"]);
    assert_eq!(code, 0, "{out}");
    let hunts = f.hunts();
    assert_eq!(hunts.len(), 1, "one check, not the default lenses: {hunts:#?}\n{out}");
    assert!(hunts[0].contains("FOCUS-WORDS"), "{}", hunts[0]);
}

/// `--focus lesson:<key>` hunts for what the stored lesson says.
#[test]
fn a_focus_on_a_lesson_hunts_for_what_the_lesson_says() {
    let f = Fixture::new();
    let (code, out) = f.hexa(&["memory", "store", "lesson:bounds", "LESSON-TEXT: every index from input is checked against the length"]);
    assert_eq!(code, 0, "{out}");
    let (code, out) = f.hexa(&["harden", "src/target.rs", "--gate", PASSING, "--focus", "lesson:bounds"]);
    assert_eq!(code, 0, "{out}");
    let hunts = f.hunts();
    assert_eq!(hunts.len(), 1, "{hunts:#?}\n{out}");
    assert!(hunts[0].contains("LESSON-TEXT"), "{}", hunts[0]);
}

/// A focus on a lesson that is not stored is refused before anything is
/// asked, and the refusal names the key.
#[test]
fn a_focus_on_a_lesson_not_stored_is_refused() {
    let f = Fixture::new();
    let (code, out) = f.hexa(&["harden", "src/target.rs", "--gate", PASSING, "--focus", "lesson:nowhere"]);
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("lesson:nowhere"), "{out}");
    assert!(f.hunts().is_empty(), "nothing was asked: {:#?}", f.hunts());
}
