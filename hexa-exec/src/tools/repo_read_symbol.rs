//! `repo_read_symbol` — read one symbol, not its whole file
//! (ADR-2611291406 §1, §3, §4).
//!
//! The symbol is found in the code graph, which this tool reads only through
//! hexa-graph's [`GraphStore`] port. It returns the definition from its first
//! to its last line, the one-line signatures of what it calls, the files that
//! use it (at most 20, with the count left out) and whether the graph still
//! describes the file. When the graph cannot be trusted for that, it returns
//! the file whole, capped as `repo_read` caps it, and says why. A name that
//! matches more than one symbol returns the candidates and no text.
//!
//! The span cut, the fallback choice, the cap and the callee match are the
//! domain's (`hexa_core::ports::symbol_read`); this adapter gathers the graph
//! and the files.

use async_trait::async_trait;
use hexa_core::ports::symbol_read::{
    calls, cap_consumers, first_use_line, signature, slice_symbol, whole_read, Fallback, SymbolNode, SymbolRead,
};
use hexa_graph::ports::GraphStore;
use hexa_graph::ports::{EdgeKind, KnowledgeGraph, Node, NodeKind};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crate::ports::{Tool, ToolResult};

pub struct RepoReadSymbol {
    graphs: Arc<dyn GraphStore>,
    root: Option<PathBuf>,
}

impl RepoReadSymbol {
    /// The tool, reading the graph from `graphs`.
    pub fn new(graphs: Arc<dyn GraphStore>) -> Self {
        Self { graphs, root: None }
    }

    /// The same tool, for the project at `root` instead of the repo root.
    pub fn at(mut self, root: impl Into<PathBuf>) -> Self {
        self.root = Some(root.into());
        self
    }

    fn root(&self) -> PathBuf {
        self.root.clone().unwrap_or_else(|| PathBuf::from(crate::repo_root()))
    }
}

/// A code entity: anything but a file, a doc heading or an ADR decision.
fn is_code(n: &Node) -> bool {
    !matches!(n.kind, NodeKind::File | NodeKind::DocConcept | NodeKind::Decision)
}

fn symbol_node(n: &Node) -> SymbolNode {
    SymbolNode { name: n.label.clone(), kind: n.kind.as_str().to_string(), file: n.file.clone(), line: n.line, end_line: n.end_line }
}

/// Read a repo-relative file, refusing a path outside `root`.
fn read_in(root: &Path, rel: &str) -> Result<String, String> {
    if rel.is_empty() || rel.starts_with('/') || rel.contains("..") {
        return Err(format!("path must be repo-relative; absolute paths and `..` rejected: {rel}"));
    }
    let canonical_root = root.canonicalize().map_err(|e| format!("canonicalise root: {e}"))?;
    let target = root.join(rel).canonicalize().map_err(|e| format!("file not found: {rel} ({e})"))?;
    if !target.starts_with(&canonical_root) {
        return Err(format!("refused: {rel} resolves outside repo root"));
    }
    std::fs::read_to_string(&target).map_err(|e| format!("read failed: {rel}: {e}"))
}

/// The whole file, with why it is not the symbol's span.
fn whole(symbol: &str, file: &str, read: &SymbolRead, freshness: &str) -> Value {
    json!({
        "symbol": symbol,
        "file": file,
        "fallback": read.fallback.map(Fallback::reason),
        "freshness": freshness,
        "text": read.text,
        "first_line": read.first_line,
        "last_line": read.last_line,
        "truncated": read.truncated,
    })
}

/// The files that use `node`, sorted, at most 20 with the count left out,
/// each with the line of its first use.
fn consumers(root: &Path, graph: &KnowledgeGraph, node: &Node) -> (Vec<Value>, usize) {
    let files: BTreeMap<&str, &str> = graph.nodes.iter().map(|n| (n.id.as_str(), n.file.as_str())).collect();
    let users: BTreeSet<&str> = graph
        .edges
        .iter()
        .filter(|e| e.kind == EdgeKind::References && e.dst == node.id)
        .filter_map(|e| files.get(e.src.as_str()).copied())
        .filter(|f| !f.is_empty() && *f != node.file)
        .collect();
    let (kept, left_out) = cap_consumers(users.into_iter().collect::<Vec<_>>());
    let listed = kept
        .into_iter()
        .map(|f| {
            let line = read_in(root, f).ok().and_then(|t| first_use_line(&t, &node.label));
            json!({ "file": f, "line": line })
        })
        .collect();
    (listed, left_out)
}

/// The one-line signatures of the graph's symbols that `text` calls. Where a
/// name is defined more than once, the definition in `file` wins, then the
/// first by file.
fn callees(root: &Path, graph: &KnowledgeGraph, node: &Node, text: &str) -> Vec<Value> {
    let mut by_name: BTreeMap<&str, Vec<&Node>> = BTreeMap::new();
    for n in graph.nodes.iter().filter(|n| is_code(n) && n.label != node.label && !n.label.is_empty()) {
        by_name.entry(n.label.as_str()).or_default().push(n);
    }
    let mut texts: HashMap<String, Option<String>> = HashMap::new();
    let mut out = Vec::new();
    for (name, mut defs) in by_name {
        if !calls(text, name) {
            continue;
        }
        defs.sort_by(|a, b| (a.file != node.file, &a.file, a.line).cmp(&(b.file != node.file, &b.file, b.line)));
        let def = defs[0];
        let src = texts.entry(def.file.clone()).or_insert_with(|| read_in(root, &def.file).ok());
        let sig = src.as_deref().and_then(|t| signature(t, def.line));
        out.push(json!({ "name": name, "file": def.file, "line": def.line, "signature": sig }));
    }
    out
}

#[async_trait]
impl Tool for RepoReadSymbol {
    fn name(&self) -> &'static str {
        "repo_read_symbol"
    }
    fn description(&self) -> &'static str {
        "Read one function, type or constant by name instead of its whole file. Returns the \
         definition's text from its first to its last line, the one-line signatures of the \
         symbols it calls, the files that use it (at most 20) and whether the code graph still \
         describes the file. When the graph is missing, older than the file, lacks the symbol or \
         does not know where it ends, it returns the whole file (capped as repo_read is) with \
         `fallback` naming why. A name defined more than once returns `candidates` (file, line, \
         kind) and no text: call again with `file`."
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "symbol": {
                    "type": "string",
                    "description": "The symbol's name as written in the source, e.g. 'slice_symbol'.",
                },
                "file": {
                    "type": "string",
                    "description": "Optional repo-relative file the symbol is in, to pick one of several, or to read the file whole when the graph cannot answer.",
                }
            },
            "required": ["symbol"]
        })
    }
    async fn execute(&self, input: Value) -> ToolResult {
        let start = Instant::now();
        let ms = || start.elapsed().as_millis() as u64;
        let symbol = match input.get("symbol").and_then(|v| v.as_str()).map(str::trim) {
            Some(s) if !s.is_empty() => s.to_string(),
            _ => return ToolResult::err("missing/empty symbol", ms()),
        };
        let file = input.get("file").and_then(|v| v.as_str()).map(str::trim).filter(|f| !f.is_empty()).map(str::to_string);
        let root = self.root();

        // A whole read of the named file, or the reason none can be made.
        let whole_of = |fallback: Fallback, freshness: &str, no_file: &str| -> ToolResult {
            let Some(f) = &file else { return ToolResult::err(no_file.to_string(), ms()) };
            match read_in(&root, f) {
                Ok(text) => {
                    let r = whole_read(&text, fallback);
                    let v = whole(&symbol, f, &r, freshness);
                    if r.truncated { ToolResult::ok_truncated(v, ms()) } else { ToolResult::ok(v, ms()) }
                }
                Err(e) => ToolResult::err(e, ms()),
            }
        };

        let graph = match self.graphs.load(&root) {
            Ok(Some(g)) => g,
            Ok(None) => {
                return whole_of(
                    Fallback::NoGraph,
                    "no-graph",
                    "no-graph: no code graph was built here (`hexa graph build`); name `file` to read it whole",
                )
            }
            Err(e) => return ToolResult::err(format!("the code graph could not be read: {e}"), ms()),
        };

        let mut matches: Vec<&Node> = graph
            .nodes
            .iter()
            .filter(|n| is_code(n) && n.label == symbol && file.as_ref().is_none_or(|f| &n.file == f))
            .collect();
        matches.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        let node = match matches.as_slice() {
            [] => {
                return whole_of(
                    Fallback::NotInGraph,
                    "fresh",
                    "symbol-not-in-graph: the code graph has no symbol by that name; name `file` to read it whole",
                )
            }
            [one] => *one,
            many => {
                let candidates: Vec<Value> =
                    many.iter().map(|n| json!({ "file": n.file, "line": n.line, "kind": n.kind.as_str() })).collect();
                return ToolResult::ok(
                    json!({ "symbol": symbol, "candidates": candidates, "note": "more than one symbol has this name; call again with `file`" }),
                    ms(),
                );
            }
        };

        let text = match read_in(&root, &node.file) {
            Ok(t) => t,
            Err(e) => return ToolResult::err(e, ms()),
        };
        let newer = self.graphs.newer_than_graph(&root, &node.file);
        let freshness = if newer { "newer-than-graph" } else { "fresh" };
        let read = slice_symbol(&symbol_node(node), &text, newer);
        if read.fallback.is_some() {
            let v = whole(&symbol, &node.file, &read, freshness);
            return if read.truncated { ToolResult::ok_truncated(v, ms()) } else { ToolResult::ok(v, ms()) };
        }
        let (consumers, left_out) = consumers(&root, &graph, node);
        let callees = callees(&root, &graph, node, &read.text);
        ToolResult::ok(
            json!({
                "symbol": symbol,
                "file": node.file,
                "kind": node.kind.as_str(),
                "text": read.text,
                "first_line": read.first_line,
                "last_line": read.last_line,
                "callees": callees,
                "consumers": consumers,
                "consumers_left_out": left_out,
                "freshness": freshness,
            }),
            ms(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_requires_symbol() {
        struct NoGraph;
        impl GraphStore for NoGraph {
            fn load(&self, _: &Path) -> Result<Option<KnowledgeGraph>, String> {
                Ok(None)
            }
            fn newer_than_graph(&self, _: &Path, _: &str) -> bool {
                false
            }
        }
        let s = RepoReadSymbol::new(Arc::new(NoGraph)).input_schema();
        assert_eq!(s["required"], json!(["symbol"]));
    }

    #[test]
    fn a_path_outside_the_root_is_refused() {
        let d = tempfile::tempdir().unwrap();
        assert!(read_in(d.path(), "../etc/passwd").is_err());
        assert!(read_in(d.path(), "/etc/passwd").is_err());
    }
}
