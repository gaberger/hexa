//! Every group harden fixes leaves something behind that outlives the run
//! (ADR-2611152035 §3, P3). In order of preference: a rule a pattern can find
//! the class with, kept only when it fires on the code before the fix and not
//! on the code after it; otherwise a lesson in project memory. A group fixed
//! with nothing left behind is reported as a gap.
//!
//! A fake `claude` answers the hunt with two findings of one cause, groups
//! them, confirms both, fixes the group by renaming `BADCALL(` to `GOODCALL(`,
//! and answers the leave-behind call with what each test gives.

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

fn answer(inner: &str) -> String {
    serde_json::json!({ "type": "result", "subtype": "success", "is_error": false, "result": inner, "model": "fake-model",
        "usage": { "input_tokens": 1, "output_tokens": 1 } })
    .to_string()
}

const HUNT: &str = r#"{"findings":[{"title":"race-one","location":"src/target.rs:1","description":"applied without a guard","lens":"concurrency"},{"title":"race-two","location":"src/target.rs:2","description":"applied without a guard","lens":"concurrency"}]}"#;
const GROUPS: &str = r#"{"clusters":[{"cause":"an async result applied without a guard","findings":[0,1]}]}"#;

struct Fixture {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
    claude: PathBuf,
}

impl Fixture {
    /// `leave` is the leave-behind call's answer.
    fn new(leave: &str) -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work");
        let home = tmp.path().join("home");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join(".gitignore"), ".hexa/\n").unwrap();
        std::fs::write(dir.join("src/target.rs"), "pub fn a() -> i32 { BADCALL(1) }\npub fn b() -> i32 { BADCALL(2) }\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        let claude = tmp.path().join("fake-claude");
        let script = format!(
            "#!/bin/sh\n\
             case \"$1\" in --help) echo '--permission-mode <mode> (choices: \"dontAsk\")'; exit 0;; esac\n\
             case \"$*\" in\n\
             *'adversarial code reviewer'*) cat <<'EOF_A'\n{hunt}\nEOF_A\n;;\n\
             *'by root cause'*) cat <<'EOF_G'\n{groups}\nEOF_G\n;;\n\
             *'SKEPTICALLY verify'*) cat <<'EOF_C'\n{real}\nEOF_C\n;;\n\
             *'outlives this run'*) cat <<'EOF_L'\n{leave}\nEOF_L\n;;\n\
             *'share one root cause'*) sed -i 's/BADCALL(/GOODCALL(/g' src/target.rs; cat <<'EOF_F'\n{done}\nEOF_F\n;;\n\
             *) cat <<'EOF_D'\n{done}\nEOF_D\n;;\n\
             esac\n",
            hunt = answer(HUNT),
            groups = answer(GROUPS),
            real = answer(r#"{"is_real":true,"reasoning":"it is real"}"#),
            leave = answer(leave),
            done = answer("done"),
        );
        std::fs::write(&claude, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        Fixture { _tmp: tmp, dir, home, claude }
    }

    fn hexa(&self, args: &[&str]) -> String {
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
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
    }

    fn harden(&self) -> String {
        self.hexa(&["harden", "src/target.rs", "--gate", PASSING])
    }

    fn proposed_rules(&self) -> Option<String> {
        std::fs::read_to_string(self.dir.join(".hexa/harden/proposed-rules.toml")).ok()
    }

    fn lesson(&self, key: &str) -> String {
        self.hexa(&["memory", "get", key])
    }
}

fn leave(pattern: &str) -> String {
    serde_json::json!({
        "rule": { "id": "no-unguarded-apply", "message": "RULE-MESSAGE: guard the apply", "file_patterns": [".rs"], "violation_patterns": [pattern] },
        "lesson": { "key": "lesson:async-guard", "text": "LESSON-TEXT: guard every async apply" }
    })
    .to_string()
}

/// A rule that fires on the code before the fix and not after it is kept, as
/// a proposal, and the lesson it makes unnecessary is not stored.
#[test]
fn a_rule_that_fires_before_and_not_after_is_kept() {
    let f = Fixture::new(&leave("BADCALL("));
    let said = f.harden();
    assert!(std::fs::read_to_string(f.dir.join("src/target.rs")).unwrap().contains("GOODCALL("), "the group was fixed:\n{said}");
    let rules = f.proposed_rules().unwrap_or_else(|| panic!("no proposed rule:\n{said}"));
    assert!(rules.contains("no-unguarded-apply") && rules.contains("BADCALL("), "{rules}");
    assert!(rules.contains("[[adr_rules]]"), "the proposal is in the rules file's own form:\n{rules}");
    assert!(said.contains("proposed-rules.toml"), "the run says where the proposal is:\n{said}");
    assert!(!f.lesson("lesson:async-guard").contains("LESSON-TEXT"), "a kept rule makes the lesson unnecessary");
}

/// A rule that still fires on the fixed code is dropped, and the lesson is
/// stored in project memory instead.
#[test]
fn a_rule_that_fires_after_the_fix_is_dropped_and_the_lesson_is_stored() {
    let f = Fixture::new(&leave("GOODCALL("));
    let said = f.harden();
    let rules = f.proposed_rules().unwrap_or_default();
    assert!(!rules.contains("GOODCALL("), "a rule that fires on fixed code is not proposed:\n{rules}");
    assert!(said.contains("dropped"), "the run says the rule was dropped:\n{said}");
    assert!(f.lesson("lesson:async-guard").contains("LESSON-TEXT"), "the lesson is stored:\n{said}");
}

/// A group fixed with neither a rule nor a lesson is reported as a gap.
#[test]
fn a_group_that_leaves_nothing_is_reported_as_a_gap() {
    let f = Fixture::new(r#"{"rule":null,"lesson":null}"#);
    let said = f.harden();
    assert!(said.contains("left nothing behind"), "the gap is reported:\n{said}");
}
