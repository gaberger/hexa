//! ADR-2611291407: each numbered ADR decision is a node in the code graph.
//! `hexa graph build`, `hexa graph context` and `hexa graph decisions` through
//! the built binary against a small project, and the shared reading of
//! decisions. Written from the accepted spec `docs/specs/ADR-2611291407.json`
//! before the code.

use hexa_core::ports::adr_decisions::decisions_of;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn non_test_code(src: &str) -> String {
    let src = src.split("#[cfg(test)]").next().unwrap_or(src);
    src.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

/// ADR-1, accepted. A numbered list under Context (lines 7 and 8) and under
/// Consequences; its three decisions start on line 20.
fn adr_1() -> String {
    let mut l: Vec<String> = vec![
        "# ADR-1: Rows".into(),
        "".into(),
        "**Status:** Accepted".into(),
        "".into(),
        "## Context".into(),
        "".into(),
        "1. A numbered context line that is not a decision.".into(),
        "2. Another context line, naming `src/domain/rows.rs`.".into(),
    ];
    while l.len() < 17 {
        l.push(format!("Background line {}.", l.len() + 1));
    }
    l.push("## Decision".into()); // 18
    l.push("".into()); // 19
    l.push("1. **Rows are read.** The table is read one row at a time.".into()); // 20
    l.push("2. **Rows live in one file.** They are kept in `src/domain/rows.rs`, as ADR-2 said.".into()); // 21
    l.push("3. **Old rows go.** The old reader in `src/gone.rs` is removed.".into()); // 22
    l.push("".into());
    l.push("## Consequences".into());
    l.push("".into());
    l.push("1. Not a decision either.".into());
    l.join("\n") + "\n"
}

/// The project: four ADRs and the files they name, except `src/gone.rs`.
/// ADR-0 is superseded, and sorts before ADR-1 by id.
fn files() -> Vec<(&'static str, String)> {
    vec![
        ("Cargo.toml", "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2021\"\n".into()),
        ("src/lib.rs", "pub mod domain;\npub mod lonely;\n".into()),
        ("src/domain/mod.rs", "pub mod rows;\npub mod store;\npub mod pages;\n".into()),
        ("src/domain/rows.rs", "pub fn read_rows() -> usize {\n    0\n}\n".into()),
        ("src/domain/store.rs", "pub fn store_rows() -> usize {\n    1\n}\n".into()),
        ("src/domain/pages.rs", "pub fn page_rows() -> usize {\n    2\n}\n".into()),
        ("src/lonely.rs", "pub fn alone() -> usize {\n    3\n}\n".into()),
        ("docs/adrs/ADR-1-rows.md", adr_1()),
        (
            "docs/adrs/ADR-2-store.md",
            "# ADR-2: Store\n\n**Status:** Accepted\n\n## Decision\n\n1. **Rows are stored.** In `src/domain/store.rs`.\n".into(),
        ),
        (
            "docs/adrs/ADR-3-paging.md",
            "# ADR-3: Paging\n\n**Status:** Accepted\n\n## Decision\n\n1. **Rows are paged.** Fifty to a page, in `src/domain/pages.rs`.\n"
                .into(),
        ),
        (
            "docs/adrs/ADR-0-cache.md",
            "# ADR-0: Cache\n\n**Status:** Superseded by ADR-1\n\n## Decision\n\n1. **Rows were cached.** In `src/domain/rows.rs`.\n2. **Caches expire.** Every minute.\n"
                .into(),
        ),
    ]
}

fn hexa(root: &Path, home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(args)
        .current_dir(root)
        .env("HOME", home)
        .env("NO_COLOR", "1")
        .env("HEXA_NO_CLAUDE_MODS", "1")
        .env_remove("HEXA_HOME")
        .env_remove("HEXA_PROJECT_ROOT")
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// A built project: its temp dir, its root, its home, the build's output and the graph.
struct Built {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    output: String,
    graph: Value,
}

fn built() -> Built {
    let tmp = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(tmp.path()).unwrap();
    let root = base.join("p");
    let home = base.join("home");
    std::fs::create_dir_all(&home).unwrap();
    for (rel, t) in files() {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, t).unwrap();
    }
    let root_s = root.to_string_lossy().to_string();
    let o = hexa(&root, &home, &["graph", "build", &root_s]);
    let output = text(&o);
    assert!(o.status.success(), "graph build: {output}");
    let raw = std::fs::read_to_string(hexa_graph::graph_file(&root)).unwrap();
    let graph: Value = serde_json::from_str(&raw).unwrap();
    Built { _tmp: tmp, root, home, output, graph }
}

impl Built {
    fn nodes(&self) -> &Vec<Value> {
        self.graph["nodes"].as_array().unwrap()
    }
    fn edges(&self) -> &Vec<Value> {
        self.graph["edges"].as_array().unwrap()
    }
    fn node(&self, id: &str) -> Option<&Value> {
        self.nodes().iter().find(|n| n["id"] == id)
    }
    fn decision_ids(&self, file: &str) -> Vec<String> {
        let mut ids: Vec<String> = self
            .nodes()
            .iter()
            .filter(|n| n["kind"] == "decision" && n["file"] == file)
            .filter_map(|n| n["id"].as_str().map(str::to_string))
            .collect();
        ids.sort();
        ids
    }
    fn has_edge(&self, src: &str, dst: &str, kind: &str) -> bool {
        self.edges().iter().any(|e| e["src"] == src && e["dst"] == dst && e["kind"] == kind)
    }
    /// The file node id of the file `rel`.
    fn file_id(&self, rel: &str) -> String {
        self.nodes()
            .iter()
            .find(|n| n["kind"] == "file" && n["file"] == rel)
            .and_then(|n| n["id"].as_str().map(str::to_string))
            .unwrap_or_else(|| panic!("no file node for {rel}"))
    }
    fn run(&self, args: &[&str]) -> Output {
        let root_s = self.root.to_string_lossy().to_string();
        let mut all: Vec<&str> = args.to_vec();
        all.extend(["--path", root_s.as_str()]);
        hexa(&self.root, &self.home, &all)
    }
    fn json(&self, args: &[&str]) -> Value {
        let o = self.run(args);
        assert!(o.status.success(), "hexa {args:?}: {}", text(&o));
        serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("hexa {args:?} is not JSON ({e}): {}", text(&o)))
    }
    fn context_decisions(&self, file: &str) -> Vec<Value> {
        let v = self.json(&["graph", "context", file, "--json"]);
        v["decisions"].as_array().unwrap_or_else(|| panic!("no decisions list in the context of {file}: {v}")).clone()
    }
    fn found(&self, query: &str) -> Vec<Value> {
        let v = self.json(&["graph", "decisions", query, "--json"]);
        v["decisions"].as_array().unwrap_or_else(|| panic!("no decisions list for {query:?}: {v}")).clone()
    }
}

fn ids(list: &[Value]) -> Vec<&str> {
    list.iter().filter_map(|d| d["id"].as_str()).collect()
}

const ADR_1: &str = "docs/adrs/ADR-1-rows.md";

// ── §1 ───────────────────────────────────────────────────────────────────────

/// S01: a numbered decision becomes a node.
#[test]
fn s01_a_numbered_decision_becomes_a_node() {
    assert!(adr_1().lines().nth(19).unwrap().starts_with("1. **Rows are read.**"), "the fixture's decision 1 is on line 20");
    let b = built();
    let d = b.node("ADR-1§1").unwrap_or_else(|| panic!("no node ADR-1§1: {}", b.graph));
    assert_eq!(d["kind"], "decision", "{d}");
    assert_eq!(d["label"], "Rows are read.", "{d}");
    assert_eq!(d["file"], ADR_1, "{d}");
    assert_eq!(d["line"], 20, "{d}");
    assert_eq!(d["status"], "accepted", "{d}");
}

/// S02: numbered lines outside the Decision section are not decisions.
#[test]
fn s02_numbered_lines_outside_the_decision_section_are_not_decisions() {
    // The control: the ADR does hold numbered lines under Context and Consequences.
    let adr = adr_1();
    assert!(adr.contains("\n1. A numbered context line"), "the fixture has a numbered Context list");
    assert!(adr.contains("\n1. Not a decision either."), "the fixture has a numbered Consequences list");
    let b = built();
    assert_eq!(b.decision_ids(ADR_1), ["ADR-1§1", "ADR-1§2", "ADR-1§3"], "only the Decision section's items: {}", b.graph);
}

// ── §2 ───────────────────────────────────────────────────────────────────────

/// S03: a decision governs the files it names.
#[test]
fn s03_a_decision_governs_the_files_it_names() {
    let b = built();
    let rows = b.file_id("src/domain/rows.rs");
    assert!(b.has_edge("ADR-1§2", &rows, "governs"), "ADR-1§2 governs src/domain/rows.rs: {}", b.graph);
    let (one, two) = (b.file_id(ADR_1), b.file_id("docs/adrs/ADR-2-store.md"));
    assert!(b.has_edge(&one, &two, "cites"), "ADR-1 cites ADR-2: {}", b.graph);
}

/// S04: a named path that does not exist gives a warning and no edge.
#[test]
fn s04_a_named_path_that_does_not_exist_gives_a_warning_and_no_edge() {
    let b = built();
    // The control: the path in the same ADR that exists does give an edge.
    let rows = b.file_id("src/domain/rows.rs");
    assert!(b.has_edge("ADR-1§2", &rows, "governs"), "an existing path gives an edge: {}", b.graph);
    assert!(b.node("ADR-1§3").is_some(), "the decision itself is a node: {}", b.graph);

    assert!(
        !b.edges().iter().any(|e| e["kind"] == "governs" && e["dst"].as_str().is_some_and(|d| d.contains("src/gone.rs"))),
        "no governs edge to src/gone.rs: {}",
        b.graph
    );
    let warning = b
        .output
        .lines()
        .find(|l| l.contains("dangling-governs"))
        .unwrap_or_else(|| panic!("the build warns dangling-governs: {}", b.output));
    assert!(warning.contains("ADR-1§3") && warning.contains("src/gone.rs"), "the warning names the decision and the path: {warning}");
}

// ── §3 ───────────────────────────────────────────────────────────────────────

/// S05: a retired decision stays, marked.
#[test]
fn s05_a_retired_decision_stays_marked() {
    let b = built();
    assert_eq!(b.decision_ids("docs/adrs/ADR-0-cache.md"), ["ADR-0§1", "ADR-0§2"], "{}", b.graph);
    for id in ["ADR-0§1", "ADR-0§2"] {
        let d = b.node(id).unwrap();
        assert_eq!(d["retired"], true, "{d}");
        assert_eq!(d["status"], "superseded", "{d}");
    }
    let active = b.node("ADR-1§1").unwrap_or_else(|| panic!("no node ADR-1§1: {}", b.graph));
    assert_ne!(active["retired"], true, "an accepted decision is not retired: {active}");
}

/// S06: retired decisions are not listed first.
#[test]
fn s06_retired_decisions_are_not_listed_first() {
    let b = built();
    // The control: both decisions govern the file, and by id the retired one comes first.
    let rows = b.file_id("src/domain/rows.rs");
    assert!(b.has_edge("ADR-0§1", &rows, "governs"), "the retired decision governs it too: {}", b.graph);
    assert!("ADR-0§1" < "ADR-1§2");

    let list = b.context_decisions("src/domain/rows.rs");
    assert_eq!(ids(&list), ["ADR-1§2", "ADR-0§1"], "active first: {list:?}");
    assert_eq!(list[0]["retired"], false, "{list:?}");
    assert_eq!(list[1]["retired"], true, "{list:?}");
}

// ── §4 ───────────────────────────────────────────────────────────────────────

/// An ADR with three decisions, the second naming two files.
const THREE: &str = "# ADR-9: Three\n\n**Status:** Accepted\n\n## Context\n\n1. Context, naming `src/c/ctx.rs`.\n\n\
## Decision\n\n1. **One.** Nothing named.\n2. **Two.** It lives in `src/a/one.rs` and\n   `src/b/two.rs`.\n3. **Three.** Also nothing.\n\n\
## Consequences\n\nNone.\n";

fn outline(list: &[hexa_core::ports::adr_decisions::DecisionRef]) -> (Vec<String>, Vec<String>) {
    (list.iter().map(|d| d.section.clone()).collect(), list.iter().flat_map(|d| d.paths.clone()).collect())
}

/// S07: the board, the spec author and the graph read the same decisions.
#[test]
fn s07_the_board_the_spec_author_and_the_graph_read_the_same_decisions() {
    let want = (vec!["§1".to_string(), "§2".into(), "§3".into()], vec!["src/a/one.rs".to_string(), "src/b/two.rs".into()]);
    let shared = decisions_of("ADR-9", "accepted", THREE);
    assert_eq!(outline(&shared), want, "decisions_of: {shared:?}");
    assert_eq!(shared[1].paths, want.1, "both files are the second decision's: {shared:?}");
    let board = hexa_core::ports::adr_board::analyze("accepted", THREE).decisions;
    assert_eq!(outline(&board), want, "the board: {board:?}");
    let author = hexa_exec::spec_author::decisions_read(THREE);
    assert_eq!(outline(&author), want, "the spec author: {author:?}");
    assert_eq!(hexa_core::ports::spec::numbered_decisions(THREE), want.0, "the spec checker's sections");
}

fn reaches_outside(code: &str) -> Option<&'static str> {
    [
        "std::fs", "std::env", "std::process", "std::net", "std::time", "SystemTime", "Instant", "Utc::now", "Local::now",
        "thread_rng", "rand::", "tokio", "reqwest", "std::io",
    ]
    .into_iter()
    .find(|b| code.contains(b))
}

/// S08: decisions_of reaches nothing outside its arguments.
#[test]
fn s08_decisions_of_reaches_nothing_outside_its_arguments() {
    // The control: a source that reads a file is caught.
    assert_eq!(reaches_outside("let t = std::fs::read_to_string(p);"), Some("std::fs"));

    let rel = "hexa-core/src/domain/adr_decisions.rs";
    let src = std::fs::read_to_string(workspace().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let code = non_test_code(&src);
    assert_eq!(reaches_outside(&code), None, "{rel} reaches outside its arguments");
    assert!(
        code.contains("pub fn decisions_of(id: &str, status: &str, content: &str) -> Vec<DecisionRef>"),
        "{rel} defines decisions_of"
    );
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["analyze", ".", "--file", rel])
        .current_dir(workspace())
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    assert!(rel.contains("/domain/"), "it is in the domain layer");
    let port = std::fs::read_to_string(workspace().join("hexa-core/src/ports/adr_decisions.rs")).expect("the port exists");
    assert!(port.contains("decisions_of"), "the port re-exports decisions_of");

    // Every reader reads decisions through it.
    let read = |rel: &str| non_test_code(&std::fs::read_to_string(workspace().join(rel)).unwrap_or_default());
    let board = read("hexa-core/src/domain/adr_board.rs");
    assert!(board.contains("decisions_of("), "the board reads decisions with decisions_of");
    let author = read("hexa-exec/src/spec_author.rs");
    assert!(author.contains("hexa_core::ports::adr_decisions"), "the spec author reaches it through the port");
    assert!(author.contains("decisions_of("), "the spec author reads decisions with decisions_of");
    let extractor = read("hexa-graph/src/extract/adr.rs");
    assert!(extractor.contains("hexa_core::ports::adr_decisions"), "the graph extractor reaches it through the port");
    assert!(extractor.contains("decisions_of("), "the graph extractor reads decisions with decisions_of");
}

// ── §5 ───────────────────────────────────────────────────────────────────────

/// S09: graph context lists governing decisions.
#[test]
fn s09_graph_context_lists_governing_decisions() {
    let b = built();
    let list = b.context_decisions("src/domain/rows.rs");
    let d = list.iter().find(|d| d["id"] == "ADR-1§2").unwrap_or_else(|| panic!("ADR-1§2 is listed: {list:?}"));
    assert_eq!(d["status"], "accepted", "{d}");
    assert_eq!(d["label"], "Rows live in one file.", "{d}");
    let o = b.run(&["graph", "context", "src/domain/rows.rs"]);
    let md = text(&o);
    assert!(o.status.success(), "{md}");
    assert!(md.contains("ADR-1§2") && md.contains("Rows live in one file.") && md.contains("accepted"), "the rendered context lists it: {md}");
}

/// S10: a file no decision names lists none.
#[test]
fn s10_a_file_no_decision_names_lists_none() {
    let b = built();
    // The control: a governed file lists its decisions.
    assert!(!b.context_decisions("src/domain/rows.rs").is_empty(), "a governed file lists decisions");
    assert_eq!(b.context_decisions("src/lonely.rs"), Vec::<Value>::new(), "src/lonely.rs is named by no ADR");
}

// ── §6 ───────────────────────────────────────────────────────────────────────

/// S11: graph decisions finds precedents by path and by text.
#[test]
fn s11_graph_decisions_finds_precedents_by_path_and_by_text() {
    let b = built();
    let by_path = b.found("src/domain/rows.rs");
    assert!(ids(&by_path).contains(&"ADR-1§2"), "{by_path:?}");
    assert!(!ids(&by_path).contains(&"ADR-3§1"), "a decision governing another file is not listed: {by_path:?}");

    let by_text = b.found("paged rows");
    assert_eq!(ids(&by_text).first(), Some(&"ADR-3§1"), "{by_text:?}");
    assert!(ids(&by_text).contains(&"ADR-1§1"), "a decision matching fewer words is listed below it: {by_text:?}");
    // Without --json, stdout that is not a terminal is JSON too.
    let o = b.run(&["graph", "decisions", "paged rows"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("not JSON ({e}): {}", text(&o)));
    assert_eq!(v["decisions"][0]["id"], "ADR-3§1", "{v}");
}

/// S12: a query matching nothing returns an empty list, not an error.
#[test]
fn s12_a_query_matching_nothing_returns_an_empty_list() {
    let b = built();
    // The control: a query that matches lists decisions.
    assert!(!b.found("rows").is_empty(), "'rows' matches decisions");
    assert_eq!(b.found("zebra"), Vec::<Value>::new());
}
