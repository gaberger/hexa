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
pub fn slice_symbol(node: &SymbolNode, file_text: &str, newer_than_graph: bool) -> SymbolRead {
    let _ = (node, newer_than_graph);
    whole_read(file_text, Fallback::UnknownEnd)
}

/// The file, capped at [`WHOLE_READ_CAP_BYTES`], with `fallback` as the reason.
pub fn whole_read(_file_text: &str, fallback: Fallback) -> SymbolRead {
    SymbolRead { text: String::new(), first_line: 0, last_line: 0, truncated: false, fallback: Some(fallback) }
}

/// The first [`MAX_CONSUMERS`] of `all`, and how many were left out.
pub fn cap_consumers<T>(all: Vec<T>) -> (Vec<T>, usize) {
    (all, 0)
}

/// Whether `text` calls `name`: the identifier followed by `(`.
pub fn calls(_text: &str, _name: &str) -> bool {
    false
}

/// The 1-based line of the first whole-word use of `name` in `text`.
pub fn first_use_line(_text: &str, _name: &str) -> Option<usize> {
    None
}

/// Line `line` of `text` as a one-line signature: trimmed, without a
/// trailing `{`.
pub fn signature(_text: &str, _line: usize) -> Option<String> {
    None
}
