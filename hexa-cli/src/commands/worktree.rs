//! Git worktree management commands.
//!
//! `hexa worktree list|merge|cleanup` — manage feature worktrees.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;

use clap::Subcommand;
use colored::Colorize;
use hexa_core::ports::worktree_staleness::{classify, Owner, Staleness, WorktreeFacts};

#[derive(Subcommand)]
pub enum WorktreeAction {
    /// List all active worktrees
    List {
        /// Only list worktrees with no commits in the last 24h (drift signal
        /// for the improver `git_drift` detector).
        #[arg(long)]
        stale: bool,
        /// Emit findings as JSON for the improver detector pipeline
        /// (`{findings: [{branch, path, age_hours}]}`).
        #[arg(long)]
        json: bool,
    },
    /// Merge worktree branches into main (file-level cherry-pick)
    Merge {
        /// Branch pattern to match (e.g. "feat/auth" matches all feat/auth/* branches)
        #[arg(value_name = "PATTERN")]
        pattern: Option<String>,
        /// Merge all non-main worktree branches
        #[arg(long)]
        all: bool,
        /// Actually perform the merge (default is dry-run)
        #[arg(long)]
        force: bool,
    },
    /// The order in which finished tasks' worktrees can be merged without a lease conflict.
    /// Reads the task ledger; runs no merge. JSON when piped or with --json.
    #[command(name = "merge-order")]
    MergeOrder {
        #[arg(long)]
        json: bool,
    },
    /// Remove one worktree and its branch, only when nothing would be lost: no uncommitted
    /// files and no commits that are not on main
    Remove {
        /// The worktree's branch, as `hexa dev worktree list` shows it
        #[arg(value_name = "BRANCH")]
        branch: String,
        /// Drop the branch even with commits not on main (a superseded branch),
        /// here and on the remote main tracks. Uncommitted files are still refused.
        /// It prints the commit, so the branch can be restored.
        #[arg(long)]
        discard: bool,
    },
    /// Classify every worktree Remove, Prune, Ask or Keep, and say why. With --force,
    /// remove the Remove worktrees (and their merged branches) and prune the Prune entries.
    /// Ask and Keep are never touched; a worktree with uncommitted files is always Keep
    Cleanup {
        /// Actually remove and prune (default is a dry run)
        #[arg(long)]
        force: bool,
        /// The list as JSON: path, branch, head, class, why, and with --force what was done
        #[arg(long)]
        json: bool,
    },
}

pub async fn run(action: WorktreeAction) -> anyhow::Result<()> {
    match action {
        WorktreeAction::List { stale, json } => list(stale, json).await,
        WorktreeAction::Merge {
            pattern,
            all,
            force,
        } => merge(pattern, all, force).await,
        WorktreeAction::MergeOrder { json } => merge_order(json).await,
        WorktreeAction::Cleanup { force, json } => cleanup(force, json).await,
        WorktreeAction::Remove { branch, discard } => remove_one(&branch, discard),
    }
}

/// Remove one worktree and its branch. Refused, with nothing changed, when the
/// branch is main, has no worktree, has uncommitted files, or holds commits
/// that are not on main: each would lose something or is not a worktree's.
fn remove_one(branch: &str, discard: bool) -> anyhow::Result<()> {
    let main = main_branch();
    if branch == main {
        anyhow::bail!("{branch} is the main branch, not a worktree to remove");
    }
    let Some((path, _)) = parse_worktrees()?.into_iter().find(|(_, b)| b == branch) else {
        anyhow::bail!("no worktree is on branch {branch}: `hexa dev worktree list` shows them");
    };
    let git = |args: &[&str], dir: Option<&str>| -> anyhow::Result<std::process::Output> {
        let mut c = Command::new("git");
        if let Some(d) = dir {
            c.args(["-C", d]);
        }
        Ok(c.args(args).output()?)
    };
    let status = git(&["status", "--porcelain"], Some(&path))?;
    let dirty = String::from_utf8_lossy(&status.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .count();
    if !status.status.success() || dirty > 0 {
        anyhow::bail!("{branch} has {dirty} uncommitted file(s) in {path}: commit or discard them first; nothing was removed");
    }
    let ahead = git(&["rev-list", "--count", &format!("{main}..{branch}")], None)?;
    let own: usize = String::from_utf8_lossy(&ahead.stdout)
        .trim()
        .parse()
        .unwrap_or(usize::MAX);
    if !ahead.status.success() || (own > 0 && !discard) {
        anyhow::bail!("{branch} has {own} commit(s) not on {main}: land it, or drop it with --discard; nothing was removed");
    }
    let head = String::from_utf8_lossy(&git(&["rev-parse", "--short", branch], None)?.stdout)
        .trim()
        .to_string();
    let out = git(&["worktree", "remove", &path], None)?;
    if !out.status.success() {
        anyhow::bail!(
            "git worktree remove {path}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    // -d unless discarding: git then refuses a branch whose commits are not merged.
    let out = git(&["branch", if discard { "-D" } else { "-d" }, branch], None)?;
    if !out.status.success() {
        anyhow::bail!(
            "removed {path}, but kept branch {branch}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    if !discard || own == 0 {
        println!(
            "{} removed worktree {path} and branch {branch}; nothing of its own was lost",
            "\u{2713}".green()
        );
        return Ok(());
    }
    // The remote main tracks: its copy of the branch would come back on the next fetch.
    let remote = String::from_utf8_lossy(
        &git(&["config", "--get", &format!("branch.{main}.remote")], None)?.stdout,
    )
    .trim()
    .to_string();
    let mut restore = format!("git branch {branch} {head}");
    if !remote.is_empty() && remote != "." {
        let has = git(
            &["ls-remote", "--exit-code", "--heads", &remote, branch],
            None,
        )?;
        if has.status.success() {
            let out = git(&["push", "-q", &remote, "--delete", branch], None)?;
            if !out.status.success() {
                anyhow::bail!(
                    "dropped {branch} here (was {head}), but not on {remote}: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                );
            }
            restore = format!("{restore} && git push {remote} {branch}");
            println!("  deleted {branch} on {remote}");
        }
    }
    println!(
        "{} dropped worktree {path} and branch {branch}, {own} commit(s) not on {main} (was {head}); restore with `{restore}`",
        "\u{2713}".green()
    );
    Ok(())
}

// ── Helpers ────────────────────────────────────────────

fn repo_root() -> anyhow::Result<String> {
    let output = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()?;
    if !output.status.success() {
        anyhow::bail!("Not inside a git repository");
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn main_branch() -> String {
    let output = Command::new("git")
        .args(["branch", "--list", "main"])
        .output()
        .ok();
    if let Some(o) = output {
        if !String::from_utf8_lossy(&o.stdout).trim().is_empty() {
            return "main".to_string();
        }
    }
    "master".to_string()
}

/// Parse `git worktree list --porcelain` into (path, branch) pairs.
fn parse_worktrees() -> anyhow::Result<Vec<(String, String)>> {
    let output = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .output()?;
    if !output.status.success() {
        anyhow::bail!(
            "git worktree list failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut results = Vec::new();
    let mut current_path = String::new();
    let mut current_branch = String::new();

    for line in stdout.lines() {
        if line.starts_with("worktree ") {
            if !current_path.is_empty() && !current_branch.is_empty() {
                results.push((current_path.clone(), current_branch.clone()));
            }
            current_path = line.strip_prefix("worktree ").unwrap_or("").to_string();
            current_branch.clear();
        } else if line.starts_with("branch ") {
            let raw = line.strip_prefix("branch ").unwrap_or("");
            current_branch = raw.strip_prefix("refs/heads/").unwrap_or(raw).to_string();
        } else if line == "detached" {
            current_branch = "(detached)".to_string();
        } else if line.is_empty() {
            if !current_path.is_empty() && !current_branch.is_empty() {
                results.push((current_path.clone(), current_branch.clone()));
            }
            current_path.clear();
            current_branch.clear();
        }
    }
    // Last entry
    if !current_path.is_empty() && !current_branch.is_empty() {
        results.push((current_path, current_branch));
    }

    Ok(results)
}

/// Get changed files for a branch vs main.
fn changed_files(branch: &str, main: &str) -> anyhow::Result<Vec<String>> {
    let output = Command::new("git")
        .args(["diff", &format!("{}...{}", main, branch), "--name-only"])
        .output()?;
    if !output.status.success() {
        anyhow::bail!(
            "git diff failed for branch {}: {}",
            branch,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .collect())
}

/// Get the Unix timestamp of the latest commit on a branch.
fn latest_commit_epoch(branch: &str) -> anyhow::Result<i64> {
    let output = Command::new("git")
        .args(["log", "-1", "--format=%ct", branch])
        .output()?;
    if !output.status.success() {
        anyhow::bail!(
            "git log failed for branch {}: {}",
            branch,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let ts = String::from_utf8_lossy(&output.stdout).trim().to_string();
    ts.parse::<i64>()
        .map_err(|e| anyhow::anyhow!("Failed to parse timestamp for {}: {}", branch, e))
}

/// Check if a branch is merged into main.
fn is_merged(branch: &str, main: &str) -> bool {
    let output = Command::new("git")
        .args(["branch", "--merged", main])
        .output()
        .ok();
    if let Some(o) = output {
        let stdout = String::from_utf8_lossy(&o.stdout);
        return stdout
            .lines()
            .any(|l| l.trim_start_matches(['*', '+', ' ']).trim() == branch);
    }
    false
}

// ── Ledger (ADR-2611051850) ────────────────────────────

/// The ledger task registered for the worktree at `path`, if any.
fn task_for_worktree<'a>(
    ledger: &'a hexa_core::ports::ledger::Ledger,
    path: &str,
) -> Option<&'a hexa_core::ports::ledger::Task> {
    let here = crate::commands::task_ledger::canonical_lenient(Path::new(path))
        .display()
        .to_string();
    // The newest registration for the path decides.
    ledger
        .tasks
        .iter()
        .rev()
        .find(|t| t.worktree.as_deref() == Some(here.as_str()))
}

/// Refuse to merge a worktree whose task is not `done`. A ledger that cannot
/// be read refuses too: "no task found" must not mean "could not look".
fn refuse_unfinished_tasks(candidates: &[(String, String)]) -> anyhow::Result<()> {
    use hexa_core::ports::ledger::TaskStatus;
    let cwd = std::env::current_dir()?;
    let ledger = crate::commands::task_ledger::read(&cwd).map_err(|e| anyhow::anyhow!("{e}"))?;
    let blocked: Vec<String> = candidates
        .iter()
        .filter_map(|(path, branch)| {
            let t = task_for_worktree(&ledger, path)?;
            (t.status != TaskStatus::Done)
                .then(|| format!("{branch} (task {} `{}` is {})", t.id, t.name, t.status))
        })
        .collect();
    if blocked.is_empty() {
        return Ok(());
    }
    anyhow::bail!(
        "refusing to merge worktrees whose task is not done: {}. Close each with `hexa agent report --id <id> --outcome passed`, or free it with `hexa agent release --id <id>`; `hexa dev worktree merge-order` lists what is ready.",
        blocked.join("; ")
    )
}

/// `hexa dev worktree merge-order`: done tasks' worktrees inner layer first
/// (domain, ports, use cases, adapters, composition root; ADR-2611160750 §4),
/// in finish order within a layer, with every pair whose leases overlap named, and the worktrees
/// that are not ready and why. Pure reading; no merge is run.
async fn merge_order(json: bool) -> anyhow::Result<()> {
    use hexa_core::ports::ledger::{overlaps, TaskStatus};
    let cwd = std::env::current_dir()?;
    let ledger = match crate::commands::task_ledger::read(&cwd) {
        Ok(l) => l,
        Err(e) => {
            if json || !crate::fmt::stdout_is_for_a_person() {
                let mut v = serde_json::to_value(&e)?;
                v["ok"] = serde_json::json!(false);
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                eprintln!("{} {}\n  hint: {}", "\u{2717}".red(), e.message, e.hint);
            }
            crate::commands::events::exit(1);
        }
    };
    let mut ready: Vec<&hexa_core::ports::ledger::Task> = ledger
        .tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Done && t.worktree.is_some())
        .collect();
    ready.sort_by(|a, b| a.updated.cmp(&b.updated).then(a.id.cmp(&b.id)));
    // Inner to outer; a stable sort, so a tie keeps finish order. A task's
    // layer is the innermost of its leases'.
    let layers = match crate::commands::lease_layers::Arch::layer_map(&cwd) {
        Ok(l) => l,
        Err(e) => anyhow::bail!("{e}"),
    };
    let layer_of = |t: &hexa_core::ports::ledger::Task| {
        t.leases
            .iter()
            .map(|l| layers.classify(l))
            .min_by_key(|l| crate::commands::lease_layers::merge_rank(*l))
            .unwrap_or(hexa_analysis::ports::HexLayer::Unknown)
    };
    ready.sort_by_key(|t| crate::commands::lease_layers::merge_rank(layer_of(t)));
    let mut conflicts: Vec<serde_json::Value> = Vec::new();
    for (i, a) in ready.iter().enumerate() {
        for b in ready.iter().skip(i + 1) {
            if let Some((x, y)) = a
                .leases
                .iter()
                .flat_map(|x| b.leases.iter().map(move |y| (x, y)))
                .find(|(x, y)| overlaps(x, y))
            {
                conflicts.push(serde_json::json!({
                    "first": a.id, "second": b.id, "paths": [x, y],
                    "hint": "Their leases overlap (the first was released before the second was registered): merge in this order and expect to resolve the overlap by hand.",
                }));
            }
        }
    }
    let not_ready: Vec<serde_json::Value> = ledger
        .tasks
        .iter()
        .filter(|t| t.status != TaskStatus::Done && t.status != TaskStatus::Released && t.worktree.is_some())
        .map(|t| serde_json::json!({
            "id": t.id, "name": t.name, "worktree": t.worktree, "status": t.status,
            "reason": format!("task is {}; a worktree is mergeable when its task is done", t.status),
        }))
        .collect();
    let order: Vec<serde_json::Value> = ready
        .iter()
        .enumerate()
        .map(|(n, t)| {
            serde_json::json!({
                "position": n + 1, "id": t.id, "name": t.name, "worktree": t.worktree,
                "commit": t.commit, "finished": t.updated, "leases": t.leases,
                "layer": layer_of(t).to_string(),
            })
        })
        .collect();
    let report = serde_json::json!({
        "ok": true,
        "order": order,
        "conflicts": conflicts,
        "not_ready": not_ready,
        "note": "Inner layers merge first (domain, ports, use cases, adapters, composition root), each later task rebasing on the earlier and re-passing its gate; within a layer the order is by finish time. This verb merges nothing: use `hexa dev worktree merge <branch> --force`.",
    });
    if json || !crate::fmt::stdout_is_for_a_person() {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    println!("{}", "Merge order".bold());
    if order.is_empty() {
        println!("  No finished task has a worktree.");
    }
    for o in &order {
        println!(
            "  {}. {} {}  {}",
            o["position"],
            o["id"].as_str().unwrap_or("?").cyan(),
            o["name"].as_str().unwrap_or(""),
            o["worktree"].as_str().unwrap_or("").dimmed()
        );
    }
    for c in &conflicts {
        println!(
            "  {} {} then {} overlap on {}",
            "\u{26a0}".yellow(),
            c["first"],
            c["second"],
            c["paths"]
        );
    }
    for n in &not_ready {
        println!(
            "  {} {} {}",
            "\u{25cb}".yellow(),
            n["id"].as_str().unwrap_or("?"),
            n["reason"].as_str().unwrap_or("")
        );
    }
    Ok(())
}

// ── Subcommands ────────────────────────────────────────

async fn list(stale: bool, json: bool) -> anyhow::Result<()> {
    let worktrees = parse_worktrees()?;
    let main = main_branch();

    // Compute hours since the most recent commit on each worktree's branch.
    // A worktree with >24h since last commit is "stale" — likely abandoned
    // mid-feature or already merged elsewhere. Branches we can't query (e.g.
    // detached) get u64::MAX so the --stale filter treats them as stale too.
    let last_commit_hours = |branch: &str| -> u64 {
        let out = Command::new("git")
            .args(["log", "-1", "--format=%ct", branch])
            .output();
        let Ok(out) = out else { return u64::MAX };
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let Ok(committed_at) = s.parse::<i64>() else {
            return u64::MAX;
        };
        let now = chrono::Utc::now().timestamp();
        ((now - committed_at).max(0) / 3600) as u64
    };

    let mut entries: Vec<(String, String, u64, bool)> = worktrees
        .iter()
        .map(|(path, branch)| {
            let age = if branch == &main {
                0
            } else {
                last_commit_hours(branch)
            };
            let is_stale = branch != &main && age > 24;
            (path.clone(), branch.clone(), age, is_stale)
        })
        .collect();
    if stale {
        entries.retain(|e| e.3);
    }

    if json {
        let findings: Vec<_> = entries
            .iter()
            .map(|(path, branch, age, is_stale)| {
                serde_json::json!({
                    "branch": branch,
                    "path": path,
                    "age_hours": age,
                    "stale": is_stale,
                    "severity": if *is_stale { "warning" } else { "info" },
                })
            })
            .collect();
        println!("{}", serde_json::json!({"findings": findings}));
        return Ok(());
    }

    println!("{}", "Worktrees".bold());
    println!("{}", "\u{2500}".repeat(60));

    if entries.is_empty() {
        println!("  No worktrees found.");
        return Ok(());
    }

    for (path, branch, _age, _is_stale) in &entries {
        let is_main = branch == &main;
        let merged = if !is_main {
            is_merged(branch, &main)
        } else {
            false
        };
        let indicator = if is_main {
            "\u{25cf}".green().to_string()
        } else if merged {
            "\u{2713}".green().to_string()
        } else {
            "\u{25cb}".yellow().to_string()
        };
        let merged_tag = if merged && !is_main {
            " (merged)".green().to_string()
        } else {
            String::new()
        };
        let display_branch = if is_main {
            branch.green().bold().to_string()
        } else {
            branch.cyan().to_string()
        };
        println!(
            "  {} {} {}{}",
            indicator,
            display_branch,
            path.dimmed(),
            merged_tag
        );
    }

    Ok(())
}

async fn merge(pattern: Option<String>, all: bool, force: bool) -> anyhow::Result<()> {
    if pattern.is_none() && !all {
        anyhow::bail!("Specify a branch pattern or use --all");
    }

    let worktrees = parse_worktrees()?;
    let main = main_branch();

    // Filter worktrees by pattern
    let candidates: Vec<(String, String)> = worktrees
        .into_iter()
        .filter(|(_, branch)| {
            if branch == &main || branch == "(detached)" {
                return false;
            }
            if all {
                return true;
            }
            if let Some(ref pat) = pattern {
                branch.contains(pat)
            } else {
                false
            }
        })
        .collect();

    if candidates.is_empty() {
        println!("  No matching worktree branches found.");
        return Ok(());
    }

    // ADR-2611051850: a worktree whose task has not finished well is not
    // merged. A worktree no task was registered for is unaffected.
    refuse_unfinished_tasks(&candidates)?;

    println!("{}", "Worktree Merge".bold());
    println!("{}", "\u{2500}".repeat(60));

    // Collect changed files per branch
    let mut branch_files: HashMap<String, Vec<String>> = HashMap::new();
    for (_, branch) in &candidates {
        match changed_files(branch, &main) {
            Ok(files) => {
                if !files.is_empty() {
                    branch_files.insert(branch.clone(), files);
                } else {
                    println!(
                        "  {} {} — no changes vs main",
                        "\u{2013}".dimmed(),
                        branch.dimmed()
                    );
                }
            }
            Err(e) => {
                println!("  {} {} — {}", "\u{2717}".red(), branch, e);
            }
        }
    }

    if branch_files.is_empty() {
        println!("\n  No files to merge.");
        return Ok(());
    }

    // Detect file overlaps between branches
    let mut file_owners: HashMap<String, Vec<String>> = HashMap::new();
    for (branch, files) in &branch_files {
        for file in files {
            file_owners
                .entry(file.clone())
                .or_default()
                .push(branch.clone());
        }
    }

    let overlapping: HashMap<&String, &Vec<String>> = file_owners
        .iter()
        .filter(|(_, owners)| owners.len() > 1)
        .collect();

    // For overlapping files, pick the branch with the most recent commit
    let mut overlap_winner: HashMap<String, String> = HashMap::new();
    if !overlapping.is_empty() {
        println!(
            "\n  {} File overlaps detected — resolving by most recent commit:",
            "\u{26a0}".yellow()
        );

        // Cache branch timestamps
        let mut branch_ts: HashMap<String, i64> = HashMap::new();
        for branch in branch_files.keys() {
            if let Ok(ts) = latest_commit_epoch(branch) {
                branch_ts.insert(branch.clone(), ts);
            }
        }

        for (file, owners) in &overlapping {
            // Find the owner with the highest (most recent) timestamp
            let winner = owners
                .iter()
                .max_by_key(|b| branch_ts.get(*b).copied().unwrap_or(0))
                .cloned()
                .unwrap_or_else(|| owners[0].clone());
            println!(
                "    {} owned by [{}] → picking {}",
                file.yellow(),
                owners.join(", ").dimmed(),
                winner.cyan()
            );
            overlap_winner.insert((*file).clone(), winner);
        }
    }

    // Build the set of files that are overlapping (handled separately)
    let overlap_files: HashSet<&String> = overlapping.keys().copied().collect();

    // Determine merge order by tier prefix (P0 < P1 < P2 ...)
    let mut ordered_branches: Vec<(u32, String)> = branch_files
        .keys()
        .map(|b| {
            // Try to extract tier from branch name (e.g. feat/foo/p0-domain -> 0)
            let tier = b
                .split('/')
                .next_back()
                .and_then(|seg| {
                    let seg_lower = seg.to_lowercase();
                    if seg_lower.starts_with('p') {
                        seg_lower
                            .strip_prefix('p')
                            .unwrap_or(&seg_lower)
                            .chars()
                            .take_while(|c| c.is_ascii_digit())
                            .collect::<String>()
                            .parse::<u32>()
                            .ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(99);
            (tier, b.clone())
        })
        .collect();
    ordered_branches.sort_by_key(|(tier, _)| *tier);

    // Show plan
    println!("\n  Merge order (non-overlapping, by tier):");
    let mut total_files = 0usize;
    for (tier, branch) in &ordered_branches {
        let files = &branch_files[branch];
        let safe_files: Vec<&String> = files
            .iter()
            .filter(|f| !overlap_files.contains(f))
            .collect();
        if safe_files.is_empty() {
            continue;
        }
        println!(
            "    {} {} — {} file(s)",
            format!("T{}", tier).cyan(),
            branch,
            safe_files.len()
        );
        for f in &safe_files {
            println!("      {}", f);
        }
        total_files += safe_files.len();
    }

    if !overlap_winner.is_empty() {
        println!("\n  Overlap resolution (most recent branch wins):");
        for (file, winner) in &overlap_winner {
            println!("    {} ← {}", file, winner.cyan());
        }
        total_files += overlap_winner.len();
    }

    if !force {
        println!(
            "\n  {} Dry run — {} file(s) would be merged. Pass {} to execute.",
            "\u{26a0}".yellow(),
            total_files,
            "--force".bold()
        );
        return Ok(());
    }

    // Execute merge — Phase 1: non-overlapping files in tier order
    let root = repo_root()?;
    let root_path = Path::new(&root);
    let mut merged_count = 0usize;
    let mut errors = Vec::new();

    for (_tier, branch) in &ordered_branches {
        let files = &branch_files[branch];
        let safe_files: Vec<String> = files
            .iter()
            .filter(|f| !overlap_files.contains(f))
            .cloned()
            .collect();

        if safe_files.is_empty() {
            continue;
        }

        // git checkout <branch> -- <files>
        let mut args = vec!["checkout".to_string(), branch.clone(), "--".to_string()];
        args.extend(safe_files.iter().cloned());

        let output = Command::new("git")
            .args(&args)
            .current_dir(root_path)
            .output()?;

        if output.status.success() {
            println!(
                "  {} Merged {} file(s) from {}",
                "\u{2713}".green(),
                safe_files.len(),
                branch.cyan()
            );
            merged_count += safe_files.len();
        } else {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            println!(
                "  {} Failed to merge from {}: {}",
                "\u{2717}".red(),
                branch,
                err
            );
            errors.push((branch.clone(), err));
        }
    }

    // Execute merge — Phase 2: overlapping files from winner branches
    // Group overlap files by winner branch for batch checkout
    let mut winner_files: HashMap<String, Vec<String>> = HashMap::new();
    for (file, winner) in &overlap_winner {
        winner_files
            .entry(winner.clone())
            .or_default()
            .push(file.clone());
    }

    for (branch, files) in &winner_files {
        let mut args = vec!["checkout".to_string(), branch.clone(), "--".to_string()];
        args.extend(files.iter().cloned());

        let output = Command::new("git")
            .args(&args)
            .current_dir(root_path)
            .output()?;

        if output.status.success() {
            println!(
                "  {} Cherry-picked {} overlapping file(s) from {}",
                "\u{2713}".green(),
                files.len(),
                branch.cyan()
            );
            merged_count += files.len();
        } else {
            let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
            println!(
                "  {} Failed to cherry-pick from {}: {}",
                "\u{2717}".red(),
                branch,
                err
            );
            errors.push((branch.clone(), err));
        }
    }

    // ── Merge Integrity Check (ADR-2026-04-13-1800) ─────────────────────────
    // Verify every worktree's added lines are present on main after merge.
    // This catches the "last write wins" problem where git checkout from
    // one branch silently drops additions from another branch.
    println!("\n  Verifying merge integrity...");
    let mut integrity_failures: Vec<(String, String, usize)> = Vec::new(); // (branch, file, missing_lines)

    for (_, branch) in &ordered_branches {
        // Get what this branch added vs main (before our merge)
        let diff_output = Command::new("git")
            .args(["diff", &format!("{}...{}", main, branch), "--unified=0"])
            .current_dir(root_path)
            .output();

        let diff_text = match diff_output {
            Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).to_string(),
            _ => continue,
        };

        // Parse added lines from the diff (lines starting with + but not +++)
        let mut current_file = String::new();
        let mut missing_count = 0usize;

        for line in diff_text.lines() {
            if line.starts_with("+++ b/") {
                // Check previous file's missing lines
                if missing_count > 0 {
                    integrity_failures.push((branch.clone(), current_file.clone(), missing_count));
                }
                current_file = line.strip_prefix("+++ b/").unwrap_or("").to_string();
                missing_count = 0;
            } else if line.starts_with('+') && !line.starts_with("+++") {
                // This is an added line — verify it exists in the working tree
                let added_content = &line[1..]; // strip the leading +
                if added_content.trim().is_empty() {
                    continue; // skip blank lines
                }
                // Read the file from working tree and check if the line is present
                let file_path = root_path.join(&current_file);
                if let Ok(contents) = std::fs::read_to_string(&file_path) {
                    if !contents.contains(added_content.trim()) {
                        missing_count += 1;
                    }
                }
            }
        }
        // Check last file
        if missing_count > 0 {
            integrity_failures.push((branch.clone(), current_file, missing_count));
        }
    }

    if !integrity_failures.is_empty() {
        println!(
            "\n  {} MERGE INCOMPLETE — code from worktree agents was dropped:",
            "\u{2717}".red().bold()
        );
        for (branch, file, count) in &integrity_failures {
            println!(
                "    {} {} lines from {} missing in {}",
                "\u{2717}".red(),
                count,
                branch.cyan(),
                file.yellow()
            );
        }
        println!(
            "\n  Fix: use {} on the affected files to manually merge both branches' changes.",
            "git merge <branch>".bold()
        );
        // Don't proceed to cargo check — merge is incomplete
        anyhow::bail!(
            "Merge integrity check failed: {} file(s) have missing lines from worktree agents",
            integrity_failures.len()
        );
    } else {
        println!(
            "  {} All worktree additions verified on main",
            "\u{2713}".green()
        );
    }

    // Run cargo check as gate
    println!("\n  Running cargo check --workspace ...");
    let check = Command::new("cargo")
        .args(["check", "--workspace"])
        .current_dir(root_path)
        .status()?;

    if check.success() {
        println!("  {} cargo check passed", "\u{2713}".green());
    } else {
        println!(
            "  {} cargo check FAILED — merged files may have conflicts",
            "\u{2717}".red()
        );
    }

    // Summary
    println!(
        "\n  {} Merged {} file(s) from {} branch(es).",
        "\u{2500}".repeat(3),
        merged_count,
        ordered_branches.len()
    );
    if !errors.is_empty() {
        println!("  {} error(s) encountered.", errors.len());
    }

    Ok(())
}

/// One entry of `git worktree list --porcelain`.
struct WtRecord {
    path: String,
    head: String,
    branch: Option<String>,
    /// `Some(reason)` when locked; the reason may be empty.
    locked: Option<String>,
}

/// Every worktree git lists, the main checkout first.
fn worktree_records() -> anyhow::Result<Vec<WtRecord>> {
    let output = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .output()?;
    if !output.status.success() {
        anyhow::bail!(
            "git worktree list failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let mut out: Vec<WtRecord> = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some(p) = line.strip_prefix("worktree ") {
            out.push(WtRecord {
                path: p.to_string(),
                head: String::new(),
                branch: None,
                locked: None,
            });
        } else if let Some(r) = out.last_mut() {
            if let Some(h) = line.strip_prefix("HEAD ") {
                r.head = h.to_string();
            } else if let Some(b) = line.strip_prefix("branch ") {
                r.branch = Some(b.strip_prefix("refs/heads/").unwrap_or(b).to_string());
            } else if line == "locked" {
                r.locked = Some(String::new());
            } else if let Some(why) = line.strip_prefix("locked ") {
                r.locked = Some(why.to_string());
            }
        }
    }
    Ok(out)
}

/// `git <args>` in the current directory (or `dir`): its trimmed stdout when it succeeds.
fn git_text(args: &[&str], dir: Option<&str>) -> Option<String> {
    let mut c = Command::new("git");
    if let Some(d) = dir {
        c.args(["-C", d]);
    }
    let o = c.args(args).output().ok()?;
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

fn canonical(p: &Path) -> std::path::PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// One worktree as cleanup sees it: what was read, how it is classified, and
/// what `--force` did with it.
struct Classified {
    rec: WtRecord,
    facts: WorktreeFacts,
    class: Staleness,
    idle_days: i64,
    outcome: Option<String>,
}

impl Classified {
    fn class_name(&self) -> &'static str {
        match self.class {
            Staleness::Prune => "Prune",
            Staleness::Remove { .. } => "Remove",
            Staleness::Ask { .. } => "Ask",
            Staleness::Keep { .. } => "Keep",
        }
    }

    fn why(&self) -> String {
        match &self.class {
            Staleness::Prune => "its directory is gone: git worktree prune drops the entry".into(),
            Staleness::Remove { why } | Staleness::Ask { why } | Staleness::Keep { why } => {
                why.clone()
            }
        }
    }

    fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.rec.path,
            "branch": self.rec.branch,
            "head": self.rec.head,
            "class": self.class_name(),
            "why": self.why(),
            "ahead_of_main": self.facts.ahead_of_main,
            "idle_days": self.idle_days,
            "dirty": self.facts.dirty,
            "owner": self.facts.owner,
            "outcome": self.outcome,
        })
    }
}

/// Read and classify every worktree (ADR-2612031730 §1). `main` and its
/// upstream are what "on main" means; the grace is the project's
/// `supervise.branch_grace_days`.
fn classify_worktrees() -> anyhow::Result<Vec<Classified>> {
    let records = worktree_records()?;
    let main = main_branch();
    let upstream = git_text(
        &[
            "rev-parse",
            "--verify",
            "-q",
            "--symbolic-full-name",
            &format!("{main}@{{upstream}}"),
        ],
        None,
    );
    let mains: Vec<String> = std::iter::once(main.clone()).chain(upstream).collect();
    let main_root = records
        .first()
        .map(|r| std::path::PathBuf::from(&r.path))
        .unwrap_or_else(|| ".".into());
    let grace = crate::commands::supervise::read_config(&main_root)?.branch_grace_days;
    let state = canonical(&crate::commands::supervise::state_dir());
    let here = git_text(&["rev-parse", "--show-toplevel"], None).map(|p| canonical(Path::new(&p)));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let now_days = now / 86_400;
    let mut out = Vec::new();
    for (i, rec) in records.into_iter().enumerate() {
        let is_main = i == 0;
        let missing_dir = !Path::new(&rec.path).is_dir();
        let owner = if canonical(Path::new(&rec.path)).starts_with(&state) {
            Owner::Supervisor
        } else {
            Owner::Other
        };
        let branch_exists = match &rec.branch {
            Some(b) => git_text(
                &["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")],
                None,
            )
            .is_some(),
            // A supervisor's detached checkout is of its ADR's branch: does that branch still exist, here or on a remote?
            None if owner == Owner::Supervisor => Path::new(&rec.path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .and_then(|n| {
                    n.strip_prefix("view-")
                        .or_else(|| n.strip_prefix("work-"))
                        .map(str::to_string)
                })
                .map(|id| hexa_core::ports::supervisor::branch_for(&id))
                .is_some_and(|b| {
                    git_text(
                        &["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")],
                        None,
                    )
                    .is_some()
                        || git_text(
                            &[
                                "for-each-ref",
                                "--count=1",
                                "--format=%(refname)",
                                &format!("refs/remotes/*/{b}"),
                            ],
                            None,
                        )
                        .is_some_and(|s| !s.is_empty())
                }),
            None => false,
        };
        let head_on_main = !rec.head.is_empty()
            && mains
                .iter()
                .any(|m| git_text(&["merge-base", "--is-ancestor", &rec.head, m], None).is_some());
        let mut not_main: Vec<&str> = vec!["rev-list", "--count", &rec.head, "--not"];
        not_main.extend(mains.iter().map(String::as_str));
        let ahead_of_main = if rec.head.is_empty() {
            0
        } else {
            git_text(&not_main, None)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0)
        };
        let dirty = if missing_dir {
            0
        } else {
            match git_text(&["status", "--porcelain"], Some(&rec.path)) {
                Some(s) => {
                    u32::try_from(s.lines().filter(|l| !l.is_empty()).count()).unwrap_or(u32::MAX)
                }
                // Unreadable is not clean.
                None => u32::MAX,
            }
        };
        let committed = git_text(&["log", "-1", "--format=%ct", &rec.head], None)
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(now);
        let idle_days = (now - committed).max(0) / 86_400;
        let facts = WorktreeFacts {
            path: rec.path.clone(),
            branch: rec.branch.clone(),
            branch_exists,
            head_on_main,
            ahead_of_main,
            dirty,
            last_commit_days: now_days - idle_days,
            missing_dir,
            is_main,
            owner,
        };
        let mut class = classify(&facts, now_days, grace);
        // Two things git itself guards, kept whatever the class: a locked
        // worktree (an agent at work in it), and the checkout this runs in.
        if !matches!(class, Staleness::Keep { .. }) {
            if let Some(why) = &rec.locked {
                let why = if why.is_empty() {
                    "no reason given".to_string()
                } else {
                    why.clone()
                };
                class = Staleness::Keep {
                    why: format!("it is locked ({why})"),
                };
            } else if !is_main
                && here
                    .as_ref()
                    .is_some_and(|h| *h == canonical(Path::new(&rec.path)))
            {
                class = Staleness::Keep {
                    why: "this command runs in it".into(),
                };
            }
        }
        out.push(Classified {
            rec,
            facts,
            class,
            idle_days,
            outcome: None,
        });
    }
    Ok(out)
}

/// Classify every worktree, and with `force` prune the `Prune` entries and
/// remove the `Remove` worktrees (ADR-2612031730 §2). `Ask` and `Keep` are
/// never touched.
///
/// `git worktree remove` runs without `--force`, so git refuses a worktree with
/// modified or untracked files and nothing uncommitted is lost. A branch goes
/// with its worktree only when it is merged into main.
async fn cleanup(force: bool, json: bool) -> anyhow::Result<()> {
    let mut wts = classify_worktrees()?;
    let mains: Vec<String> = {
        let main = main_branch();
        let up = git_text(
            &[
                "rev-parse",
                "--verify",
                "-q",
                "--symbolic-full-name",
                &format!("{main}@{{upstream}}"),
            ],
            None,
        );
        std::iter::once(main).chain(up).collect()
    };
    let mut failed = 0usize;
    if force {
        if wts.iter().any(|w| matches!(w.class, Staleness::Prune)) {
            let pruned = Command::new("git").args(["worktree", "prune"]).output()?;
            let listed: Vec<String> = worktree_records()?.into_iter().map(|r| r.path).collect();
            for w in wts
                .iter_mut()
                .filter(|w| matches!(w.class, Staleness::Prune))
            {
                w.outcome = Some(if !listed.contains(&w.rec.path) {
                    "pruned".into()
                } else {
                    failed += 1;
                    format!(
                        "not pruned: {}",
                        String::from_utf8_lossy(&pruned.stderr).trim()
                    )
                });
            }
        }
        for w in wts
            .iter_mut()
            .filter(|w| matches!(w.class, Staleness::Remove { .. }))
        {
            let r = Command::new("git")
                .args(["worktree", "remove", &w.rec.path])
                .output()?;
            if !r.status.success() {
                failed += 1;
                w.outcome = Some(format!(
                    "not removed: {}",
                    String::from_utf8_lossy(&r.stderr).trim()
                ));
                continue;
            }
            let merged_branch = w.rec.branch.as_ref().filter(|b| {
                w.facts.branch_exists
                    && mains.iter().any(|m| {
                        git_text(
                            &["merge-base", "--is-ancestor", &format!("refs/heads/{b}"), m],
                            None,
                        )
                        .is_some()
                    })
            });
            w.outcome = Some(match (merged_branch, &w.rec.branch) {
                (Some(b), _) => match Command::new("git").args(["branch", "-D", b]).output() {
                    Ok(o) if o.status.success() => format!(
                        "removed; branch {b} deleted (was {})",
                        &w.rec.head[..w.rec.head.len().min(12)]
                    ),
                    Ok(o) => format!(
                        "removed; branch {b} kept: {}",
                        String::from_utf8_lossy(&o.stderr)
                            .lines()
                            .next()
                            .unwrap_or("")
                            .trim()
                    ),
                    Err(e) => format!("removed; branch {b} kept: {e}"),
                },
                (None, Some(b)) => format!("removed; branch {b} kept: it is not merged"),
                (None, None) => "removed".into(),
            });
        }
    }

    if json {
        let list: Vec<serde_json::Value> = wts.iter().map(Classified::json).collect();
        println!("{}", serde_json::to_string(&list)?);
    } else {
        println!("{}", "Worktree Cleanup".bold());
        println!("{}", "\u{2500}".repeat(60));
        for w in &wts {
            let branch = w.rec.branch.clone().unwrap_or_else(|| "(detached)".into());
            let class = match w.class {
                Staleness::Remove { .. } | Staleness::Prune => w.class_name().green(),
                Staleness::Ask { .. } => w.class_name().yellow(),
                Staleness::Keep { .. } => w.class_name().normal(),
            };
            let mut line = format!(
                "  {class:<6}  {}  {}  {}",
                branch.cyan(),
                w.rec.path,
                w.why()
            );
            if let Some(o) = &w.outcome {
                line.push_str(&format!("  [{o}]"));
            }
            println!("{line}");
        }
        if !force {
            println!(
                "\n  {} Dry run: {} removes what is marked to remove and prunes what is marked to prune. Ask and Keep are never touched.",
                "\u{26a0}".yellow(),
                "--force".bold()
            );
        } else {
            let removed = wts
                .iter()
                .filter(|w| {
                    w.outcome
                        .as_deref()
                        .is_some_and(|o| o.starts_with("removed"))
                })
                .count();
            let pruned = wts
                .iter()
                .filter(|w| w.outcome.as_deref() == Some("pruned"))
                .count();
            println!("\n  Removed {removed} worktree(s), pruned {pruned} entr(ies).");
        }
    }
    if failed > 0 {
        anyhow::bail!("{failed} worktree(s) could not be removed or pruned; each says why");
    }
    Ok(())
}

// ============================================================
//  Merge-team CLI surface (ADR-2026-05-08-1126 P5)
// ============================================================
