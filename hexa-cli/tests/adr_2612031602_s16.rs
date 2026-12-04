//! ADR-2612031602 S16: a new ADR starts unscheduled. An ADR written as
//! `hexa design adr` writes one (front matter, `**Status:** Proposed`, no
//! release) and then accepted with `hexa adr accept` has no `**Release:**`
//! line, and `hexa release status` puts it in no release.
//!
//! This held before ADR-2612031602 was built (nothing ever wrote the line),
//! so its test could not be red first: it is bound with `hexa spec guard`.

use std::path::Path;
use std::process::Command;

fn hexa(dir: &Path, args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(args)
        .current_dir(dir)
        .env("HOME", dir.join("home"))
        .env("HEXA_HOME", dir.join("home/.hexa"))
        .env("HEXA_NO_CLAUDE_MODS", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("HEXA_PERSON")
        .env("NO_COLOR", "1")
        .output()
        .expect("hexa runs");
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn s16_a_new_adr_accepted_has_no_release_line() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    for dir in ["docs/adrs", "docs/workplans", "home/.hexa", ".hexa"] {
        std::fs::create_dir_all(d.join(dir)).unwrap();
    }
    std::fs::write(d.join(".gitignore"), "home/\n").unwrap();
    let id = format!("ADR-{}", "2701050000");
    let rel = format!("docs/adrs/{id}-a-new-decision.md");
    std::fs::write(
        d.join(&rel),
        format!(
            "---\nid: {id}\nstatus: proposed\ndate: 2027-01-05\n---\n# {id}: A new decision\n\n**Status:** Proposed\n**Date:** 2027-01-05\n\n\
             ## Context\n\nX.\n\n## Decision\n\n1. **It holds (constraint).** Y.\n\n## Consequences\n\nZ.\n"
        ),
    )
    .unwrap();
    // Another ADR names the release, so it exists to be asked about.
    std::fs::write(
        d.join("docs/adrs/ADR-2701040000-scheduled.md"),
        "# ADR-2701040000: Scheduled\n\n**Status:** Accepted\n**Date:** 2027-01-04\n**Release:** 26.12.2\n\n## Decision\n\n1. **X (constraint).** Y.\n",
    )
    .unwrap();
    git(d, &["init", "-q", "-b", "main"]);
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "init"]);
    git(d, &["tag", "v26.12.1"]);

    let (code, out) = hexa(d, &["adr", "accept", &id, "-r", "it is decided", "--by", "a reviewer"]);
    assert_eq!(code, 0, "{out}");
    let text = std::fs::read_to_string(d.join(&rel)).unwrap();
    assert!(text.contains("**Status:** Accepted"), "accepted:\n{text}");
    assert!(!text.contains("**Release:**"), "a new ADR names no release:\n{text}");

    let (code, out) = hexa(d, &["release", "status", "26.12.2", "--json"]);
    assert_eq!(code, 0, "{out}");
    let line = out.lines().rev().find(|l| l.trim_start().starts_with('{')).unwrap_or_else(|| panic!("no JSON: {out}"));
    let v: serde_json::Value = serde_json::from_str(line).unwrap();
    for key in ["done", "open"] {
        let held = v[key].as_array().unwrap_or_else(|| panic!("no {key}: {v}")).iter().any(|x| x.to_string().contains(&id));
        assert!(!held, "an unscheduled ADR is in no release ({key}): {v}");
    }
}
