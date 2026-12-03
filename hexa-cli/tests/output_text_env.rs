//! `HEXA_OUTPUT=text` keeps a verb's human output when stdout is a pipe.
//!
//! hexa prints JSON when stdout is not a terminal, so a program that runs a
//! verb for a person to read (hexa-panel's Run tab) got JSON. The variable
//! names the reader: `text` prints for a person, `json` for a program, and
//! unset keeps the terminal check. `--json` still wins over it.

use std::process::{Command, Stdio};

fn hexa(args: &[&str], output: Option<&str>) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
    c.args(args).current_dir(env!("CARGO_MANIFEST_DIR")).stdin(Stdio::null()).env_remove("HEXA_OUTPUT");
    if let Some(v) = output {
        c.env("HEXA_OUTPUT", v);
    }
    let out = c.output().expect("hexa runs");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn is_json(s: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(s.trim()).is_ok()
}

#[test]
fn piped_output_is_json_by_default() {
    let out = hexa(&["status"], None);
    assert!(is_json(&out), "piped hexa status prints JSON:\n{out}");
}

#[test]
fn hexa_output_text_prints_for_a_person_when_piped() {
    for verb in [&["status"][..], &["adr", "board"][..], &["agent", "list"][..]] {
        let out = hexa(verb, Some("text"));
        assert!(!out.trim().is_empty(), "{verb:?} printed something");
        assert!(!is_json(&out), "{verb:?} with HEXA_OUTPUT=text prints text, not JSON:\n{out}");
    }
}

#[test]
fn json_flag_wins_over_hexa_output_text() {
    let out = hexa(&["status", "--json"], Some("text"));
    assert!(is_json(&out), "--json is JSON whatever HEXA_OUTPUT says:\n{out}");
}

#[test]
fn hexa_output_json_is_json() {
    let out = hexa(&["status"], Some("json"));
    assert!(is_json(&out), "HEXA_OUTPUT=json prints JSON:\n{out}");
}
