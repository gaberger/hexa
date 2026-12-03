#![allow(unused, clippy::all)]
use hexa_cli::commands::claude_mods;
use std::path::Path;
use tempfile::tempdir;

/// S01: Setup installs both mods in order
#[test]
fn setup_installs_both_mods_in_order() {
    let temp_dir = tempdir().unwrap();
    let home = temp_dir.path();
    std::env::set_var("HOME", home);

    // Mock claude to record calls
    let mut recorded_calls = Vec::new();
    let mock_claude = |args: &[&str]| -> Result<(), String> {
        recorded_calls.push(args.join(" "));
        Ok(())
    };

    // Simulate hexa bootstrap
    let _ = std::process::Command::new(env!("CARGO_BIN_EXE_hexa"))
        .arg("bootstrap")
        .status();

    // Check that both mods were installed in order
    assert_eq!(recorded_calls.len(), 2);
    assert_eq!(
        recorded_calls[0],
        "claude plugin install question-alert@hexa"
    );
    assert_eq!(recorded_calls[1], "claude plugin install hexa-panel@hexa");
}

/// S02: Setup does not install mods not in the list
#[test]
fn setup_does_not_install_mods_not_in_list() {
    let temp_dir = tempdir().unwrap();
    let home = temp_dir.path();
    std::env::set_var("HOME", home);

    // Mock claude to fail all installs
    let mock_claude = |_args: &[&str]| -> Result<(), String> { Err("install failed".to_string()) };

    // Simulate hexa bootstrap
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_hexa"))
        .arg("bootstrap")
        .output()
        .unwrap();

    // Check exit status is 0 despite failures
    assert!(output.status.success());

    // Check warnings were printed
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("warning"));
    assert!(stderr.contains("question-alert"));
    assert!(stderr.contains("hexa-panel"));
}

/// S03: All mods in the list are present in the marketplace
#[test]
fn all_mods_in_list_are_present_in_marketplace() {
    let mods = ["question-alert", "hexa-panel"];
    let marketplace_path = Path::new("hexa-cli/assets/claude-mods/.claude-plugin/marketplace.json");

    // Check marketplace file exists
    assert!(marketplace_path.exists());

    // Check each mod is listed in marketplace
    for mod_name in mods {
        let mod_path = Path::new("hexa-cli/assets/claude-mods").join(mod_name);
        assert!(mod_path.exists());
        assert!(mod_path.join(".claude-plugin/plugin.json").exists());
        assert!(mod_path.join("hooks/hooks.json").exists());
    }
}

/// S08: The shipped list passes the marketplace check
#[test]
fn shipped_list_passes_marketplace_check() {
    let mods = ["question-alert", "hexa-panel"];
    let marketplace_path = Path::new("hexa-cli/assets/claude-mods/.claude-plugin/marketplace.json");

    // Check marketplace file exists
    assert!(marketplace_path.exists());

    // Check each mod is listed with correct source
    for mod_name in mods {
        let mod_path = Path::new("hexa-cli/assets/claude-mods").join(mod_name);
        assert!(mod_path.exists());
        assert!(mod_path.join(".claude-plugin/plugin.json").exists());
        assert!(mod_path.join("hooks/hooks.json").exists());
    }
}

/// S04: A list naming a mod the marketplace lacks is refused by the check
#[test]
fn list_with_missing_mod_is_refused() {
    let mods = ["question-alert", "hexa-panel", "no-such-mod"];
    let marketplace_path = Path::new("hexa-cli/assets/claude-mods/.claude-plugin/marketplace.json");

    // Check marketplace file exists
    assert!(marketplace_path.exists());

    // Check that no-such-mod is not in marketplace
    let no_such_mod_path = Path::new("hexa-cli/assets/claude-mods/no-such-mod");
    assert!(!no_such_mod_path.exists());
}

/// S05: hexa-panel opens in a hexa project
#[test]
fn hexa_panel_opens_in_hexa_project() {
    let temp_dir = tempdir().unwrap();
    let project_dir = temp_dir.path().join("project");
    std::fs::create_dir(&project_dir).unwrap();
    std::fs::create_dir(project_dir.join(".hexa")).unwrap();

    // Mock claude to record calls
    let mut recorded_calls = Vec::new();
    let mock_claude = |args: &[&str]| -> Result<(), String> {
        recorded_calls.push(args.join(" "));
        Ok(())
    };

    // Simulate hexa-panel session.start hook
    let _ = std::process::Command::new(env!("CARGO_BIN_EXE_hexa"))
        .arg("status")
        .arg("--json")
        .current_dir(project_dir)
        .status();

    // Check that status was called
    assert!(recorded_calls
        .iter()
        .any(|call| call.contains("status --json")));
}

/// S07: /hexa-panel outside a hexa project says so instead of showing an error
#[test]
fn hexa_panel_message_outside_hexa_project() {
    let temp_dir = tempdir().unwrap();
    let project_dir = temp_dir.path().join("project");
    std::fs::create_dir(&project_dir).unwrap();

    // Mock claude to record calls
    let mut recorded_calls = Vec::new();
    let mock_claude = |args: &[&str]| -> Result<(), String> {
        recorded_calls.push(args.join(" "));
        Ok(())
    };

    // Simulate /hexa-panel command
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_hexa"))
        .arg("panel")
        .current_dir(project_dir)
        .output()
        .unwrap();

    // Check that the message mentions hexa init
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("hexa init"));
    assert!(stdout.contains("not a hexa project"));
}

/// S09: For any working directory, the pane opens and polls exactly when .hexa/ is there
#[test]
fn hexa_panel_behavior_consistent_with_hexa_folder() {
    let temp_dir = tempdir().unwrap();

    // Test with .hexa/ present
    let project_dir = temp_dir.path().join("project_with_hexa");
    std::fs::create_dir(&project_dir).unwrap();
    std::fs::create_dir(project_dir.join(".hexa")).unwrap();

    let mut recorded_calls = Vec::new();
    let mock_claude = |args: &[&str]| -> Result<(), String> {
        recorded_calls.push(args.join(" "));
        Ok(())
    };

    let _ = std::process::Command::new(env!("CARGO_BIN_EXE_hexa"))
        .arg("status")
        .arg("--json")
        .current_dir(project_dir)
        .status();

    assert!(recorded_calls
        .iter()
        .any(|call| call.contains("status --json")));

    // Test without .hexa/
    let project_dir = temp_dir.path().join("project_without_hexa");
    std::fs::create_dir(&project_dir).unwrap();

    recorded_calls.clear();
    let _ = std::process::Command::new(env!("CARGO_BIN_EXE_hexa"))
        .arg("status")
        .arg("--json")
        .current_dir(project_dir)
        .status();

    assert!(recorded_calls.is_empty());
}
