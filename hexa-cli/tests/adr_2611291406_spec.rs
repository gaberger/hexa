//! ADR-2611291406: the do-loop reads a symbol from the code graph. The tool
//! against a project with a saved graph, `hexa graph build` through the built
//! binary, and the do-loop's schema and prompt. Written from the accepted spec
//! `docs/specs/ADR-2611291406.json` before the code.

use hexa_core::ports::symbol_read::{slice_symbol, SymbolNode};
use hexa_exec::ports::Tool;
use hexa_exec::tools::repo_read_symbol::RepoReadSymbol;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn non_test_code(src: &str) -> String {
    let src = src.split("#[cfg(test)]").next().unwrap_or(src);
    src.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

/// `src/util.rs`: `half` on lines 10 to 14 calls `div`, on lines 20 to 22.
fn util_rs() -> String {
    let mut lines: Vec<String> = (1..=9).map(|n| format!("// line {n}")).collect();
    lines.push("pub fn half(x: i32) -> i32 {".into()); // 10
    lines.push("    let two = 2;".into()); // 11
    lines.push("    let y = div(x, two);".into()); // 12
    lines.push("    y".into()); // 13
    lines.push("}".into()); // 14
    for n in 15..=19 {
        lines.push(format!("// line {n}"));
    }
    lines.push("pub fn div(a: i32, b: i32) -> i32 {".into()); // 20
    lines.push("    a / b".into()); // 21
    lines.push("}".into()); // 22
    for n in 23..=30 {
        lines.push(format!("// line {n}"));
    }
    lines.join("\n") + "\n"
}

fn node(id: &str, kind: &str, label: &str, file: &str, line: usize, end_line: Option<usize>) -> Value {
    let mut n = json!({ "id": id, "kind": kind, "label": label, "file": file, "line": line, "degree": 0, "community": 0 });
    if let Some(e) = end_line {
        n["end_line"] = json!(e);
    }
    n
}

fn edge(src: &str, dst: &str, kind: &str) -> Value {
    json!({ "id": format!("{src}->{dst}:{kind}"), "src": src, "dst": dst, "kind": kind, "confidence": "extracted" })
}

fn graph(nodes: Vec<Value>, edges: Vec<Value>) -> String {
    json!({
        "project_id": "p",
        "nodes": nodes,
        "edges": edges,
        "communities": [],
        "meta": { "mode": "ast", "node_count": 0, "edge_count": 0, "community_count": 0, "god_nodes": [] }
    })
    .to_string()
}

fn set_mtime(p: &Path, t: SystemTime) {
    std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
}

const T0: u64 = 1_700_000_000;

fn at(secs: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs)
}

/// A project: `files` written, then the graph saved after every one of them.
fn project(files: &[(&str, String)], graph_json: Option<String>) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    for (rel, text) in files {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        set_mtime(&p, at(T0));
    }
    if let Some(g) = graph_json {
        let p = root.join(".hexa/graph/graph.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, g).unwrap();
        set_mtime(&p, at(T0 + 60));
    }
    (tmp, root)
}

/// The `half` project: `src/util.rs`, used by `src/a.rs` and `src/b.rs`.
fn half_project(half_end: Option<usize>) -> (tempfile::TempDir, PathBuf) {
    let files = vec![
        ("src/util.rs", util_rs()),
        ("src/a.rs", "use crate::util::half;\n\nfn a() -> i32 {\n    half(4)\n}\n".to_string()),
        ("src/b.rs", "\nfn b() -> i32 {\n    crate::util::half(8)\n}\n".to_string()),
    ];
    let g = graph(
        vec![
            node("file:src/util.rs", "file", "src/util.rs", "src/util.rs", 0, None),
            node("file:src/a.rs", "file", "src/a.rs", "src/a.rs", 0, None),
            node("file:src/b.rs", "file", "src/b.rs", "src/b.rs", 0, None),
            node("function:src/util.rs:half", "function", "half", "src/util.rs", 10, half_end),
            node("function:src/util.rs:div", "function", "div", "src/util.rs", 20, half_end.map(|_| 22)),
        ],
        vec![
            edge("file:src/util.rs", "function:src/util.rs:half", "defines"),
            edge("file:src/util.rs", "function:src/util.rs:div", "defines"),
            edge("file:src/a.rs", "function:src/util.rs:half", "references"),
            edge("file:src/b.rs", "function:src/util.rs:half", "references"),
        ],
    );
    project(&files, Some(g))
}

async fn read_symbol(root: &Path, input: Value) -> Value {
    let tool = RepoReadSymbol::new(hexa_graph::graph_store()).at(root);
    let r = tool.execute(input.clone()).await;
    assert!(r.ok, "repo_read_symbol {input} failed: {:?}", r.error);
    r.output
}

fn text_of(v: &Value) -> &str {
    v.get("text").and_then(|t| t.as_str()).unwrap_or_else(|| panic!("no text in {v}"))
}

fn fallback_of(v: &Value) -> Option<&str> {
    v.get("fallback").and_then(|t| t.as_str())
}

fn lines(text: &str, first: usize, last: usize) -> String {
    text.lines().skip(first - 1).take(last - first + 1).collect::<Vec<_>>().join("\n")
}

// ── §1 ───────────────────────────────────────────────────────────────────────

/// S01: a symbol read returns its definition and neighbourhood.
#[tokio::test]
async fn s01_a_symbol_read_returns_its_definition_and_neighbourhood() {
    let (_t, root) = half_project(Some(14));
    let v = read_symbol(&root, json!({ "symbol": "half" })).await;
    assert_eq!(text_of(&v).trim_end(), lines(&util_rs(), 10, 14), "{v}");
    assert_eq!(v["first_line"], 10, "{v}");
    assert_eq!(v["last_line"], 14, "{v}");
    assert_eq!(fallback_of(&v), None, "{v}");
    let callees = v["callees"].as_array().unwrap_or_else(|| panic!("no callees in {v}"));
    let sigs: Vec<&str> = callees.iter().filter_map(|c| c["signature"].as_str()).collect();
    assert_eq!(sigs, ["pub fn div(a: i32, b: i32) -> i32"], "{v}");
    let consumers = v["consumers"].as_array().unwrap_or_else(|| panic!("no consumers in {v}"));
    let files: Vec<&str> = consumers.iter().filter_map(|c| c["file"].as_str()).collect();
    assert_eq!(files, ["src/a.rs", "src/b.rs"], "{v}");
    assert!(consumers.iter().all(|c| c["line"].as_u64().is_some_and(|l| l > 0)), "each consumer has a line: {v}");
    assert_eq!(v["consumers_left_out"], 0, "{v}");
    assert_eq!(v["freshness"], "fresh", "{v}");
}

/// S02: consumers are capped at 20.
#[tokio::test]
async fn s02_consumers_are_capped_at_20() {
    let mut files = vec![("src/util.rs".to_string(), util_rs())];
    let mut nodes = vec![
        node("file:src/util.rs", "file", "src/util.rs", "src/util.rs", 0, None),
        node("function:src/util.rs:half", "function", "half", "src/util.rs", 10, Some(14)),
    ];
    let mut edges = vec![edge("file:src/util.rs", "function:src/util.rs:half", "defines")];
    for i in 0..30 {
        let rel = format!("src/c{i:02}.rs");
        files.push((rel.clone(), format!("use crate::util::half;\nfn c() -> i32 {{ half({i}) }}\n")));
        nodes.push(node(&format!("file:{rel}"), "file", &rel, &rel, 0, None));
        edges.push(edge(&format!("file:{rel}"), "function:src/util.rs:half", "references"));
    }
    let refs: Vec<(&str, String)> = files.iter().map(|(r, t)| (r.as_str(), t.clone())).collect();
    let (_t, root) = project(&refs, Some(graph(nodes, edges)));
    let v = read_symbol(&root, json!({ "symbol": "half" })).await;
    let consumers = v["consumers"].as_array().unwrap_or_else(|| panic!("no consumers in {v}"));
    assert_eq!(consumers.len(), 20, "{v}");
    assert_eq!(v["consumers_left_out"], 10, "{v}");
}

// ── §2 ───────────────────────────────────────────────────────────────────────

/// S03: the graph records where a symbol ends.
#[test]
fn s03_the_graph_records_where_a_symbol_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap().join("p");
    let home = std::fs::canonicalize(tmp.path()).unwrap().join("home");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    std::fs::write(
        root.join("src/lib.rs"),
        "// a library\n\npub fn spans(a: i32) -> i32 {\n    let b = a + 1;\n    let c = b * 2;\n    let d = c - 3;\n    d\n}\n",
    )
    .unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["graph", "build", "."])
        .current_dir(&root)
        .env("HOME", &home)
        .env("NO_COLOR", "1")
        .env("HEXA_NO_CLAUDE_MODS", "1")
        .env_remove("HEXA_HOME")
        .output()
        .unwrap();
    assert!(o.status.success(), "graph build: {}", String::from_utf8_lossy(&o.stderr));
    let raw = std::fs::read_to_string(hexa_graph::graph_file(&root)).unwrap();
    let g: Value = serde_json::from_str(&raw).unwrap();
    let spans = g["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["label"] == "spans" && n["kind"] == "function")
        .unwrap_or_else(|| panic!("no node for spans in {raw}"))
        .clone();
    assert_eq!(spans["line"], 3, "{spans}");
    assert_eq!(spans["end_line"], 8, "{spans}");
}

/// S04: a graph built before end_line reads with end_line 0.
#[test]
fn s04_a_graph_built_before_end_line_reads_with_end_line_0() {
    // The control: a graph that records end_line reads it back.
    let (_t, root) = half_project(Some(14));
    let g = hexa_graph::graph_store().load(&root).expect("the graph loads").expect("a graph was saved");
    let half = g.nodes.iter().find(|n| n.label == "half").expect("half is in the graph");
    assert_eq!(half.end_line, 14, "a recorded end_line reads back");

    let (_t2, old) = half_project(None);
    let g = hexa_graph::graph_store().load(&old).expect("an old graph loads").expect("a graph was saved");
    assert!(!g.nodes.is_empty());
    assert!(g.nodes.iter().all(|n| n.end_line == 0), "every node of an old graph has end_line 0");
}

// ── §3 ───────────────────────────────────────────────────────────────────────

/// S05: a file newer than the graph gives a whole read and the reason.
#[tokio::test]
async fn s05_a_file_newer_than_the_graph_gives_a_whole_read_and_the_reason() {
    let (_t, root) = half_project(Some(14));
    set_mtime(&root.join("src/util.rs"), at(T0 + 120));
    let v = read_symbol(&root, json!({ "symbol": "half" })).await;
    assert_eq!(fallback_of(&v), Some("newer-than-graph"), "{v}");
    assert_eq!(text_of(&v), util_rs(), "the whole file: {v}");
    assert_eq!(v["truncated"], false, "{v}");
}

/// S06: an unknown symbol or a missing graph gives a whole read.
#[tokio::test]
async fn s06_an_unknown_symbol_or_a_missing_graph_gives_a_whole_read() {
    let (_t, root) = half_project(Some(14));
    let v = read_symbol(&root, json!({ "symbol": "nothere", "file": "src/util.rs" })).await;
    assert_eq!(fallback_of(&v), Some("symbol-not-in-graph"), "{v}");
    assert_eq!(text_of(&v), util_rs(), "{v}");

    let (_t2, bare) = project(&[("src/util.rs", util_rs())], None);
    let v = read_symbol(&bare, json!({ "symbol": "half", "file": "src/util.rs" })).await;
    assert_eq!(fallback_of(&v), Some("no-graph"), "{v}");
    assert_eq!(text_of(&v), util_rs(), "{v}");
}

fn two_news() -> (tempfile::TempDir, PathBuf) {
    let x = "pub struct X;\n\npub fn new() -> X {\n    X\n}\n".to_string();
    let y = "pub struct Y;\n\n\npub fn new() -> Y {\n    Y\n}\n".to_string();
    let g = graph(
        vec![
            node("file:src/x.rs", "file", "src/x.rs", "src/x.rs", 0, None),
            node("file:src/y.rs", "file", "src/y.rs", "src/y.rs", 0, None),
            node("function:src/x.rs:new", "function", "new", "src/x.rs", 3, Some(5)),
            node("function:src/y.rs:new", "function", "new", "src/y.rs", 4, Some(6)),
        ],
        vec![
            edge("file:src/x.rs", "function:src/x.rs:new", "defines"),
            edge("file:src/y.rs", "function:src/y.rs:new", "defines"),
        ],
    );
    project(&[("src/x.rs", x), ("src/y.rs", y)], Some(g))
}

/// S07: an ambiguous name returns candidates and no text.
#[tokio::test]
async fn s07_an_ambiguous_name_returns_candidates_and_no_text() {
    let (_t, root) = two_news();
    // The control: naming the file picks one, and returns its text.
    let v = read_symbol(&root, json!({ "symbol": "new", "file": "src/x.rs" })).await;
    assert_eq!(text_of(&v).trim_end(), "pub fn new() -> X {\n    X\n}", "{v}");

    let v = read_symbol(&root, json!({ "symbol": "new" })).await;
    assert!(v.get("text").is_none_or(|t| t.is_null()), "no source text: {v}");
    let c = v["candidates"].as_array().unwrap_or_else(|| panic!("no candidates in {v}"));
    let got: Vec<(String, u64, String)> = c
        .iter()
        .map(|c| (c["file"].as_str().unwrap_or("").to_string(), c["line"].as_u64().unwrap_or(0), c["kind"].as_str().unwrap_or("").to_string()))
        .collect();
    assert_eq!(got, [("src/x.rs".to_string(), 3, "function".to_string()), ("src/y.rs".to_string(), 4, "function".to_string())], "{v}");
}

/// S08: end_line 0 never gives a guessed slice.
#[tokio::test]
async fn s08_end_line_0_never_gives_a_guessed_slice() {
    // The control: the same symbol with its end recorded is a slice.
    let (_t, root) = half_project(Some(14));
    let v = read_symbol(&root, json!({ "symbol": "half" })).await;
    assert_eq!(fallback_of(&v), None, "{v}");

    let (_t2, old) = half_project(None);
    let v = read_symbol(&old, json!({ "symbol": "half" })).await;
    assert_eq!(fallback_of(&v), Some("unknown-end"), "{v}");
    assert_eq!(text_of(&v), util_rs(), "a whole read, not a slice: {v}");
}

// ── §4 ───────────────────────────────────────────────────────────────────────

/// Whether `src` opens the graph file itself rather than asking the port.
fn opens_graph_itself(src: &str) -> bool {
    ["graph.json", "GRAPH_FILE", "graph_file(", ".hexa/graph"].iter().any(|s| src.contains(s))
}

/// S09: the tool does not open graph.json itself.
#[test]
fn s09_the_tool_does_not_open_graph_json_itself() {
    // The control: a source that names the file is caught.
    assert!(opens_graph_itself("std::fs::read_to_string(root.join(\".hexa/graph/graph.json\"))"));

    let rel = "hexa-exec/src/tools/repo_read_symbol.rs";
    let src = std::fs::read_to_string(workspace().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let code = non_test_code(&src);
    assert!(!opens_graph_itself(&code), "{rel} opens the graph file itself");
    assert!(code.contains("hexa_graph::ports::GraphStore"), "{rel} takes hexa-graph's port");
    assert!(code.contains(".load("), "{rel} reads the graph through the port");
    assert!(code.contains(".newer_than_graph("), "{rel} asks the port whether the file is newer");
}

/// S10: slice_symbol reaches nothing outside its arguments.
#[test]
fn s10_slice_symbol_reaches_nothing_outside_its_arguments() {
    let rel = "hexa-core/src/domain/symbol_read.rs";
    let src = std::fs::read_to_string(workspace().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let code = non_test_code(&src);
    for banned in [
        "std::fs", "std::env", "std::process", "std::net", "std::time", "SystemTime", "Instant", "Utc::now", "Local::now",
        "thread_rng", "rand::", "tokio", "reqwest", "std::io",
    ] {
        assert!(!code.contains(banned), "{rel} reaches outside its arguments: {banned}");
    }
    assert!(code.contains("pub fn slice_symbol(node: &SymbolNode, file_text: &str, newer_than_graph: bool) -> SymbolRead"), "{rel} defines slice_symbol");
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["analyze", ".", "--file", rel])
        .current_dir(workspace())
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success(), "{text}");
    assert!(rel.contains("/domain/"), "it is in the domain layer");
    let port = std::fs::read_to_string(workspace().join("hexa-core/src/ports/symbol_read.rs")).expect("the port exists");
    assert!(port.contains("slice_symbol"), "the port re-exports slice_symbol");
    let tool = std::fs::read_to_string(workspace().join("hexa-exec/src/tools/repo_read_symbol.rs")).expect("the tool exists");
    let tool = non_test_code(&tool);
    assert!(tool.contains("hexa_core::ports::symbol_read"), "the tool reaches slice_symbol through the port");
    assert!(tool.contains("slice_symbol("), "the tool cuts the span with slice_symbol");
}

/// S13: slice_symbol cuts the span from a fresh node.
#[test]
fn s13_slice_symbol_cuts_the_span_from_a_fresh_node() {
    let text: String = (1..=30).map(|n| format!("line {n}\n")).collect();
    let node = SymbolNode { name: "half".into(), kind: "function".into(), file: "src/util.rs".into(), line: 10, end_line: 14 };
    let r = slice_symbol(&node, &text, false);
    assert_eq!(r.text.trim_end(), "line 10\nline 11\nline 12\nline 13\nline 14", "{r:?}");
    assert_eq!((r.first_line, r.last_line), (10, 14), "{r:?}");
    assert_eq!(r.fallback, None, "{r:?}");
}

// ── §5 ───────────────────────────────────────────────────────────────────────

fn schema_names() -> Vec<String> {
    let schema = hexa_exec::direct_react::curated_schema(&hexa_exec::default_tools());
    schema.as_array().unwrap().iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect()
}

/// S11: the do-loop offers both read tools.
#[test]
fn s11_the_do_loop_offers_both_read_tools() {
    let names = schema_names();
    assert!(names.iter().any(|n| n == "repo_read"), "{names:?}");
    assert!(names.iter().any(|n| n == "repo_read_symbol"), "{names:?}");
}

/// S12: the system prompt does not prefer the symbol read before a measurement.
#[test]
fn s12_the_system_prompt_does_not_prefer_the_symbol_read_before_a_measurement() {
    let schema = hexa_exec::direct_react::curated_schema(&hexa_exec::default_tools());
    // The control: a recorded bench result that favours it turns the advice on.
    let measured = tempfile::tempdir().unwrap();
    let bench = measured.path().join(hexa_exec::direct_react::SYMBOL_READ_BENCH);
    std::fs::create_dir_all(bench.parent().unwrap()).unwrap();
    std::fs::write(&bench, r#"{"adr":"ADR-2611291406","verdict":"better"}"#).unwrap();
    let p = hexa_exec::direct_react::system_prompt_for(measured.path(), &schema);
    assert!(p.contains("use repo_read_symbol first"), "a favourable measurement turns the advice on");

    let none = tempfile::tempdir().unwrap();
    let p = hexa_exec::direct_react::system_prompt_for(none.path(), &schema);
    assert!(!p.contains("repo_read_symbol first"), "no measurement, no advice to use it first");
}
