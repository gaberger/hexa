//! `hexa go` — the next step, and only that.
//!
//! It prints the `Next:` part of `hexa status`: the recorded design draft's
//! step, else record a gate, fix the red gate, the pending task, or the next
//! stage. It reads the loop and this repository's run records and starts no
//! process of its own.
//!
//! It used to be a self-check of the hexa repository run in every project:
//! it said "no release binary — build with cargo" anywhere, started a
//! detached release build in the hexa repo without being asked, ran
//! `cargo test --no-run`, and then reported "a rebuild is in flight" when
//! nothing was building. None of that was about the project's next step, and
//! none of it is here. Building hexa is `cargo build -p hexa-cli --release`;
//! checking it is `hexa dev ci`.

use colored::Colorize;

pub async fn run() -> anyhow::Result<()> {
    let cwd = std::env::current_dir()?;
    let root = std::process::Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(&cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| std::path::PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .unwrap_or_else(|| cwd.clone());
    println!("{} hexa go\n", "\u{2b21}".cyan());
    let next = super::status::next_value(&cwd);
    let release = super::release::open_scope(&root);
    match release.as_ref().filter(|s| !s.open.is_empty()) {
        // The open release comes first (ADR-2612031602 §7): its next open
        // item, unless the loop is already on one of them.
        Some(s) if !s.open.iter().any(|o| next["adr"].as_str() == Some(o.adr.as_str())) => {
            let o = &s.open[0];
            println!("  {} release {}: {} {}: {}", "\u{2192}".yellow(), super::release::count_line(s), o.adr, o.title, o.missing.join("; "));
            println!("    {}", o.command.bold());
            println!("  then, for the loop:");
            print!("{}", super::status::render_next_value(&next));
        }
        Some(s) => {
            print!("{}", super::status::render_next_value(&next));
            println!("  release {}", super::release::count_line(s));
        }
        None => print!("{}", super::status::render_next_value(&next)),
    }
    Ok(())
}
