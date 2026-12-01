//! `repo_read_symbol` — read one symbol, not its whole file
//! (ADR-2611291406 §1, §3, §4).

use async_trait::async_trait;
use hexa_graph::ports::GraphStore;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use crate::ports::{Tool, ToolResult};

pub struct RepoReadSymbol {
    #[allow(dead_code)]
    graphs: Arc<dyn GraphStore>,
    #[allow(dead_code)]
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
}

#[async_trait]
impl Tool for RepoReadSymbol {
    fn name(&self) -> &'static str {
        "repo_read_symbol"
    }
    fn description(&self) -> &'static str {
        "Read one symbol."
    }
    fn input_schema(&self) -> Value {
        json!({ "type": "object", "properties": {}, "required": ["symbol"] })
    }
    async fn execute(&self, _input: Value) -> ToolResult {
        ToolResult::err("not built", Instant::now().elapsed().as_millis() as u64)
    }
}
