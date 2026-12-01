//! `hexa memory` — the lessons the agent loop reads before it starts work.
//!
//! Backed by `<project>/.hexa/memory.jsonl` through `hexa_exec::local_store`
//! (ADR-2608241500, scoped by ADR-2609211200). It was the `hexflo_memory`
//! SpacetimeDB table, reached through the daemon over HTTP — so writing down a
//! lesson needed a database and a control plane to be up.
//!
//! **The store belongs to the project**, found by walking up from the working
//! directory to the nearest `.hexa/`. Outside a project it is `~/.hexa`, and
//! `--global` names that user store explicitly from anywhere. Every command
//! prints the file it read or wrote, because a scope that has to be guessed is
//! how `adr:0007:why` came to mean two different decisions at once.
//!
//! **The store follows the session** (ADR-2612011643 §2): when this session's
//! loop lives in another checkout of the repository (a worktree), its memory
//! is read and written there, and `store` says so. With no loop, from the
//! main checkout on the default branch, `store` writes and warns that the
//! lesson is on no branch.
//!
//! Key prefixes are conventional, not enforced: `lesson:` (don't repeat
//! this), `gap:` (known issue), `project:` (in-flight context), `decision:`
//! (a recorded choice). `hexa-exec`'s context assembly reads the same feed, so
//! a lesson stored here reaches the next `hexa do`.
//!
//! # What was removed
//!
//! `sync-check` and `validate` both existed to prove that two agents on two
//! hosts saw the same row through SpacetimeDB. There is one agent and one
//! machine now, so the property they asserted is not a property any more.

use clap::Subcommand;
use colored::Colorize;
use std::path::{Path, PathBuf};

use hexa_exec::ports::{MemoryScope, MemoryStore};

#[derive(Subcommand)]
pub enum MemoryAction {
    /// Store a key-value pair
    Store {
        /// Key name, e.g. `lesson:trace-consumers`
        key: String,
        /// Value to store
        value: String,
        /// The decision a lesson comes from (ADR-2609151930 §4). Recorded in
        /// the value; a lesson stored without one is stored with a warning.
        #[arg(long)]
        adr: Option<String>,
    },
    /// Retrieve a value by key
    Get {
        /// Key name
        key: String,
    },
    /// Search stored memory by substring, over keys and values
    Search {
        /// Search query
        query: String,
    },
    /// List every stored entry
    List {
        /// Output as JSON
        #[arg(long)]
        json: bool,
    },
    /// Delete an entry by key
    Delete {
        /// Key name
        key: String,
    },
}

/// Entries listed by `hexa memory list`.
const LIST_LIMIT: usize = 500;

/// The store this invocation reads and writes, spelled out. Printed on every
/// path that is not `--json`: the whole bug was a scope nobody could see.
fn store_line(scope: MemoryScope) -> String {
    let path = hexa_exec::memory().path(scope);
    // Outside a project the project scope *is* the user store. Saying
    // "project" there would be the same invisible scope in a friendlier hat.
    let label = match scope {
        MemoryScope::Shared => "shared",
        MemoryScope::Project if path == hexa_exec::memory().path(MemoryScope::Shared) => {
            "no project here — shared"
        }
        MemoryScope::Project => "project",
    };
    format!("  Store: {} ({label})", path.display())
}

/// Where this session's project memory goes (ADR-2612011643 §2).
enum Placement {
    /// The checkout the command ran in, as resolution finds it.
    Here,
    /// This session's loop lives in another checkout: its memory goes there.
    Followed { to: PathBuf, from: PathBuf },
    /// No loop, and the main checkout is on the default branch: the lesson
    /// lands in that working tree, on no branch.
    Unbranched { branch: String },
}

fn git_line(dir: &Path, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// The session's work checkout decides: the checkout its loop lives in, else
/// the one the command ran in. An explicit `$HEXA_HOME` or
/// `$HEXA_PROJECT_ROOT` decides instead, and outside git there is only here.
fn placement(cwd: &Path) -> Placement {
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    if set("HEXA_HOME") || set("HEXA_PROJECT_ROOT") {
        return Placement::Here;
    }
    let Some(top) = git_line(cwd, &["rev-parse", "--show-toplevel"]).map(|t| canon(Path::new(&t))) else {
        return Placement::Here;
    };
    if let Some(w) = crate::commands::loop_cmd::session_loop_worktree(cwd) {
        if w != top && !canon(cwd).starts_with(&w) {
            return Placement::Followed { to: w, from: top };
        }
        return Placement::Here;
    }
    if crate::commands::task_ledger::main_root(cwd) != top {
        return Placement::Here;
    }
    let branch = git_line(cwd, &["branch", "--show-current"]).unwrap_or_default();
    if !branch.is_empty() && branch == crate::commands::finish::base_branch(cwd) {
        return Placement::Unbranched { branch };
    }
    Placement::Here
}

pub async fn run(action: MemoryAction, scope: MemoryScope) -> anyhow::Result<()> {
    let placed = match scope {
        MemoryScope::Project => {
            let cwd = std::env::current_dir()?;
            let p = placement(&cwd);
            if let Placement::Followed { to, .. } = &p {
                hexa_exec::local_store::pin_memory_project(to.clone());
            }
            p
        }
        MemoryScope::Shared => Placement::Here,
    };
    match action {
        MemoryAction::Store { key, value, adr } => {
            // A decision named that does not exist would be a dangling
            // citation; it is refused before anything is written.
            let adr = adr.map(|a| crate::commands::adr::resolve_adr_id(&a).map_err(|e| anyhow::anyhow!("--adr {a}: {e}"))).transpose()?;
            let value = match &adr {
                Some(id) => format!("{value} [{id}]"),
                None => value,
            };
            hexa_exec::memory().put(scope, &key, &value).map_err(|e| anyhow::anyhow!(e))?;
            if adr.is_none() && key.starts_with("lesson:") {
                eprintln!(
                    "{} warning: this lesson names no decision. Name the ADR it comes from with `--adr <id>`, so the lesson and the decision can be read together.",
                    "\u{26a0}".yellow()
                );
            }
            println!("{} Memory stored", "\u{2b21}".green());
            println!("  Key:   {}", key.bold());
            println!("  Value: {} bytes", value.len());
            println!("{}", store_line(scope).dimmed());
            match &placed {
                Placement::Followed { to, from } => println!(
                    "  Written to this session's work checkout {}, where its loop is, not to {} where the command ran",
                    to.display(),
                    from.display()
                ),
                Placement::Unbranched { branch } => println!(
                    "  {} this session has no loop and the main checkout is on {branch}: the lesson is in its working tree, \
                     on no branch. Commit it on a branch, or record the loop in your worktree first (`hexa loop adr <ID>` there).",
                    "warning:".yellow().bold()
                ),
                Placement::Here => {}
            }
        }
        MemoryAction::Get { key } => match hexa_exec::memory().get(scope, &key) {
            Some(value) => {
                println!("{} Memory lookup", "\u{2b21}".cyan());
                println!("  Key:   {}", key.bold());
                println!("  Value: {}", value);
                println!("{}", store_line(scope).dimmed());
            }
            None => {
                // Keys are namespaced, `lesson:quadratic-cost-walks`. A bare
                // namespace names every entry under it.
                let prefix = format!("{}:", key.trim_end_matches(':'));
                let under: Vec<(String, String)> = hexa_exec::memory().entries(scope, LIST_LIMIT)
                    .into_iter()
                    .filter(|(k, _)| k.starts_with(&prefix))
                    .collect();
                if under.is_empty() {
                    println!("{} Key '{}' not found", "\u{2b21}".yellow(), key);
                    println!("{}", store_line(scope).dimmed());
                } else {
                    println!("{} {} entries under '{}'", "\u{2b21}".cyan(), under.len(), prefix.bold());
                    for (k, v) in under {
                        println!("  {}\n    {}", k.bold(), v);
                    }
                }
            }
        },
        MemoryAction::Search { query } => {
            let results = hexa_exec::memory().search(scope, &query);
            if results.is_empty() {
                println!("{} No results for '{}'", "\u{2b21}".dimmed(), query);
                println!("{}", store_line(scope).dimmed());
                return Ok(());
            }
            println!(
                "{} Memory search: '{}' ({} results)",
                "\u{2b21}".cyan(),
                query.bold(),
                results.len()
            );
            println!("{}", store_line(scope).dimmed());
            println!();
            for (key, value) in &results {
                println!("  {}", key.bold());
                for line in value.lines() {
                    println!("    {line}");
                }
            }
        }
        MemoryAction::List { json } => {
            let all = hexa_exec::memory().entries(scope, LIST_LIMIT);
            if json {
                let rows: Vec<_> = all
                    .iter()
                    .map(|(k, v)| serde_json::json!({ "key": k, "value": v }))
                    .collect();
                println!("{}", serde_json::to_string_pretty(&rows)?);
                return Ok(());
            }
            if all.is_empty() {
                println!("{} No memory entries yet", "\u{2b21}".dimmed());
                println!("{}", store_line(scope).dimmed());
                return Ok(());
            }
            println!("{} Memory ({} entries)", "\u{2b21}".cyan(), all.len());
            println!("{}", store_line(scope).dimmed());
            println!();
            // The whole value, on its own lines. A list that clips every
            // lesson at 57 characters is a list nobody can read.
            for (key, value) in &all {
                println!("  {}", key.bold());
                for line in value.lines() {
                    println!("    {line}");
                }
                println!();
            }
        }
        MemoryAction::Delete { key } => {
            if hexa_exec::memory().delete(scope, &key).map_err(|e| anyhow::anyhow!(e))? {
                println!("{} Deleted '{}'", "\u{2b21}".green(), key.bold());
            } else {
                println!("{} Key '{}' not found", "\u{2b21}".yellow(), key);
            }
        }
    }
    Ok(())
}

