//! Reading one symbol out of a file (ADR-2611291406 §1, §3, §4).
//!
//! Pure functions of their arguments: no file, no clock, no environment, no
//! process, no network. The tool finds the symbol in the code graph and reads
//! the file; this module cuts the span, chooses the fallback, caps the
//! consumers and picks out the callees.

use serde::{Deserialize, Serialize};

/// A whole read is capped at this many bytes, as `repo_read` caps it.
pub const WHOLE_READ_CAP_BYTES: usize = 32 * 1024;

/// At most this many consumers are listed (§1).
pub const MAX_CONSUMERS: usize = 20;

/// A symbol as the code graph records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolNode {
    pub name: String,
    /// `function`, `struct`, `trait` …
    pub kind: String,
    /// Project-relative file.
    pub file: String,
    /// 1-based first line.
    pub line: usize,
    /// 1-based last line; 0 when the graph does not know it.
    pub end_line: usize,
}

/// Why a read is the whole file, not the symbol's span (§3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Fallback {
    /// No graph was built.
    NoGraph,
    /// The file changed after the graph was written.
    NewerThanGraph,
    /// The graph has no symbol by that name.
    NotInGraph,
    /// The graph does not know where the symbol ends.
    UnknownEnd,
    /// The span the graph records does not fit the file as it is.
    SpanOutsideFile,
}

impl Fallback {
    /// The reason as the tool reports it.
    pub fn reason(self) -> &'static str {
        match self {
            Fallback::NoGraph => "no-graph",
            Fallback::NewerThanGraph => "newer-than-graph",
            Fallback::NotInGraph => "symbol-not-in-graph",
            Fallback::UnknownEnd => "unknown-end",
            Fallback::SpanOutsideFile => "span-outside-file",
        }
    }
}

/// What a symbol read returns: the text, the lines it covers, and the reason
/// when it is a whole read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolRead {
    pub text: String,
    pub first_line: usize,
    pub last_line: usize,
    /// The whole read was cut at [`WHOLE_READ_CAP_BYTES`].
    pub truncated: bool,
    pub fallback: Option<Fallback>,
}

/// The symbol's span from `file_text`, or a whole read with the reason (§3).
/// A whole read when the file changed after the graph was written, when the
/// graph does not know where the symbol starts or ends, or when that span
/// does not fit the file: never a guessed slice.
pub fn slice_symbol(node: &SymbolNode, file_text: &str, newer_than_graph: bool) -> SymbolRead {
    if newer_than_graph {
        return whole_read(file_text, Fallback::NewerThanGraph);
    }
    if node.line == 0 || node.end_line == 0 {
        return whole_read(file_text, Fallback::UnknownEnd);
    }
    let total = file_text.lines().count();
    if node.end_line < node.line || node.end_line > total {
        return whole_read(file_text, Fallback::SpanOutsideFile);
    }
    let text: Vec<&str> = file_text.lines().skip(node.line - 1).take(node.end_line - node.line + 1).collect();
    SymbolRead { text: text.join("\n") + "\n", first_line: node.line, last_line: node.end_line, truncated: false, fallback: None }
}

/// The file, capped at [`WHOLE_READ_CAP_BYTES`] on a character boundary,
/// with `fallback` as the reason.
pub fn whole_read(file_text: &str, fallback: Fallback) -> SymbolRead {
    let total = file_text.lines().count();
    let (text, truncated) = if file_text.len() > WHOLE_READ_CAP_BYTES {
        let mut cut = WHOLE_READ_CAP_BYTES;
        while !file_text.is_char_boundary(cut) {
            cut -= 1;
        }
        (file_text[..cut].to_string(), true)
    } else {
        (file_text.to_string(), false)
    };
    let last_line = if truncated { text.lines().count() } else { total };
    SymbolRead { text, first_line: if total == 0 { 0 } else { 1 }, last_line, truncated, fallback: Some(fallback) }
}

/// The first [`MAX_CONSUMERS`] of `all`, and how many were left out.
pub fn cap_consumers<T>(mut all: Vec<T>) -> (Vec<T>, usize) {
    let left_out = all.len().saturating_sub(MAX_CONSUMERS);
    all.truncate(MAX_CONSUMERS);
    (all, left_out)
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The byte offsets where `name` stands in `text` as a whole word.
fn word_at(text: &str, name: &str) -> Vec<usize> {
    if name.is_empty() {
        return Vec::new();
    }
    text.match_indices(name)
        .filter(|(i, _)| {
            let before = text[..*i].chars().next_back();
            let after = text[i + name.len()..].chars().next();
            !before.is_some_and(is_ident) && !after.is_some_and(is_ident)
        })
        .map(|(i, _)| i)
        .collect()
}

/// Whether `text` calls `name`: the word followed, after any spaces, by `(`.
pub fn calls(text: &str, name: &str) -> bool {
    word_at(text, name).into_iter().any(|i| text[i + name.len()..].trim_start().starts_with('('))
}

/// The 1-based line of the first whole-word use of `name` in `text`.
pub fn first_use_line(text: &str, name: &str) -> Option<usize> {
    let i = *word_at(text, name).first()?;
    Some(text[..i].matches('\n').count() + 1)
}

/// Line `line` of `text` as a one-line signature: trimmed, without a
/// trailing `{`.
pub fn signature(text: &str, line: usize) -> Option<String> {
    let l = text.lines().nth(line.checked_sub(1)?)?.trim();
    let l = l.strip_suffix('{').unwrap_or(l).trim_end();
    (!l.is_empty()).then(|| l.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(line: usize, end_line: usize) -> SymbolNode {
        SymbolNode { name: "f".into(), kind: "function".into(), file: "a.rs".into(), line, end_line }
    }

    #[test]
    fn a_span_past_the_file_is_a_whole_read() {
        let r = slice_symbol(&node(2, 9), "a\nb\nc\n", false);
        assert_eq!(r.fallback, Some(Fallback::SpanOutsideFile));
        assert_eq!(r.text, "a\nb\nc\n");
        assert_eq!(slice_symbol(&node(3, 2), "a\nb\nc\n", false).fallback, Some(Fallback::SpanOutsideFile));
    }

    #[test]
    fn a_whole_read_is_capped_on_a_character_boundary() {
        let big = "é".repeat(WHOLE_READ_CAP_BYTES);
        let r = whole_read(&big, Fallback::NoGraph);
        assert!(r.truncated);
        assert!(r.text.len() <= WHOLE_READ_CAP_BYTES);
        assert!(!whole_read("x\n", Fallback::NoGraph).truncated);
    }

    #[test]
    fn calls_and_uses_are_whole_words() {
        assert!(calls("let y = div (x, 2);", "div"));
        assert!(!calls("let y = divide(x, 2);", "div"));
        assert!(!calls("use crate::div;", "div"));
        assert_eq!(first_use_line("a\nhalved\nx = half(2)\n", "half"), Some(3));
        assert_eq!(first_use_line("nothing", "half"), None);
    }

    #[test]
    fn a_signature_is_one_trimmed_line() {
        assert_eq!(signature("  pub fn div(a: i32) -> i32 {\n", 1).as_deref(), Some("pub fn div(a: i32) -> i32"));
        assert_eq!(signature("x\n", 0), None);
        assert_eq!(signature("x\n", 5), None);
    }

    #[test]
    fn consumers_past_the_cap_are_counted() {
        let (kept, left) = cap_consumers((0..25).collect::<Vec<_>>());
        assert_eq!((kept.len(), left), (20, 5));
        assert_eq!(cap_consumers(vec![1, 2]), (vec![1, 2], 0));
    }
}
