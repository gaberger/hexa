//! `hexa release status` names, for an open ADR, the command that closes it.
//! Once some of a spec's scenarios are bound to sealed tests, that command is
//! never `hexa spec tests`: it would regenerate the sealed file.

use std::process::Command;

#[test]
fn a_partly_sealed_spec_is_never_sent_back_to_spec_tests() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    for dir in ["docs/adrs", "docs/specs", "home/.hexa"] {
        std::fs::create_dir_all(d.join(dir)).unwrap();
    }
    std::fs::write(
        d.join("docs/adrs/ADR-2612031602-x.md"),
        "# ADR-2612031602: X\n\n**Status:** Accepted\n**Date:** 2026-12-03\n**Release:** 26.12.2\n\n## Decision\n\n1. **X.** Y.\n",
    )
    .unwrap();
    // The real spec, with its last four scenarios unbound: some bound, some not.
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/specs/ADR-2612031602.json")).unwrap();
    let mut spec: serde_json::Value = serde_json::from_str(&text).unwrap();
    let scenarios = spec["specs"].as_array_mut().unwrap();
    let n = scenarios.len();
    for s in &mut scenarios[n - 4..] {
        s.as_object_mut().unwrap().remove("test");
    }
    std::fs::write(d.join("docs/specs/ADR-2612031602.json"), serde_json::to_string_pretty(&spec).unwrap()).unwrap();
    let git = |a: &[&str]| assert!(Command::new("git").args(a).current_dir(d).status().unwrap().success());
    git(&["init", "-q"]);
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["release", "status", "26.12.2", "--json"])
        .current_dir(d)
        .env("HOME", d.join("home"))
        .env("HEXA_HOME", d.join("home/.hexa"))
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "{out}{}", String::from_utf8_lossy(&o.stderr));
    assert!(out.contains("scenarios have no test"), "the missing tests are named: {out}");
    assert!(!out.contains("spec tests"), "never a regeneration: {out}");
}
