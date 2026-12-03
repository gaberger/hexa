//! A question an agent puts to the person, with the answers it offers, each
//! naming the command that carries it out (empty: nothing to run). The record
//! is append-only events; what is open is folded from them here.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskOption {
    pub label: String,
    #[serde(default)]
    pub command: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub id: String,
    pub question: String,
    pub options: Vec<AskOption>,
    #[serde(default)]
    pub at: String,
}

/// One line of the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AskEvent {
    Ask(Ask),
    Answer { id: String, option: String, by: String, at: String },
    /// The answer to `id` was handed to the agent's session.
    Delivered { id: String, at: String },
    /// The agent took `id` back unanswered: its work got done another way.
    Withdrawn { id: String, why: String, at: String },
}

/// An answer the agent's session has not been handed yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    pub ask: Ask,
    pub option: AskOption,
    pub by: String,
}

/// Answers not yet delivered, oldest first: each answer to the ask it
/// answered, unless a `Delivered` for its id came after it.
pub fn undelivered(events: &[AskEvent]) -> Vec<Answered> {
    let mut asked: Vec<Ask> = Vec::new();
    let mut out: Vec<Answered> = Vec::new();
    for e in events {
        match e {
            AskEvent::Ask(a) => {
                asked.retain(|o| o.id != a.id);
                asked.push(a.clone());
            }
            AskEvent::Answer { id, option, by, .. } => {
                out.retain(|x| &x.ask.id != id);
                if let Some(a) = asked.iter().find(|a| &a.id == id) {
                    let o = a.options.iter().find(|o| &o.label == option).cloned().unwrap_or(AskOption { label: option.clone(), command: String::new() });
                    out.push(Answered { ask: a.clone(), option: o, by: by.clone() });
                }
            }
            AskEvent::Delivered { id, .. } => out.retain(|x| &x.ask.id != id),
            AskEvent::Withdrawn { id, .. } => asked.retain(|a| &a.id != id),
        }
    }
    out
}

/// `label=command`, split at the first `=`; the command may be empty.
pub fn parse_option(s: &str) -> Result<AskOption, String> {
    let (label, command) = s.split_once('=').unwrap_or((s, ""));
    let label = label.trim();
    if label.is_empty() {
        return Err(format!("`{s}`: an option is `<label>=<command>`, and the label may not be empty"));
    }
    Ok(AskOption { label: label.into(), command: command.trim().into() })
}

/// An ask is well formed: an id, a question and at least one option, labels unique.
pub fn check(a: &Ask) -> Result<(), String> {
    if a.id.trim().is_empty() || a.id.contains(char::is_whitespace) {
        return Err("an ask needs an id with no spaces".into());
    }
    if a.question.trim().is_empty() {
        return Err("an ask needs a question".into());
    }
    if a.options.is_empty() {
        return Err("an ask needs at least one --option <label>=<command>".into());
    }
    for (i, o) in a.options.iter().enumerate() {
        if a.options[..i].iter().any(|p| p.label == o.label) {
            return Err(format!("option `{}` is given twice", o.label));
        }
    }
    Ok(())
}

/// The asks still open, oldest first: the last ask under each id, unless an
/// answer came after it.
pub fn open(events: &[AskEvent]) -> Vec<Ask> {
    let mut out: Vec<Ask> = Vec::new();
    for e in events {
        match e {
            AskEvent::Ask(a) => {
                out.retain(|o| o.id != a.id);
                out.push(a.clone());
            }
            AskEvent::Answer { id, .. } | AskEvent::Withdrawn { id, .. } => out.retain(|o| &o.id != id),
            AskEvent::Delivered { .. } => {}
        }
    }
    out
}

/// The option `label` names in the open ask `id`, or why there is none.
pub fn choose<'a>(open: &'a [Ask], id: &str, label: &str) -> Result<&'a AskOption, String> {
    let a = open.iter().find(|a| a.id == id).ok_or_else(|| format!("no open ask `{id}`"))?;
    a.options.iter().find(|o| o.label == label).ok_or_else(|| {
        let labels: Vec<&str> = a.options.iter().map(|o| o.label.as_str()).collect();
        format!("`{label}` is not an answer to `{id}`; the answers are: {}", labels.join(", "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(id: &str, q: &str) -> AskEvent {
        AskEvent::Ask(Ask { id: id.into(), question: q.into(), options: vec![parse_option("A=x").unwrap()], at: String::new() })
    }

    #[test]
    fn the_last_ask_under_an_id_is_open_until_answered() {
        let ev = vec![ask("a", "1"), ask("b", "2"), ask("a", "3")];
        let o = open(&ev);
        assert_eq!(o.iter().map(|a| a.question.as_str()).collect::<Vec<_>>(), ["2", "3"]);
        let mut ev = ev;
        ev.push(AskEvent::Answer { id: "a".into(), option: "A".into(), by: "p".into(), at: String::new() });
        assert_eq!(open(&ev).len(), 1);
        assert!(choose(&open(&ev), "b", "A").is_ok());
        assert!(choose(&open(&ev), "b", "Z").unwrap_err().contains("A"));
    }

    #[test]
    fn an_option_splits_at_the_first_equals() {
        assert_eq!(parse_option("Run it=hexa loop gate 'a=b'").unwrap().command, "hexa loop gate 'a=b'");
        assert_eq!(parse_option("No").unwrap().command, "");
        assert!(parse_option("=x").is_err());
    }
}
