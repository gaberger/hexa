//! `hexa ask`: an agent puts a question to the person where the hexa panel
//! shows it, each option a button. The record is `.hexa/asks.jsonl` in this
//! checkout, append-only; `hexa ask answer` records the person's pick and
//! prints the command it chose. Nothing here runs that command.

use anyhow::{bail, Context};
use clap::Subcommand;
use hexa_core::ports::ask::{self, Ask, AskEvent};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Subcommand, Debug)]
pub enum AskAction {
    /// Put a question to the person; asking again under an id replaces it
    Add {
        /// kebab-case, e.g. push-main
        id: String,
        #[arg(long)]
        question: String,
        /// `<label>=<command>`, once per answer; an empty command runs nothing
        #[arg(long = "option")]
        options: Vec<String>,
    },
    /// The open questions, oldest first
    List {
        #[arg(long)]
        json: bool,
    },
    /// Take back an open question whose work got done another way, saying why
    Withdraw {
        id: String,
        #[arg(long)]
        why: String,
    },
    /// Record the person's answer, and print the command it chose
    Answer {
        id: String,
        /// The option's label
        option: String,
        /// Who answered (default: git user.name)
        #[arg(long)]
        by: Option<String>,
    },
}

fn record_path() -> anyhow::Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    let root = std::process::Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(&cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .unwrap_or(cwd);
    Ok(root.join(".hexa/asks.jsonl"))
}

fn read(path: &Path) -> anyhow::Result<Vec<AskEvent>> {
    let Ok(text) = std::fs::read_to_string(path) else { return Ok(Vec::new()) };
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, l)| serde_json::from_str(l).with_context(|| format!("{}:{}: not an ask record", path.display(), i + 1)))
        .collect()
}

fn append(path: &Path, e: &AskEvent) -> anyhow::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(f, "{}", serde_json::to_string(e)?)?;
    Ok(())
}

/// The questions open in the checkout at `root`, for the stop hook: a
/// session waiting on the person's answer is not sent back to finish.
pub(crate) fn open_in(root: &Path) -> Vec<Ask> {
    read(&root.join(".hexa/asks.jsonl")).map(|e| ask::open(&e)).unwrap_or_default()
}

/// The answers the session has not been handed, each marked delivered as it
/// is taken: the panel's message to the agent can be lost (four answers
/// pressed in 27 seconds reached the session as one), so the hooks hand them
/// over too, once each.
pub(crate) fn take_undelivered(root: &Path) -> Vec<ask::Answered> {
    let path = root.join(".hexa/asks.jsonl");
    let out = read(&path).map(|e| ask::undelivered(&e)).unwrap_or_default();
    let now = chrono::Utc::now().to_rfc3339();
    for a in &out {
        let _ = append(&path, &AskEvent::Delivered { id: a.ask.id.clone(), at: now.clone() });
    }
    out
}

/// The text that hands answers to the agent.
pub(crate) fn answers_text(answers: &[ask::Answered]) -> String {
    answers
        .iter()
        .map(|a| {
            let run = if a.option.command.is_empty() { "carry it out".to_string() } else { format!("run `{}`", a.option.command) };
            format!("- \"{}\": {} (by {}); {run}", a.ask.question, a.option.label, a.by)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn run(action: AskAction) -> anyhow::Result<()> {
    let path = record_path()?;
    let now = chrono::Utc::now().to_rfc3339();
    match action {
        AskAction::Add { id, question, options } => {
            let options = options.iter().map(|o| ask::parse_option(o)).collect::<Result<Vec<_>, _>>().map_err(anyhow::Error::msg)?;
            let a = Ask { id, question, options, at: now };
            ask::check(&a).map_err(anyhow::Error::msg)?;
            append(&path, &AskEvent::Ask(a.clone()))?;
            println!("asked {}: {} (the hexa panel shows it)", a.id, a.question);
        }
        AskAction::List { json } => {
            let open = ask::open(&read(&path)?);
            if json {
                println!("{}", serde_json::to_string(&open)?);
            } else if open.is_empty() {
                println!("nothing is waiting on you");
            } else {
                for a in &open {
                    let labels: Vec<&str> = a.options.iter().map(|o| o.label.as_str()).collect();
                    println!("{}  {}  [{}]", a.id, a.question, labels.join(" | "));
                }
            }
        }
        AskAction::Withdraw { id, why } => {
            if why.trim().is_empty() {
                bail!("--why is required: say what made the question moot");
            }
            if !ask::open(&read(&path)?).iter().any(|a| a.id == id) {
                bail!("no open ask `{id}`");
            }
            append(&path, &AskEvent::Withdrawn { id: id.clone(), why: why.trim().to_string(), at: now })?;
            println!("{id}: withdrawn ({})", why.trim());
        }
        AskAction::Answer { id, option, by } => {
            let open = ask::open(&read(&path)?);
            let chosen = match ask::choose(&open, &id, &option) {
                Ok(o) => o.clone(),
                Err(e) => bail!(e),
            };
            let by = by.unwrap_or_else(|| {
                std::process::Command::new("git")
                    .args(["config", "user.name"])
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "person".into())
            });
            append(&path, &AskEvent::Answer { id: id.clone(), option: option.clone(), by: by.clone(), at: now })?;
            println!("{id}: {option} (by {by})");
            if !chosen.command.is_empty() {
                println!("command: {}", chosen.command);
            }
        }
    }
    Ok(())
}
