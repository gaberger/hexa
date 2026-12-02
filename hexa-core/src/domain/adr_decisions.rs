//! The numbered decisions of an ADR (ADR-2611291407 §4).
//!
//! Pure functions of their arguments: no file, no clock, no environment, no
//! process, no network. The board, the spec author and the graph extractor
//! all read decisions here, so the three never disagree on what one is.

use serde::{Deserialize, Serialize};

/// One numbered decision at the left margin of an ADR's `## Decision`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionRef {
    /// The ADR's id, `ADR-2611291407`.
    pub adr: String,
    /// `§n`.
    pub section: String,
    /// `<ADR id>§<n>`.
    pub id: String,
    /// The bold lead sentence, or the first sentence when there is none.
    pub label: String,
    /// 1-based line of the decision's first line in the ADR.
    pub line: usize,
    /// The ADR's status word, lower case.
    pub status: String,
    /// The ADR is Superseded, Rejected, Deprecated or Abandoned (§3).
    pub retired: bool,
    /// The decision's own text, from its number to the next decision.
    pub text: String,
    /// The backquoted paths in the decision's own text, in order, once each.
    pub paths: Vec<String>,
}

impl DecisionRef {
    /// The kind tag this decision's bold lead ends with, `process` or
    /// `constraint`; `None` for a behaviour decision (ADR-2612011643 §1).
    pub fn kind_tag(&self) -> Option<&'static str> {
        kind_tag(&self.text)
    }

    /// A behaviour decision: one with no kind tag. Only these become scenarios.
    pub fn is_behaviour(&self) -> bool {
        self.kind_tag().is_none()
    }
}

/// The kind tags a decision's bold lead may end with (ADR-2612011643 §1):
/// `process` for a step people or runners take, `constraint` for a rule on
/// later decisions. A decision with neither is behaviour.
pub(crate) const KIND_TAGS: &[&str] = &["process", "constraint"];

/// The kind tag a decision's bold lead ends with:
/// `1. **Measure the results (process).** …` gives `process`. `None` when the
/// lead has no tag, or the decision has no bold lead, which is behaviour.
/// Takes the decision's text with or without its `n. ` number.
pub fn kind_tag(decision_text: &str) -> Option<&'static str> {
    let text = decision_text.trim_start();
    let body = match text.split_once(". ") {
        Some((n, rest)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => text,
    };
    let rest = body.trim_start().strip_prefix("**")?;
    let (lead, _) = rest.split_once("**")?;
    let lead = lead.trim().trim_end_matches(['.', ':', ';', '!', '?']).trim_end().to_ascii_lowercase();
    KIND_TAGS.iter().copied().find(|t| lead.ends_with(&format!("({t})")))
}

/// Statuses that retire an ADR's decisions (§3).
pub const RETIRED_STATUSES: &[&str] = &["superseded", "rejected", "deprecated", "abandoned"];

/// Whether a status word retires the ADR's decisions.
pub fn is_retired(status: &str) -> bool {
    RETIRED_STATUSES.contains(&status.trim().to_ascii_lowercase().as_str())
}

/// The numbered decisions of the ADR `id` whose status is `status`.
///
/// The section is the one `numbered_decisions` reads: from the first line
/// that starts `## Decision` (not the file's first line) to the next `## `
/// heading. A decision is a line at the left margin that starts with digits
/// and `. `; its text runs to the next such line or the section's end.
pub fn decisions_of(id: &str, status: &str, content: &str) -> Vec<DecisionRef> {
    let status = status.trim().to_ascii_lowercase();
    let retired = is_retired(&status);
    let mut out: Vec<DecisionRef> = Vec::new();
    let mut in_section = false;
    let mut current: Option<(String, usize, Vec<String>)> = None;
    let finish = |cur: Option<(String, usize, Vec<String>)>, out: &mut Vec<DecisionRef>| {
        if let Some((n, line, lines)) = cur {
            let text = lines.join("\n").trim_end().to_string();
            let body = text.split_once(". ").map(|(_, r)| r).unwrap_or("");
            out.push(DecisionRef {
                adr: id.to_string(),
                section: format!("§{n}"),
                id: format!("{id}§{n}"),
                label: label_of(body),
                line,
                status: status.clone(),
                retired,
                paths: backquoted_paths(&text),
                text,
            });
        }
    };
    for (idx, line) in content.lines().enumerate() {
        if !in_section {
            if idx > 0 && line.starts_with("## Decision") {
                in_section = true;
            }
            continue;
        }
        if line.starts_with("## ") {
            break;
        }
        if let Some(n) = decision_number(line) {
            finish(current.take(), &mut out);
            current = Some((n, idx + 1, vec![line.to_string()]));
        } else if let Some((_, _, lines)) = current.as_mut() {
            lines.push(line.to_string());
        }
    }
    finish(current, &mut out);
    out
}

/// The `n` of a line `n. text` at the left margin.
fn decision_number(line: &str) -> Option<String> {
    let (n, rest) = line.split_once(". ")?;
    (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && !rest.is_empty()).then(|| n.to_string())
}

/// The bold lead (`**Rows are read.**` gives `Rows are read.`), or the first
/// sentence when the decision has none.
fn label_of(body: &str) -> String {
    let body = body.trim_start();
    if let Some(rest) = body.strip_prefix("**") {
        if let Some((lead, _)) = rest.split_once("**") {
            let lead = lead.trim();
            if !lead.is_empty() {
                return lead.to_string();
            }
        }
    }
    let flat: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.find(". ") {
        Some(i) => flat[..=i].to_string(),
        None => flat,
    }
}

/// Each backquoted span in `text` that reads as a project path: a `/`, an
/// extension, no whitespace and no placeholder or pattern characters. Every
/// piece between two backticks is a candidate, as the spec author reads
/// them: prose between spans holds whitespace, which no path may.
pub fn backquoted_paths(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let pieces: Vec<&str> = text.split('`').collect();
    for &span in pieces.iter().take(pieces.len().saturating_sub(1)).skip(1) {
        if is_path(span) && !out.iter().any(|o| o == span) {
            out.push(span.to_string());
        }
    }
    out
}

fn is_path(span: &str) -> bool {
    let has_extension = span
        .rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'))
        .is_some_and(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_alphanumeric()));
    span.contains('/')
        && has_extension
        && !span.contains(char::is_whitespace)
        && !span.contains(['<', '>', '*', '{', '}', '$', ':', '(', ')', '[', ']', '|'])
        && !span.starts_with('/')
        && !span.split('/').any(|c| c == ".." || c == "." || c.is_empty())
}

/// The ADR id a file name carries: `ADR-` and its leading digit segments
/// (`ADR-2611291407-each.md` gives `ADR-2611291407`).
pub fn adr_id_of(file_name: &str) -> Option<String> {
    let rest = file_name.strip_prefix("ADR-")?;
    let digits: Vec<&str> = rest
        .trim_end_matches(".md")
        .split('-')
        .take_while(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    (!digits.is_empty()).then(|| format!("ADR-{}", digits.join("-")))
}

/// The ADR's status word, lower case, from its `**Status:**` line (or a
/// `status:` line); empty when it has none.
pub fn status_of(content: &str) -> String {
    for line in content.lines() {
        let l = line.trim().trim_start_matches(['-', '>', ' ']).replace("**", "");
        let lower = l.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("status:") {
            return value
                .split(|c: char| !c.is_ascii_alphabetic())
                .find(|w| !w.is_empty())
                .unwrap_or("")
                .to_string();
        }
    }
    String::new()
}

/// The ADR's own id, from its `# ADR-…:` title; empty when it has none.
pub fn title_id(content: &str) -> String {
    content
        .lines()
        .find_map(|l| l.strip_prefix("# "))
        .and_then(|t| adr_id_of(t.split([':', ' ']).next().unwrap_or("")))
        .unwrap_or_default()
}

/// Every ADR id the text names other than `own`, in order, once each.
pub fn cited_adrs(content: &str, own: &str) -> Vec<String> {
    let bytes = content.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut from = 0;
    while let Some(at) = content[from..].find("ADR-") {
        let start = from + at;
        from = start + 4;
        if start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'-') {
            continue;
        }
        // Digits, then any number of `-digits`.
        let mut end = start + 4;
        let digits = |i: usize| bytes[i..].iter().take_while(|b| b.is_ascii_digit()).count();
        let first = digits(end);
        if first == 0 {
            continue;
        }
        end += first;
        while end + 1 < bytes.len() && bytes[end] == b'-' && digits(end + 1) > 0 {
            end += 1 + digits(end + 1);
        }
        let id = &content[start..end];
        if id != own && !out.iter().any(|o| o == id) {
            out.push(id.to_string());
        }
        from = end;
    }
    out
}

/// Words too common to say two texts are about the same thing.
const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "are", "was", "not", "its", "into", "when", "each", "any",
    "all", "but", "has", "have", "can", "one", "our", "you", "your", "what", "which", "who", "how", "than", "then",
];

/// How many of the query's words (three letters or more, any case, common
/// words aside) appear among the words of `haystack`: the rank of a
/// precedent (§6).
pub fn word_score(query: &str, haystack: &str) -> usize {
    let words = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() >= 3)
            .map(str::to_lowercase)
            .filter(|w| !STOP_WORDS.contains(&w.as_str()))
            .collect()
    };
    let hay = words(haystack);
    let mut q = words(query);
    q.sort();
    q.dedup();
    q.iter().filter(|w| hay.contains(w)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_decision_reads_its_label_line_and_paths() {
        let adr = "# ADR-7: X\n\n**Status:** Accepted\n\n## Decision\n\n1. **Lead.** In `src/a.rs`.\n2. Plain first. Then `b/c.rs` and `x`.\n   More `d/e.rs`.\n\n## Next\n3. Not one.\n";
        let d = decisions_of("ADR-7", "Accepted", adr);
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].id.as_str(), d[0].label.as_str(), d[0].line), ("ADR-7§1", "Lead.", 7));
        assert_eq!(d[0].paths, ["src/a.rs"]);
        assert_eq!(d[1].label, "Plain first.");
        assert_eq!(d[1].paths, ["b/c.rs", "d/e.rs"], "a span with no / is not a path");
        assert_eq!(d[1].status, "accepted");
        assert!(!d[1].retired);
    }

    #[test]
    fn a_kind_tag_ends_the_bold_lead_and_anything_else_is_behaviour() {
        let adr = "# ADR-8: X\n\n## Decision\n\n1. **Lists ready tasks.** `hexa plan ready`.\n\
                   2. **Measure the results (process).** A person reruns it.\n\
                   3. **Later ADRs compare grammars (Constraint)**. A rule.\n\
                   4. Plain text (process). No bold lead.\n\
                   5. **A (process) in the middle.** Still behaviour.\n";
        let d = decisions_of("ADR-8", "Accepted", adr);
        let kinds: Vec<Option<&str>> = d.iter().map(DecisionRef::kind_tag).collect();
        assert_eq!(kinds, [None, Some("process"), Some("constraint"), None, None]);
        assert!(d[0].is_behaviour() && !d[1].is_behaviour());
        assert_eq!(kind_tag("**Rule (constraint).** Body."), Some("constraint"), "without its number");
        assert_eq!(kind_tag("**Unclosed (process)."), None, "a lead with no closing ** has no tag");
    }

    #[test]
    fn placeholders_are_not_paths() {
        assert!(backquoted_paths("`docs/specs/<ADR>.json` `src/*.rs` `a/b.rs`") == ["a/b.rs"]);
        assert!(backquoted_paths("`../x/y.rs` `/etc/a.conf` `a/../b.rs` `a//b.rs`").is_empty(), "nothing outside the project");
    }

    #[test]
    fn ids_statuses_and_citations() {
        assert_eq!(adr_id_of("ADR-2611291407-each-numbered.md").as_deref(), Some("ADR-2611291407"));
        assert_eq!(adr_id_of("ADR-2026-04-05-0900-x.md").as_deref(), Some("ADR-2026-04-05-0900"));
        assert_eq!(adr_id_of("ADR-1.md").as_deref(), Some("ADR-1"));
        assert_eq!(adr_id_of("README.md"), None);
        assert_eq!(status_of("# T\n\n**Status:** Superseded by ADR-9\n"), "superseded");
        assert!(is_retired("Superseded"));
        assert_eq!(title_id("# ADR-12: Twelve\n"), "ADR-12");
        assert_eq!(cited_adrs("see ADR-2 and ADR-2026-04-05-0900, ADR-1, ADR-2.", "ADR-1"), ["ADR-2", "ADR-2026-04-05-0900"]);
        assert_eq!(cited_adrs("XADR-3 ADR- ADR-x", ""), Vec::<String>::new());
    }

    #[test]
    fn word_score_counts_distinct_query_words() {
        assert_eq!(word_score("paged rows", "Rows are paged. Fifty rows."), 2);
        assert_eq!(word_score("paged rows", "Rows are read."), 1);
        assert_eq!(word_score("zebra", "Rows"), 0);
        assert_eq!(word_score("the rows and the pages", "The rows."), 1, "common words do not count");
    }
}
