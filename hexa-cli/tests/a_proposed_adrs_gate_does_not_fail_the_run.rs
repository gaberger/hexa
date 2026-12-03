//! A Proposed ADR's gate is run and reported, and a failing one does not fail
//! `hexa adr gates`: proposed means not yet required. On 2026-12-03 an ADR
//! returned to Proposed (nothing built, its work waiting behind older ADRs)
//! still failed CI on main, because the run judged every gate alike.
//!
//! Ids are assembled at run time: the citation checker scans source, and a
//! literal id here would claim a decision exists.

use std::path::Path;
use std::process::Command;

fn gates(root: &Path, extra: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["adr", "gates"])
        .args(extra)
        .current_dir(root)
        .env("HEXA_OUTPUT", "text")
        .env("NO_COLOR", "1")
        .output()
        .expect("run hexa");
    (
        out.status.code().unwrap_or(-1),
        format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)),
    )
}

/// A project with one ADR of `status` whose gate fails.
fn one_failing(status: &str) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let id = format!("ADR-{}", 2701020000u64);
    let title = format!("{}{}", status[..1].to_uppercase(), &status[1..]);
    std::fs::create_dir_all(d.path().join("docs/adrs")).unwrap();
    std::fs::write(
        d.path().join(format!("docs/adrs/{id}-later.md")),
        format!(
            "---\nid: {id}\nstatus: {status}\ndate: 2027-01-02\n---\n# {id}: Later\n\n**Status:** {title}\n**Date:** 2027-01-02\n\n## Decision\n\n1. **x** y.\n\n## Gate\n\n`printf 'test result: FAILED. 0 passed; 1 failed'; false`\n"
        ),
    )
    .unwrap();
    d
}

#[test]
fn a_proposed_adrs_failing_gate_is_reported_and_does_not_fail_the_run() {
    let d = one_failing("proposed");
    for extra in [&[][..], &["--ci"][..]] {
        let (code, out) = gates(d.path(), extra);
        assert_eq!(code, 0, "a proposed ADR is not yet required ({extra:?}):\n{out}");
        assert!(out.contains("proposed"), "it is reported as proposed, not hidden:\n{out}");
        assert!(out.contains("1 proposed"), "the summary counts it:\n{out}");
    }
}

#[test]
fn an_accepted_adrs_failing_gate_still_fails_the_run() {
    let d = one_failing("accepted");
    let (code, out) = gates(d.path(), &["--ci"]);
    assert_ne!(code, 0, "an accepted ADR's gate is required:\n{out}");
}
