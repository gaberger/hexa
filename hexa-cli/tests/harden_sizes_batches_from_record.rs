//! The size of harden's fix batches follows the model's record on this
//! project (ADR-2611152035 §6, P6): a model whose fixes passed the gate first
//! time gets larger batches under `--fast-gate`, up to the whole pool, and one
//! whose fixes failed gets smaller ones, down to one. No record keeps today's
//! default, one batch; an explicit `--batch` wins. The record and the decision
//! are printed in the run's opening lines.
//!
//! The record is `.hexa/harden/record.jsonl`, one line per run, keyed by model
//! and verb; a run with no `--model` is keyed `default`. A fake `claude`
//! answers the hunt with four findings, confirms each, and fixes each by
//! appending a line to the target. The full gate logs each run.

use std::path::{Path, PathBuf};
use std::process::Command;

const PASSING: &str = "echo 'test result: ok. 1 passed; 0 failed; 0 ignored'";

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@x",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

fn answer(inner: &str) -> String {
    serde_json::json!({ "type": "result", "subtype": "success", "is_error": false, "result": inner, "model": "fake-model",
        "usage": { "input_tokens": 1, "output_tokens": 1 } })
    .to_string()
}

fn findings() -> String {
    let fs: Vec<_> = ["one", "two", "three", "four"]
        .iter()
        .enumerate()
        .map(|(i, t)| serde_json::json!({ "title": format!("bug-{t}"), "location": format!("src/target.rs:{}", i + 1), "description": format!("{t} is wrong"), "lens": "edges" }))
        .collect();
    serde_json::json!({ "findings": fs }).to_string()
}

struct Fixture {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    home: PathBuf,
    claude: PathBuf,
}

impl Fixture {
    /// `record`: the lines of `.hexa/harden/record.jsonl`, or none.
    fn new(record: Option<&str>) -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("work");
        let home = tmp.path().join("home");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join(".gitignore"), ".hexa/\n").unwrap();
        std::fs::write(
            dir.join("src/target.rs"),
            "pub fn at(v: &[i32], i: usize) -> i32 { v[i] }\n",
        )
        .unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        if let Some(lines) = record {
            std::fs::create_dir_all(dir.join(".hexa/harden")).unwrap();
            std::fs::write(dir.join(".hexa/harden/record.jsonl"), lines).unwrap();
        }
        let count = tmp.path().join("count");
        let claude = tmp.path().join("fake-claude");
        let script = format!(
            "#!/bin/sh\n\
             case \"$1\" in --help) echo '--permission-mode <mode> (choices: \"dontAsk\")'; exit 0;; esac\n\
             case \"$*\" in\n\
             *'adversarial code reviewer'*) cat <<'EOF_A'\n{hunt}\nEOF_A\n;;\n\
             *'SKEPTICALLY verify'*) cat <<'EOF_C'\n{real}\nEOF_C\n;;\n\
             *'Do not commit; hexa gates'*) n=$(cat '{count}' 2>/dev/null || echo 0); n=$((n+1)); echo $n > '{count}'; \
             echo \"// fix $n\" >> '{target}'; cat <<'EOF_F'\n{fixed}\nEOF_F\n;;\n\
             *) cat <<'EOF_D'\n{done}\nEOF_D\n;;\n\
             esac\n",
            count = count.display(),
            target = dir.join("src/target.rs").display(),
            hunt = answer(&findings()),
            real = answer(r#"{"is_real":true,"reasoning":"it is real"}"#),
            fixed = answer("fixed it"),
            done = answer("nothing to say"),
        );
        std::fs::write(&claude, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        Fixture {
            _tmp: tmp,
            dir,
            home,
            claude,
        }
    }

    fn harden(&self, extra: &[&str]) -> String {
        let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args([
                "harden",
                "src/target.rs",
                "--gate",
                PASSING,
                "--fast-gate",
                PASSING,
            ])
            .args(extra)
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
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    }
}

/// The size of each batch the run closed, from its verdict line
/// ("batches: 4 fixes green, ..."), in order.
fn batches(said: &str) -> Vec<usize> {
    let Some(at) = said.find("batches: ") else {
        return Vec::new();
    };
    let rest = &said[at + "batches: ".len()..];
    let rest = rest
        .split(" · ")
        .next()
        .unwrap_or("")
        .lines()
        .next()
        .unwrap_or("");
    rest.split(", ")
        .filter_map(|b| b.split_whitespace().next()?.parse().ok())
        .collect()
}

const PASSED: &str = r#"{"model":"default","verb":"harden","first_try_passed":4,"first_try_failed":0}
"#;
const FAILED: &str = r#"{"model":"default","verb":"harden","first_try_passed":0,"first_try_failed":4}
"#;

/// The ADR's gate: N first-time passes give a larger batch than N failures,
/// on the same fixture.
#[test]
fn first_time_passes_get_a_larger_batch_than_failures() {
    let good = Fixture::new(Some(PASSED)).harden(&[]);
    let bad = Fixture::new(Some(FAILED)).harden(&[]);
    let (g, b) = (batches(&good), batches(&bad));
    assert_eq!(
        g.iter().sum::<usize>(),
        4,
        "every fix batched after passes:\n{good}"
    );
    assert_eq!(
        b.iter().sum::<usize>(),
        4,
        "every fix batched after failures:\n{bad}"
    );
    assert!(
        g.iter().max() > b.iter().max(),
        "passes give the larger batch: {g:?} vs {b:?}\n{good}\n----\n{bad}"
    );
    assert_eq!(
        g,
        vec![4],
        "a record of passes is the whole pool in one batch:\n{good}"
    );
    assert_eq!(
        b,
        vec![1, 1, 1, 1],
        "a record of failures is batches of one:\n{bad}"
    );
}

/// The record and the batch it decided are printed in the run's first lines,
/// before the hunt starts.
#[test]
fn the_record_and_the_decision_are_printed_in_the_opening_lines() {
    let said = Fixture::new(Some(FAILED)).harden(&[]);
    let opening = said.lines().take(4).collect::<Vec<_>>().join("\n");
    assert!(
        opening.contains("0 of 4"),
        "the record's counts in the opening lines:\n{opening}\n----\n{said}"
    );
    assert!(
        opening.contains("first time"),
        "what the record counts, in the opening lines:\n{opening}"
    );
    assert!(
        opening.contains("batch"),
        "the decision it produced, in the opening lines:\n{opening}"
    );
}

/// No record: today's default, one batch for the whole pass.
#[test]
fn no_record_keeps_one_batch() {
    let said = Fixture::new(None).harden(&[]);
    assert_eq!(batches(&said), vec![4], "{said}");
}

/// An explicit --batch wins over the record.
#[test]
fn an_explicit_batch_wins_over_the_record() {
    let said = Fixture::new(Some(FAILED)).harden(&["--batch", "2"]);
    assert_eq!(batches(&said), vec![2, 2], "{said}");
}

/// The run adds its own line to the record: four fixes, each passing the
/// fast gate first time.
#[test]
fn the_run_adds_its_line_to_the_record() {
    let f = Fixture::new(None);
    let said = f.harden(&[]);
    let text = std::fs::read_to_string(f.dir.join(".hexa/harden/record.jsonl")).unwrap_or_default();
    let line: serde_json::Value =
        serde_json::from_str(text.lines().last().unwrap_or("{}")).unwrap();
    assert_eq!(line["model"], "default", "{text}\n{said}");
    assert_eq!(line["verb"], "harden", "{text}");
    assert_eq!(line["first_try_passed"], 4, "{text}\n{said}");
    assert_eq!(line["first_try_failed"], 0, "{text}");
}
