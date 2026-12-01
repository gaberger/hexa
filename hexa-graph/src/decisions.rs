//! The decisions in the graph (ADR-2611291407 §5, §6): which decisions govern
//! a file, and which match a few words. Active decisions come first.

use serde::Serialize;

use crate::model::{EdgeKind, KnowledgeGraph, Node, NodeKind};
use hexa_core::ports::adr_decisions::word_score;

/// A decision as a query lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DecisionLink {
    /// `ADR-2611291407§2`.
    pub id: String,
    pub status: String,
    pub label: String,
    pub retired: bool,
    /// The ADR file, and the decision's line in it.
    pub file: String,
    pub line: usize,
    /// For a text query, how many of its words matched; 0 otherwise.
    pub score: usize,
}

fn link(n: &Node, score: usize) -> DecisionLink {
    DecisionLink {
        id: n.id.clone(),
        status: n.status.clone(),
        label: n.label.clone(),
        retired: n.retired,
        file: n.file.clone(),
        line: n.line,
        score,
    }
}

/// Active first, then by score (highest first), then by id.
fn order(list: &mut [DecisionLink]) {
    list.sort_by(|a, b| a.retired.cmp(&b.retired).then(b.score.cmp(&a.score)).then_with(|| a.id.cmp(&b.id)));
}

/// The decisions that govern any of the file nodes `file_ids`, once each.
fn governing_ids(graph: &KnowledgeGraph, file_ids: &[String]) -> Vec<DecisionLink> {
    let mut out: Vec<DecisionLink> = Vec::new();
    for e in &graph.edges {
        if e.kind != EdgeKind::Governs || !file_ids.contains(&e.dst) {
            continue;
        }
        if let Some(n) = graph.node(&e.src).filter(|n| n.kind == NodeKind::Decision) {
            if !out.iter().any(|d| d.id == n.id) {
                out.push(link(n, 0));
            }
        }
    }
    order(&mut out);
    out
}

/// The decisions that govern the file node `file_id` (§5).
pub fn governing(graph: &KnowledgeGraph, file_id: &str) -> Vec<DecisionLink> {
    governing_ids(graph, &[file_id.to_string()])
}

/// The file node for `target`, a project-relative path or a node id.
pub fn file_node<'g>(graph: &'g KnowledgeGraph, target: &str) -> Option<&'g Node> {
    let t = target.trim_start_matches("./");
    graph.node(t).or_else(|| graph.nodes.iter().find(|n| n.kind == NodeKind::File && n.label == t)).filter(|n| n.kind == NodeKind::File)
}

/// The decisions that govern the file `file_id` or any file it imports (§6).
fn for_file(graph: &KnowledgeGraph, file_id: &str) -> Vec<DecisionLink> {
    let mut files = vec![file_id.to_string()];
    for e in &graph.edges {
        if e.kind == EdgeKind::Imports && e.src == file_id && !files.contains(&e.dst) {
            files.push(e.dst.clone());
        }
    }
    governing_ids(graph, &files)
}

/// The decisions whose label or text share words with `query`, the most
/// shared first (active before retired), at most `limit` (§6).
pub fn matching(graph: &KnowledgeGraph, query: &str, limit: usize) -> Vec<DecisionLink> {
    let mut out: Vec<DecisionLink> = graph
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Decision)
        .filter_map(|n| {
            let score = word_score(query, &format!("{} {}", n.label, n.text));
            (score > 0).then(|| link(n, score))
        })
        .collect();
    out.sort_by(|a, b| b.score.cmp(&a.score).then(a.retired.cmp(&b.retired)).then_with(|| a.id.cmp(&b.id)));
    out.truncate(limit);
    out
}

/// A path names a file in the graph: its governing decisions. Otherwise the
/// words match decisions. The mode is `path` or `text`.
pub fn find(graph: &KnowledgeGraph, query: &str, limit: usize) -> (&'static str, Vec<DecisionLink>) {
    match file_node(graph, query) {
        Some(f) => {
            let mut list = for_file(graph, &f.id);
            list.truncate(limit);
            ("path", list)
        }
        None => ("text", matching(graph, query, limit)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> KnowledgeGraph {
        serde_json::from_value(serde_json::json!({
            "project_id": "p",
            "nodes": [
                {"id": "file:a.rs", "kind": "file", "label": "a.rs", "file": "a.rs"},
                {"id": "file:b.rs", "kind": "file", "label": "b.rs", "file": "b.rs"},
                {"id": "ADR-0§1", "kind": "decision", "label": "Rows were cached.", "status": "superseded", "retired": true},
                {"id": "ADR-1§1", "kind": "decision", "label": "Rows are read.", "status": "accepted"},
                {"id": "ADR-3§1", "kind": "decision", "label": "Rows are paged.", "status": "accepted"}
            ],
            "edges": [
                {"id": "1", "src": "ADR-0§1", "dst": "file:a.rs", "kind": "governs", "confidence": "extracted"},
                {"id": "2", "src": "ADR-1§1", "dst": "file:a.rs", "kind": "governs", "confidence": "extracted"},
                {"id": "3", "src": "ADR-3§1", "dst": "file:b.rs", "kind": "governs", "confidence": "extracted"},
                {"id": "4", "src": "file:a.rs", "dst": "file:b.rs", "kind": "imports", "confidence": "extracted"}
            ],
            "communities": [],
            "meta": {"mode": "ast", "node_count": 0, "edge_count": 0, "community_count": 0, "god_nodes": []}
        }))
        .unwrap()
    }

    #[test]
    fn active_decisions_come_first() {
        let ids: Vec<String> = governing(&graph(), "file:a.rs").into_iter().map(|d| d.id).collect();
        assert_eq!(ids, ["ADR-1§1", "ADR-0§1"]);
    }

    #[test]
    fn a_path_reaches_the_files_it_imports() {
        let (mode, list) = find(&graph(), "a.rs", 10);
        assert_eq!(mode, "path");
        let ids: Vec<String> = list.into_iter().map(|d| d.id).collect();
        assert_eq!(ids, ["ADR-1§1", "ADR-3§1", "ADR-0§1"]);
    }

    #[test]
    fn words_rank_by_how_many_match() {
        let (mode, list) = find(&graph(), "paged rows", 10);
        assert_eq!(mode, "text");
        assert_eq!(list[0].id, "ADR-3§1");
        assert_eq!(list[0].score, 2);
        assert!(find(&graph(), "zebra", 10).1.is_empty());
    }
}
