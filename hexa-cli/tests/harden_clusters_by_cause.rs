//! Harden groups confirmed findings by cause before it fixes them
//! (ADR-2611152035 §2, P2): one call groups them, and a group of two or more
//! is fixed as one unit, asked for the shared change and a regression test per
//! finding. A singleton is fixed as before. An unusable grouping falls back to
//! one unit per finding, so a bad answer never drops a finding.
//!
//! A fake `claude` logs every prompt. It answers the hunt with four findings,
//! confirms each, answers the grouping call with the groups given, and edits
//! nothing when asked to fix.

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

fn findings(titles: &[&str]) -> String {
    let fs: Vec<_> = titles
        .iter()
        .enumerate()
        .map(|(i, t)| serde_json::json!({ "title": t, "location": format!("src/target.rs:{}", i + 1), "description": format!("{t} is wrong"), "lens": "edges" }))
        .collect();
    serde_json::json!({ "findings": fs }).to_string()
}

struct Fixture {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
    claude: PathBuf,
    log: PathBuf,
}

impl Fixture {
    /// `groups` is the grouping call's answer.
    fn new(titles: &[&str], groups: &str) -> Fixture {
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
        let log = tmp.path().join("prompts.log");
        let claude = tmp.path().join("fake-claude");
        let script = format!(
            "#!/bin/sh\n\
             case \"$1\" in --help) echo '--permission-mode <mode> (choices: \"dontAsk\")'; exit 0;; esac\n\
             printf '%s\\n====\\n' \"$*\" >> '{log}'\n\
             case \"$*\" in\n\
             *'adversarial code reviewer'*) cat <<'EOF_A'\n{hunt}\nEOF_A\n;;\n\
             *'by root cause'*) cat <<'EOF_G'\n{groups}\nEOF_G\n;;\n\
             *'SKEPTICALLY verify'*) cat <<'EOF_C'\n{real}\nEOF_C\n;;\n\
             *) cat <<'EOF_D'\n{done}\nEOF_D\n;;\n\
             esac\n",
            log = log.display(),
            hunt = answer(&findings(titles)),
            groups = answer(groups),
            real = answer(r#"{"is_real":true,"reasoning":"it is real"}"#),
            done = answer("I looked and changed nothing"),
        );
        std::fs::write(&claude, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        Fixture { _tmp: tmp, dir, home, claude, log }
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

    fn prompts(&self, marker: &str) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .split("\n====\n")
            .filter(|p| p.contains(marker))
            .map(str::to_string)
            .collect()
    }

    /// The fix prompts: every fix, alone or for a group, is told hexa commits it.
    fn fixes(&self) -> Vec<String> {
        self.prompts("Do not commit; hexa gates")
    }
}

const FOUR: &[&str] = &["race-one", "race-two", "race-three", "bounds"];

/// Three findings of one cause and one other: two fix units, and the group's
/// unit names all three and asks for one shared change.
#[test]
fn three_of_one_cause_and_one_other_are_two_fix_units() {
    let f = Fixture::new(FOUR, r#"{"clusters":[{"cause":"CAUSE-WORDS: an async result applied without a guard","findings":[0,1,2]},{"cause":"an index unchecked","findings":[3]}]}"#);
    let said = f.harden();
    assert_eq!(f.prompts("by root cause").len(), 1, "one grouping call:\n{said}");
    let fixes = f.fixes();
    assert_eq!(fixes.len(), 2, "two fix units, not four:\n{said}\n{fixes:#?}");
    let group = fixes.iter().find(|p| p.contains("race-one")).unwrap_or_else(|| panic!("no unit for the group:\n{fixes:#?}"));
    assert!(group.contains("race-two") && group.contains("race-three"), "the group's unit names every member:\n{group}");
    assert!(group.contains("CAUSE-WORDS"), "the group's unit names the shared cause:\n{group}");
    assert!(group.contains("shared change"), "the group's unit asks for one shared change:\n{group}");
    assert!(!group.contains("bounds"), "the singleton is its own unit:\n{group}");
}

/// A grouping that leaves a finding out, or names one twice, is not used:
/// every finding is fixed on its own.
#[test]
fn an_unusable_grouping_falls_back_to_one_unit_per_finding() {
    let f = Fixture::new(FOUR, r#"{"clusters":[{"cause":"x","findings":[0,1]},{"cause":"y","findings":[1]}]}"#);
    let said = f.harden();
    assert_eq!(f.fixes().len(), 4, "every finding fixed alone:\n{said}");
}

/// One confirmed finding has nothing to group: no grouping call is made.
#[test]
fn a_single_finding_asks_no_grouping() {
    let f = Fixture::new(&["bounds"], r#"{"clusters":[]}"#);
    let said = f.harden();
    assert!(f.prompts("by root cause").is_empty(), "no grouping call for one finding:\n{said}");
    assert_eq!(f.fixes().len(), 1, "{said}");
}
