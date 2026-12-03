//! `hexa config inference test` answers "will `hexa do` reach this model"
//! with its exit code (ADR-2609121710 §3). An endpoint that cannot be
//! reached is a failure, not a printed warning under exit 0.

use std::process::Command;

fn hexa(home: &std::path::Path, args: &[&str]) -> std::process::Output {
    let bin = std::env::var("HEXA_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_hexa").to_string());
    Command::new(bin)
        .args(args)
        .env("HOME", home)
        .env_remove("HEXA_ENV_FILE")
        .current_dir(home)
        .output()
        .expect("hexa runs")
}

#[test]
fn an_unreachable_endpoint_exits_non_zero() {
    let home = tempfile::tempdir().unwrap();
    // Port 1 on loopback: nothing listens there.
    let out = hexa(home.path(), &["config", "inference", "test", "http://127.0.0.1:1"]);
    assert!(
        !out.status.success(),
        "an endpoint that cannot be reached must fail the test:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn an_unknown_provider_id_exits_non_zero() {
    let home = tempfile::tempdir().unwrap();
    let out = hexa(home.path(), &["config", "inference", "test", "no-such-endpoint"]);
    assert!(
        !out.status.success(),
        "a name that is neither registered nor a URL must fail:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
