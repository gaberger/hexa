//! `hexa ask`: an agent puts a question to the person where the hexa panel
//! shows it, with the options as buttons; the person's answer is recorded.
//! The asks live in `.hexa/asks.jsonl` of the checkout, append-only.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

fn hexa(dir: &Path, args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir.join("home"))
        .env("HEXA_HOME", dir.join("home/.hexa"))
        .env("NO_COLOR", "1")
        .output()
        .expect("hexa runs");
    (
        o.status.success(),
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
    )
}

fn project() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(t.path().join(".hexa")).unwrap();
    std::fs::create_dir_all(t.path().join("home/.hexa")).unwrap();
    assert!(Command::new("git").args(["init", "-q"]).current_dir(t.path()).status().unwrap().success());
    t
}

fn open(dir: &Path) -> Vec<Value> {
    let (ok, out) = hexa(dir, &["ask", "list", "--json"]);
    assert!(ok, "{out}");
    let line = out.lines().rev().find(|l| l.starts_with('[')).unwrap_or_else(|| panic!("no JSON list: {out}"));
    serde_json::from_str::<Vec<Value>>(line).unwrap()
}

#[test]
fn an_ask_with_options_is_listed_for_the_panel_until_it_is_answered() {
    let t = project();
    let d = t.path();
    let (ok, out) = hexa(
        d,
        &[
            "ask", "add", "push-main",
            "--question", "Push the 5 commits on main to github?",
            "--option", "Push=git push github main",
            "--option", "Not yet=",
        ],
    );
    assert!(ok, "{out}");
    let asks = open(d);
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["id"], "push-main");
    assert_eq!(asks[0]["question"], "Push the 5 commits on main to github?");
    assert_eq!(asks[0]["options"][0]["label"], "Push");
    assert_eq!(asks[0]["options"][0]["command"], "git push github main");
    assert_eq!(asks[0]["options"][1]["label"], "Not yet");
    assert_eq!(asks[0]["options"][1]["command"], "");

    let (ok, out) = hexa(d, &["ask", "answer", "push-main", "Push", "--by", "Gary"]);
    assert!(ok, "{out}");
    assert!(out.contains("git push github main"), "the answer prints the command it chose: {out}");
    assert!(open(d).is_empty(), "an answered ask is no longer open");
    let log = std::fs::read_to_string(d.join(".hexa/asks.jsonl")).unwrap();
    assert!(log.contains("\"answer\"") && log.contains("Gary"), "the answer is recorded with who gave it: {log}");
}

#[test]
fn an_answer_that_names_no_option_or_no_open_ask_is_refused() {
    let t = project();
    let d = t.path();
    assert!(hexa(d, &["ask", "add", "q1", "--question", "Which?", "--option", "A=", "--option", "B="]).0);
    let (ok, out) = hexa(d, &["ask", "answer", "q1", "C"]);
    assert!(!ok, "C is not an option: {out}");
    assert!(out.contains("A") && out.contains("B"), "names the options: {out}");
    assert_eq!(open(d).len(), 1, "still open");
    let (ok, out) = hexa(d, &["ask", "answer", "nope", "A"]);
    assert!(!ok, "no such ask: {out}");
}

#[test]
fn asking_again_under_the_same_id_replaces_the_open_question() {
    let t = project();
    let d = t.path();
    assert!(hexa(d, &["ask", "add", "q", "--question", "First?", "--option", "Yes="]).0);
    assert!(hexa(d, &["ask", "add", "q", "--question", "Second?", "--option", "Yes="]).0);
    let asks = open(d);
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0]["question"], "Second?");
}

#[test]
fn an_ask_needs_a_question_and_at_least_one_option() {
    let t = project();
    let d = t.path();
    assert!(!hexa(d, &["ask", "add", "q", "--question", "Which?"]).0, "no options");
    assert!(!hexa(d, &["ask", "add", "q", "--question", "", "--option", "A="]).0, "empty question");
    assert!(open(d).is_empty());
}

/// An ask whose work got done another way is withdrawn, with why: it leaves
/// the panel, and no answer is handed to anyone.
#[test]
fn a_withdrawn_ask_is_no_longer_open_and_cannot_be_answered() {
    let t = project();
    let d = t.path();
    assert!(hexa(d, &["ask", "add", "q", "--question", "Amend it?", "--option", "Open the edit=hexa spec amend X"]).0);
    assert!(hexa(d, &["ask", "add", "r", "--question", "Other?", "--option", "Yes="]).0);
    let (ok, out) = hexa(d, &["ask", "withdraw", "q", "--why", "recorded already (cfab652)"]);
    assert!(ok, "{out}");
    let open_ids: Vec<String> = open(d).iter().map(|a| a["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(open_ids, ["r"], "only the withdrawn one leaves");
    assert!(!hexa(d, &["ask", "answer", "q", "Open the edit"]).0, "a withdrawn ask takes no answer");
    let log = std::fs::read_to_string(d.join(".hexa/asks.jsonl")).unwrap();
    assert!(log.contains("withdrawn") && log.contains("cfab652"), "recorded with why: {log}");
    assert!(!hexa(d, &["ask", "withdraw", "nope", "--why", "x"]).0, "no such open ask");
    assert!(!hexa(d, &["ask", "withdraw", "r", "--why", " "]).0, "a reason is required");
}
