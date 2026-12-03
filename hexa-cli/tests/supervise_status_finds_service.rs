//! `hexa supervise status` finds the service systemd runs. The unit gives the
//! service `StateDirectory=hexa-supervise`, so it keeps its pid and passes in
//! `$XDG_STATE_HOME/hexa-supervise` (by default `~/.local/state/...`). A
//! terminal has no `STATE_DIRECTORY`, and status used to read `~/.hexa/supervise`
//! instead, so it said "serving: no" beside a running service.

use std::path::Path;
use std::process::Command;

fn status(home: &Path, xdg_state: Option<&Path>) -> serde_json::Value {
    let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
    c.args(["supervise", "status", "--json"])
        .env("HOME", home)
        .env_remove("STATE_DIRECTORY")
        .env_remove("HEXA_SUPERVISE_STATE")
        .env_remove("HEXA_HOME")
        .env_remove("XDG_STATE_HOME")
        .current_dir(home);
    if let Some(x) = xdg_state {
        c.env("XDG_STATE_HOME", x);
    }
    let out = c.output().expect("hexa runs");
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stdout)))
}

/// A service's state folder holding this (live) process's pid.
fn serving_in(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("pid"), std::process::id().to_string()).unwrap();
}

#[test]
fn status_finds_the_service_in_the_default_state_home() {
    let home = tempfile::tempdir().unwrap();
    serving_in(&home.path().join(".local/state/hexa-supervise"));
    let st = status(home.path(), None);
    assert_eq!(st["service"]["running"], true, "{st}");
    assert!(st["state_dir"].as_str().unwrap().ends_with(".local/state/hexa-supervise"), "{st}");
}

#[test]
fn status_follows_xdg_state_home() {
    let home = tempfile::tempdir().unwrap();
    let xdg = home.path().join("xdg");
    serving_in(&xdg.join("hexa-supervise"));
    let st = status(home.path(), Some(&xdg));
    assert_eq!(st["service"]["running"], true, "{st}");
}

#[test]
fn with_no_service_state_status_keeps_the_old_folder() {
    let home = tempfile::tempdir().unwrap();
    let st = status(home.path(), None);
    assert_eq!(st["service"]["running"], false, "{st}");
    assert!(st["state_dir"].as_str().unwrap().ends_with(".hexa/supervise"), "{st}");
}
