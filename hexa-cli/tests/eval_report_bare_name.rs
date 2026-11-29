//! `hexa eval report <file>` with no `--against` compares the file with the
//! run before it. Named by a bare file name from inside `.hexa/evals/`, the
//! file's `parent()` is `Some("")`; listing `""` fails, was read as no
//! results, and the report printed no comparison and no error.

use std::process::Command;

#[test]
fn report_of_a_bare_file_name_still_compares_with_the_previous_run() {
    let repo = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    assert!(Command::new("git").args(["init", "-q"]).current_dir(repo.path()).status().unwrap().success());
    let evals = repo.path().join(".hexa/evals");
    std::fs::create_dir_all(&evals).unwrap();
    let file = |outcome: bool| {
        serde_json::json!({ "schema": 1, "model": "m", "hexa": "h", "started": "t", "rows": [
            { "scenario": "small-fix", "outcome": outcome, "process": 0.0, "bypasses": 0,
              "refusals": 0, "turns": 5, "cost_usd": 0.1, "stop": "success" } ] })
        .to_string()
    };
    std::fs::write(evals.join("20261101T000000Z-m.json"), file(false)).unwrap();
    std::fs::write(evals.join("20261102T000000Z-m.json"), file(true)).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["eval", "report", "20261102T000000Z-m.json"])
        .current_dir(&evals)
        .env("HEXA_HOME", home.path())
        .env("HEXA_NO_CLAUDE_MODS", "1")
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{text}");
    assert!(text.contains("compared with") && text.contains("20261101T000000Z-m.json"), "{text}");
    assert!(text.contains("pass (was fail)"), "{text}");
}
