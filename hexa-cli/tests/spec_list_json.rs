//! `hexa spec list --json`: each spec with whether its acceptance holds, so
//! the hexa panel can offer a re-acceptance for a spec that changed after it
//! was accepted. The panel listed only never-accepted specs, and a changed
//! one had no Accept button anywhere.

use std::process::Command;

use serde_json::Value;

fn list(dir: &std::path::Path) -> Vec<Value> {
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["spec", "list", "--json"])
        .current_dir(dir)
        .env("HOME", dir.join("home"))
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(o.status.success(), "{out}{}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_str(out.lines().rev().find(|l| l.starts_with('[')).unwrap_or_else(|| panic!("no JSON: {out}"))).unwrap()
}

#[test]
fn each_spec_says_whether_its_acceptance_holds() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    std::fs::create_dir_all(d.join("docs/specs")).unwrap();
    std::fs::create_dir_all(d.join("home")).unwrap();
    assert!(Command::new("git").args(["init", "-q"]).current_dir(d).status().unwrap().success());
    let spec = |id: &str| {
        serde_json::json!({"adr": id, "feature": "f", "description": "d", "specs": [
            {"id": "S01", "decision": ["§1"], "kind": "example", "description": "x", "given": "g", "when": "w", "then": "t"}
        ]})
    };
    for id in ["ADR-1", "ADR-2", "ADR-3"] {
        std::fs::write(d.join(format!("docs/specs/{id}.json")), spec(id).to_string()).unwrap();
    }
    for id in ["ADR-2", "ADR-3"] {
        let o = Command::new(env!("CARGO_BIN_EXE_hexa")).args(["spec", "accept", id, "--by", "Gary"]).current_dir(d).env("HOME", d.join("home")).output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    }
    // ADR-3 changes after its acceptance.
    let p = d.join("docs/specs/ADR-3.json");
    let mut j: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    j["specs"][0]["then"] = "something else".into();
    std::fs::write(&p, j.to_string()).unwrap();

    let got = list(d);
    let state = |id: &str| got.iter().find(|s| s["adr"] == id).map(|s| s["acceptance"].clone()).unwrap_or_else(|| panic!("{id} in {got:?}"));
    assert_eq!(state("ADR-1"), "none");
    assert_eq!(state("ADR-2"), "holds");
    assert_eq!(state("ADR-3"), "stale");
    let s3 = got.iter().find(|s| s["adr"] == "ADR-3").unwrap();
    assert_eq!(s3["accepted_by"], "Gary");
    assert_eq!(s3["scenarios"], 1);
}
