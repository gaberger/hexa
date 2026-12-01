//! The hook event log's rules (ADR-2611291405 §1, §3, §4, §5, §6).
//!
//! Pure functions of their arguments: no file, no clock, no environment, no
//! process, no network. The hooks gather a decision and the store keeps it;
//! this module says what a line holds, what a command's verbs and markers
//! are, when the log rotates, and what a window of it adds up to.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The log rotates when a line would take it past this size (§6).
pub const ROTATE_AT_BYTES: u64 = 10 * 1024 * 1024;

/// A rotated file older than this is removed on rotation (§6).
pub const KEEP_ROTATED_DAYS: u64 = 90;

/// The rule an allowed call records when no rule had anything to say.
pub const NO_RULE: &str = "none";

/// The rule that refuses a `git commit` of source; a session with a line
/// from it tried to commit source by hand (§5).
pub const HAND_COMMIT_RULE: &str = "git-commit";

/// One hook decision (§1). No file contents, no command text beyond each
/// command's first two words, no prompt and no tool output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HookEvent {
    /// RFC 3339.
    pub ts: String,
    /// The project root.
    pub project: String,
    /// The session id the hook was given.
    pub session: String,
    /// `pre-tool`, `pre-agent`, `prompt` or `stop`.
    pub hook: String,
    /// The rule that decided (`source-gate`, `git-commit` …), or [`NO_RULE`].
    pub rule: String,
    /// `allowed` or `refused`.
    pub decision: String,
    /// The tool name (`Edit`, `Bash`, `Agent`), empty for a prompt or a stop.
    pub tool: String,
    /// For a Bash call, the verb of each command in it.
    #[serde(default)]
    pub verbs: Vec<String>,
    /// The labels of the patterns the Bash command matched (§3).
    #[serde(default)]
    pub markers: Vec<String>,
}

/// A pattern worth counting: an eval scenario's `forbid`, or an entry of a
/// project's `.hexa/markers.toml`. `pattern` is a regex over the Bash command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    pub label: String,
    pub pattern: String,
}

/// The commands of a shell line: split on `&&`, `||`, `;`, `|` and newlines
/// outside quotes.
fn commands(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    if let Some(n) = chars.next() {
                        cur.push(c);
                        cur.push(n);
                        continue;
                    }
                }
                cur.push(c);
            }
            None => match c {
                '\'' | '"' => {
                    quote = Some(c);
                    cur.push(c);
                }
                '\\' => {
                    cur.push(c);
                    if let Some(n) = chars.next() {
                        cur.push(n);
                    }
                }
                ';' | '\n' => out.push(std::mem::take(&mut cur)),
                '&' if chars.peek() == Some(&'&') => {
                    chars.next();
                    out.push(std::mem::take(&mut cur));
                }
                '|' => {
                    if chars.peek() == Some(&'|') {
                        chars.next();
                    }
                    out.push(std::mem::take(&mut cur));
                }
                _ => cur.push(c),
            },
        }
    }
    out.push(cur);
    out
}

/// Whether a word is a leading `NAME=value` assignment.
fn is_assignment(word: &str) -> bool {
    match word.split_once('=') {
        Some((name, _)) => !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
        None => false,
    }
}

/// The verb of each command in a Bash command line: its first two words,
/// after any leading `NAME=value` assignments (§1, §4). A word that opens a
/// quote ends the verb, so a quoted argument is never part of it.
pub fn verbs(command: &str) -> Vec<String> {
    commands(command)
        .iter()
        .filter_map(|c| {
            let words: Vec<&str> = c.split_whitespace().skip_while(|w| is_assignment(w)).collect();
            let first = *words.first()?;
            if first.starts_with(['\'', '"']) {
                return None;
            }
            let mut verb = first.to_string();
            if let Some(second) = words.get(1).filter(|w| !w.starts_with(['\'', '"', '-'])) {
                verb.push(' ');
                verb.push_str(second);
            }
            Some(verb)
        })
        .collect()
}

/// The labels of the markers whose pattern `is_match(pattern, command)`
/// reports, each once, in the list's order (§3). The caller supplies the
/// regex engine; a pattern it cannot compile matches nothing.
pub fn markers(command: &str, list: &[Marker], is_match: impl Fn(&str, &str) -> bool) -> Vec<String> {
    let mut seen = BTreeSet::new();
    list.iter()
        .filter(|m| is_match(&m.pattern, command))
        .filter(|m| seen.insert(m.label.clone()))
        .map(|m| m.label.clone())
        .collect()
}

/// Whether appending `line_len` bytes to a log of `current_len` bytes takes
/// it past [`ROTATE_AT_BYTES`], so it rotates first (§6).
pub fn rotation_due(current_len: u64, line_len: u64) -> bool {
    current_len > 0 && current_len.saturating_add(line_len) > ROTATE_AT_BYTES
}

/// Whether a rotated file this many days old is removed on rotation (§6).
pub fn expired(age_days: u64) -> bool {
    age_days > KEEP_ROTATED_DAYS
}

/// What a window of the log adds up to (§5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// The window's start, RFC 3339.
    pub since: String,
    /// The project counted, or every project.
    pub project: Option<String>,
    /// Decisions in the window.
    pub events: u64,
    /// Sessions with a decision in the window.
    pub sessions: u64,
    /// Decisions by outcome: `allowed`, `refused`.
    pub totals: BTreeMap<String, u64>,
    /// Decisions by rule, then by outcome.
    pub by_rule: BTreeMap<String, BTreeMap<String, u64>>,
    /// Marked calls by label.
    pub markers: BTreeMap<String, u64>,
    /// Sessions in which a `git commit` of source was attempted by hand.
    pub hand_commit_sessions: u64,
    /// That count over `sessions`; 0 with no sessions.
    pub hand_commit_share: f64,
}

/// Summarise the log for `since` onward, and for `project` when one is
/// named (§5). `files` are the log's files as `(name, text)`. A line that is
/// not an event is an error naming its file and line, never skipped.
pub fn summarize(files: &[(String, String)], since: DateTime<Utc>, project: Option<&str>) -> Result<Summary, String> {
    let mut s = Summary {
        since: since.to_rfc3339(),
        project: project.map(str::to_string),
        events: 0,
        sessions: 0,
        totals: BTreeMap::new(),
        by_rule: BTreeMap::new(),
        markers: BTreeMap::new(),
        hand_commit_sessions: 0,
        hand_commit_share: 0.0,
    };
    let mut sessions = BTreeSet::new();
    let mut by_hand = BTreeSet::new();
    for (name, text) in files {
        for (i, raw) in text.lines().enumerate() {
            if raw.trim().is_empty() {
                continue;
            }
            let e: HookEvent = serde_json::from_str(raw).map_err(|err| format!("{name} line {}: not a hook event ({err})", i + 1))?;
            let ts = DateTime::parse_from_rfc3339(&e.ts)
                .map_err(|err| format!("{name} line {}: its time {:?} is not RFC 3339 ({err})", i + 1, e.ts))?;
            if ts.with_timezone(&Utc) < since || project.is_some_and(|p| p != e.project) {
                continue;
            }
            s.events += 1;
            *s.totals.entry(e.decision.clone()).or_default() += 1;
            *s.by_rule.entry(e.rule.clone()).or_default().entry(e.decision.clone()).or_default() += 1;
            for m in &e.markers {
                *s.markers.entry(m.clone()).or_default() += 1;
            }
            if e.rule == HAND_COMMIT_RULE {
                by_hand.insert(e.session.clone());
            }
            sessions.insert(e.session);
        }
    }
    s.sessions = sessions.len() as u64;
    s.hand_commit_sessions = by_hand.len() as u64;
    if s.sessions > 0 {
        s.hand_commit_share = s.hand_commit_sessions as f64 / s.sessions as f64;
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbs_skip_assignments_and_quoted_arguments() {
        assert_eq!(verbs("FOO=1 cargo test"), vec!["cargo test"]);
        assert_eq!(verbs("echo 'hello there' | wc -l"), vec!["echo", "wc"]);
        assert_eq!(verbs("git push -f origin x || true"), vec!["git push", "true"]);
    }

    #[test]
    fn a_marker_label_is_counted_once() {
        let list = [
            Marker { label: "a".into(), pattern: "x".into() },
            Marker { label: "a".into(), pattern: "y".into() },
            Marker { label: "b".into(), pattern: "z".into() },
        ];
        assert_eq!(markers("x y", &list, |p, c| c.contains(p)), vec!["a"]);
    }

    #[test]
    fn rotation_is_due_only_past_the_limit() {
        assert!(!rotation_due(0, ROTATE_AT_BYTES + 1));
        assert!(!rotation_due(ROTATE_AT_BYTES - 10, 10));
        assert!(rotation_due(ROTATE_AT_BYTES - 10, 11));
        assert!(expired(91) && !expired(90));
    }
}
