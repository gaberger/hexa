//! ADR-2612030826 §1 and §2: setup installs question-alert and then hexa-panel,
//! and only mods the embedded marketplace lists. Written from the spec's
//! scenarios before the code. §3 (the pane's own behaviour) is tested in
//! `hexa-cli/assets/claude-mods/hexa-panel/tests/adr_2612030826.test.tsx`.
//!
//! Setup runs against a fake `claude` on PATH in a throwaway HOME, never the
//! real one: these tests never touch the developer's Claude profile.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static N: AtomicUsize = AtomicUsize::new(0);

fn temp_root(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let n = N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("hexa-2612030826-{tag}-{}-{n}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

/// A fake `claude` that logs every call, reports no plugin installed, and
/// either accepts or fails every install. Returns (its folder, its log).
fn fake_claude(root: &Path, fail_install: bool) -> (PathBuf, PathBuf) {
    let bin = root.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let log = root.join("claude-calls.log");
    let install = if fail_install { "echo 'install refused' >&2; exit 1" } else { "exit 0" };
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> \"{log}\"\ncase \"$1\" in --version|-v|version) echo '1.0.0 (Claude Code)'; exit 0;; esac\n\
         if [ \"$1\" = plugin ] && [ \"$2\" = install ]; then {install}; fi\ncase \"$*\" in *list*) echo '[]';; esac\nexit 0\n",
        log = log.display()
    );
    let path = bin.join("claude");
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    (bin, log)
}

/// PATH with `extra` first and every folder holding a real `claude` left out.
fn path_with(extra: Option<&Path>) -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = extra.map(|p| vec![p.to_path_buf()]).unwrap_or_default();
    let path = std::env::var_os("PATH").unwrap_or_default();
    dirs.extend(std::env::split_paths(&path).filter(|d| !d.join("claude").exists()));
    std::env::join_paths(dirs).unwrap()
}

fn run_hexa(args: &[&str], home: &Path, bin: Option<&Path>, cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(args)
        .env("HOME", home)
        .env("PATH", path_with(bin))
        .env_remove("HEXA_NO_CLAUDE_MODS")
        .current_dir(cwd)
        .stdin(Stdio::null())
        .output()
        .expect("hexa runs")
}

fn text(out: &Output) -> String {
    format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The plugin ids `claude plugin install` was asked for, in order.
fn installs(log: &Path) -> Vec<String> {
    fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix("plugin install "))
        .map(|rest| rest.split_whitespace().next().unwrap_or_default().to_string())
        .collect()
}

/// The mods setup would install, as its `--dry-run` names them.
fn setup_list(verb: &[&str]) -> Vec<String> {
    let root = temp_root("dry");
    let home = root.join("home");
    let project = root.join("project");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&project).unwrap();
    let mut args = verb.to_vec();
    args.push("--dry-run");
    let out = run_hexa(&args, &home, None, &project);
    let all = text(&out);
    let line = all
        .lines()
        .find(|l| l.contains("would extract Claude Code mods"))
        .unwrap_or_else(|| panic!("{verb:?} --dry-run names no Claude Code mods:\n{all}"));
    let ids = line.rsplit_once(" install ").map(|(_, ids)| ids).unwrap_or_default();
    ids.split(',').map(|s| s.trim().trim_end_matches("@hexa").to_string()).filter(|s| !s.is_empty()).collect()
}

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("claude-mods")
}

/// The §2 check: every name is a plugin the embedded marketplace lists with
/// `"source": "./<name>"`, whose folder holds `.claude-plugin/plugin.json`
/// naming it and `hooks/hooks.json`. Err names each name that fails.
fn marketplace_check(mods: &[String]) -> Result<(), String> {
    let market: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(assets().join(".claude-plugin/marketplace.json")).unwrap()).unwrap();
    let listed = market["plugins"].as_array().cloned().unwrap_or_default();
    let mut bad = Vec::new();
    for name in mods {
        let entry = listed.iter().find(|p| p["name"] == name.as_str());
        let source_ok = entry.is_some_and(|p| p["source"] == format!("./{name}").as_str());
        let dir = assets().join(name);
        let manifest: Option<serde_json::Value> = fs::read_to_string(dir.join(".claude-plugin/plugin.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
        let named = manifest.is_some_and(|m| m["name"] == name.as_str());
        if !(source_ok && named && dir.join("hooks/hooks.json").is_file()) {
            bad.push(name.clone());
        }
    }
    if bad.is_empty() { Ok(()) } else { Err(format!("not in the hexa marketplace: {}", bad.join(", "))) }
}

/// S01: Setup installs both mods in order
#[test]
fn setup_installs_both_mods_in_order() {
    for verb in [&["bootstrap"][..], &["dev", "init"][..]] {
        let root = temp_root("s01");
        let home = root.join("home");
        let project = root.join("project");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&project).unwrap();
        let (bin, log) = fake_claude(&root, false);
        let out = run_hexa(verb, &home, Some(&bin), &project);
        let all = text(&out);
        assert_eq!(installs(&log), ["question-alert@hexa", "hexa-panel@hexa"], "{verb:?} installed, in order:\n{all}");
        for id in ["question-alert@hexa", "hexa-panel@hexa"] {
            assert_eq!(all.lines().filter(|l| l.contains(id)).count(), 1, "{verb:?} prints one line for {id}:\n{all}");
        }
        if verb == ["bootstrap"] {
            assert_eq!(out.status.code(), Some(0), "bootstrap exits 0:\n{all}");
        }
    }
}

/// S02: Setup does not install mods not in the list
#[test]
fn setup_does_not_install_mods_not_in_list() {
    let root = temp_root("s02");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let (bin, log) = fake_claude(&root, true);
    let out = run_hexa(&["bootstrap"], &home, Some(&bin), &home);
    let all = text(&out);
    let asked = installs(&log);
    assert!(asked.iter().all(|id| id == "question-alert@hexa" || id == "hexa-panel@hexa"), "asked for {asked:?}");
    for id in ["question-alert@hexa", "hexa-panel@hexa"] {
        assert!(
            all.lines().any(|l| l.contains(id) && (l.contains('⚠') || l.to_lowercase().contains("warn") || l.contains("fail"))),
            "a failed install of {id} is a printed warning:\n{all}"
        );
    }
    assert_eq!(out.status.code(), Some(0), "a failed mod install never fails setup:\n{all}");
}

/// S03: All mods in the list are present in the marketplace
#[test]
fn all_mods_in_list_are_present_in_marketplace() {
    for verb in [&["bootstrap"][..], &["dev", "init"][..]] {
        let list = setup_list(verb);
        assert!(!list.is_empty(), "{verb:?} names its mods");
        marketplace_check(&list).unwrap_or_else(|e| panic!("{verb:?}: {e}"));
        // The §1 list is what setup uses, and the check must hold for it.
        assert_eq!(list, ["question-alert", "hexa-panel"], "{verb:?} installs exactly §1's list");
    }
}

/// S08: The shipped list passes the marketplace check
#[test]
fn shipped_list_passes_marketplace_check() {
    let shipped = setup_list(&["bootstrap"]);
    assert_eq!(shipped, ["question-alert", "hexa-panel"]);
    assert_eq!(marketplace_check(&shipped), Ok(()));
}

/// S04: A list naming a mod the marketplace lacks is refused by the check, not by claude
#[test]
fn list_with_missing_mod_is_refused() {
    let mut list = setup_list(&["bootstrap"]);
    assert!(list.iter().any(|m| m == "hexa-panel"), "setup's list holds hexa-panel: {list:?}");
    list.push("no-such-mod".to_string());
    let err = marketplace_check(&list).expect_err("the check refuses a mod the marketplace lacks");
    assert!(err.contains("no-such-mod"), "the refusal names it: {err}");
    assert!(!err.contains("hexa-panel") && !err.contains("question-alert"), "and only it: {err}");
    // Refused by the check: setup never asks claude for a mod outside its list.
    let root = temp_root("s04");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let (bin, log) = fake_claude(&root, false);
    let _ = run_hexa(&["bootstrap"], &home, Some(&bin), &home);
    assert!(!installs(&log).iter().any(|id| id.starts_with("no-such-mod")));
}
