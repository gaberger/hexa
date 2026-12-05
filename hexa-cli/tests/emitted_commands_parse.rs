//! A command hexa prints for the person to run must be one hexa accepts.
//!
//! The hexa panel turns every emitted `command` into a button. On 2026-12-05
//! four of them were refused when pressed: `hexa loop gate 'cargo test --test
//! my_feature'` (a test that does not exist, presented as runnable), `hexa adr
//! accept <id>` (clap requires `--rationale`), `hexa adr show <id>` (no such
//! subcommand) and `hexa loop stage done   # under <id>` (a shell comment in
//! an argv). Each is checked here against the real clap definitions, by asking
//! the built binary for the help of the exact argv: an unknown verb or
//! argument is a usage error, and the Usage line names every required flag.
//! A value the person must fill in is written `<like this>`.
//!
//! Ids are assembled at run time: the citation checker scans source, and a
//! literal id here would claim a decision exists.

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

fn hexa(dir: &Path, args: &[&str]) -> (i32, String) {
    let home = dir.join(".test-home");
    std::fs::create_dir_all(&home).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(args)
        .current_dir(dir)
        .env("HOME", &home)
        .env("HEXA_HOME", home.join(".hexa"))
        .env("CLAUDE_PROJECT_DIR", dir)
        .env("HEXA_NO_CLAUDE_MODS", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("HEXA_PERSON")
        .env_remove("HEXA_TASK")
        .env_remove("HEXA_INTERNAL")
        .env("NO_COLOR", "1")
        .output()
        .expect("hexa runs");
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

/// Split a command line the way a POSIX shell would for plain words and
/// single- or double-quoted ones. `None` on an unclosed quote.
fn split(cmd: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = cmd.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some(q) if q == c => break,
                        Some(x) => cur.push(x),
                        None => return None,
                    }
                }
            }
            c if c.is_whitespace() => {
                if in_word {
                    out.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        out.push(cur);
    }
    Some(out)
}

/// Why `cmd` is not a command hexa accepts, or `None` when it is.
fn refused(cmd: &str) -> Option<String> {
    let Some(words) = split(cmd) else { return Some("an unclosed quote".into()) };
    if words.first().map(String::as_str) != Some("hexa") {
        return Some("it does not start with `hexa`".into());
    }
    if let Some(w) = words.iter().find(|w| w.starts_with('#')) {
        return Some(format!("a shell comment (`{w}`) is not an argument"));
    }
    let args: Vec<&str> = words[1..].iter().map(String::as_str).chain(["--help"]).collect();
    let dir = tempfile::tempdir().unwrap();
    let (code, out) = hexa(dir.path(), &args);
    if code != 0 {
        return Some(format!("clap refused it (exit {code}):\n{out}"));
    }
    // Every flag outside [brackets] on the Usage line is required.
    let usage = out.lines().find_map(|l| l.strip_prefix("Usage:"))?.to_string();
    let mut depth = 0i32;
    let mut required = Vec::new();
    for tok in usage.split_whitespace() {
        let opens = tok.matches('[').count() as i32;
        if depth == 0 && opens == 0 && tok.starts_with("--") {
            required.push(tok.trim_end_matches(']').to_string());
        }
        depth += opens - tok.matches(']').count() as i32;
    }
    for long in required {
        let short = out
            .lines()
            .find(|l| l.contains(&format!(", {long} ")) || l.trim_end().ends_with(&format!(", {long}")))
            .and_then(|l| l.trim_start().split(',').next())
            .map(str::to_string);
        let given = words.iter().any(|w| w == &long || w.starts_with(&format!("{long}=")) || short.as_deref().is_some_and(|s| w == s));
        if !given {
            return Some(format!("it lacks the required {long}:\n{out}"));
        }
    }
    None
}

fn assert_runs(what: &str, cmd: &str) {
    if let Some(why) = refused(cmd) {
        panic!("{what}: `{cmd}` is not a command hexa accepts: {why}");
    }
}

/// The oracle refuses what it should: an unknown verb, a missing required
/// flag and a shell comment. Without this, a check that accepted everything
/// would pass every test below.
#[test]
fn the_check_refuses_what_hexa_refuses() {
    let id = format!("ADR-{}", "2701070000");
    assert!(refused(&format!("hexa adr show {id}")).is_some(), "an unknown subcommand");
    assert!(refused("hexa nosuchverb").is_some(), "an unknown verb");
    assert!(refused(&format!("hexa adr accept {id}")).is_some(), "accept without --rationale");
    assert!(refused(&format!("hexa loop stage done   # under {id}")).is_some(), "a shell comment");
    assert!(refused("cargo test").is_some(), "not hexa");
    assert_runs("a control", &format!("hexa adr accept {id} -r '<why>'"));
    assert_runs("a control", &format!("hexa adr accept {id} --rationale because"));
    assert_runs("a control", "hexa loop stage done");
}

/// E1: with no gate recorded, the next step names `hexa loop gate` with a
/// placeholder for the command, never an invented test target.
#[test]
fn record_gate_names_a_placeholder_not_an_invented_test() {
    let n = hexa_cli::commands::status::next_step(&json!({}), None, &json!({}));
    assert_eq!(n["kind"], "record-gate", "{n}");
    let cmd = n["command"].as_str().unwrap_or_else(|| panic!("no command: {n}"));
    assert!(cmd.starts_with("hexa loop gate "), "{cmd}");
    assert!(cmd.contains('<') && cmd.contains('>'), "the test command is the person's to fill in: {cmd}");
    assert!(!cmd.contains("my_feature"), "no invented test target: {cmd}");
    assert_runs("record-gate", cmd);
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

fn write(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

/// E2: `hexa release status` names, for an ADR not yet accepted and for one
/// neither proposed nor accepted, a command hexa accepts.
#[test]
fn release_status_names_commands_hexa_accepts() {
    let d = tempfile::tempdir().unwrap();
    let r = d.path();
    let proposed = format!("ADR-{}", "2701070001");
    let superseded = format!("ADR-{}", "2701070002");
    write(r, ".gitignore", ".test-home/\n");
    for (id, status) in [(&proposed, "Proposed"), (&superseded, "Superseded")] {
        write(
            r,
            &format!("docs/adrs/{id}-a-decision.md"),
            &format!("# {id}: A decision\n\n**Status:** {status}\n**Date:** 2027-01-07\n**Release:** 26.12.2\n\n## Context\n\nx\n\n## Decision\n\n1. **It holds.** Always.\n\n## Consequences\n\nx\n"),
        );
    }
    git(r, &["init", "-q", "-b", "main"]);
    git(r, &["add", "-A"]);
    git(r, &["commit", "-qm", "two decisions"]);
    git(r, &["tag", "v26.12.1"]);

    let (code, out) = hexa(r, &["release", "status", "26.12.2", "--json"]);
    assert_eq!(code, 0, "{out}");
    let line = out.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or_else(|| panic!("no JSON: {out}"));
    let v: Value = serde_json::from_str(line).unwrap();
    let open = v["open"].as_array().unwrap_or_else(|| panic!("no open list: {v}"));
    for id in [&proposed, &superseded] {
        let o = open.iter().find(|o| o["adr"] == id.as_str()).unwrap_or_else(|| panic!("{id} is not open: {v}"));
        let cmd = o["command"].as_str().unwrap_or_default();
        assert!(cmd.contains(id.as_str()), "the command names the ADR: {o}");
        assert_runs(id, cmd);
    }
}

/// E3: a refused close-out names `hexa loop stage done` as a bare command,
/// and carries the ADR in its reason instead of a shell comment.
#[test]
fn a_refused_close_out_names_a_bare_stage_done_and_the_adr_in_its_reason() {
    use hexa_core::ports::supervisor::{guard_complete, AdrReading, Config, Delegation};
    let id = format!("ADR-{}", "2701070003");
    let base = AdrReading { id: id.clone(), status: "accepted".into(), ..Default::default() };
    let off = Config { delegate: Delegation { complete_adr: false, ..Config::default().delegate }, ..Config::default() };
    let unbuilt = AdrReading { unbuilt: vec!["F1".into()], ..base.clone() };
    let proposed = AdrReading { status: "proposed".into(), ..base.clone() };
    let cases = [(&off, &base), (&Config::default(), &unbuilt), (&Config::default(), &proposed), (&Config::default(), &base)];
    let mut checked = 0;
    for (cfg, a) in cases {
        let r = guard_complete(cfg, a).expect_err("each case is refused");
        if !r.command.contains("stage done") {
            continue;
        }
        assert_eq!(r.command, "hexa loop stage done", "{r:?}");
        assert!(r.reason.contains(&id), "the reason names the ADR: {r:?}");
        assert_runs("complete_adr refusal", &r.command);
        checked += 1;
    }
    assert_eq!(checked, cases.len(), "every case names stage done");
}
