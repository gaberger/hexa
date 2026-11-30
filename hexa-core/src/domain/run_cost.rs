//! What one agent run cost, whether its cache worked, and how it ended
//! (ADR-2611300700).
//!
//! Pure: no file, clock, process or model. The spend log, the rate table and
//! the configuration are read by adapters and handed in.

use serde_json::{json, Value};

/// One run's usage, summed over its calls.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunUsage {
    /// Model calls (`direct_react`) or the delegate's `num_turns`. `None`
    /// when the source did not say: never a guessed 0.
    pub turns: Option<u32>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// The cost the provider reported, if it reported one.
    pub reported_cost_usd: Option<f64>,
}

/// An endpoint's prices, in dollars per million tokens, from the operator's
/// rate table. hexa ships none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    pub cache_write: f64,
    pub cache_read: f64,
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Success,
    TurnCap,
    RunBudget,
    Error,
}

/// What `hexa spend --check` names a run for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    CacheBroken,
    TurnCap,
    RunBudget,
}

/// When a cache ratio counts as broken.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CacheCheck {
    pub min_turns: u32,
    pub alert_ratio: f64,
}

/// A delegate's caps: `--max-turns` and `--max-budget-usd`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunCaps {
    pub max_turns: u32,
    pub max_run_usd: f64,
}

/// One run, as its `"kind":"run"` row says it.
#[derive(Debug, Clone, PartialEq)]
pub struct RunRecord {
    pub run_id: String,
    pub source: String,
    pub model: String,
    pub usage: RunUsage,
    pub cost_usd: Option<f64>,
    pub outcome: Outcome,
    pub flags: Vec<Flag>,
    /// Moves off a pinned upstream (decision 7); `None` when the run had no
    /// routing endpoint.
    pub upstream_switches: Option<u32>,
}

/// Which upstream a run's requests ask a routing endpoint for (decision 7).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpstreamPin {
    pinned: Option<String>,
    switches: u32,
}

pub fn cost(u: &RunUsage, rates: Option<&Rates>) -> Option<f64> {
    let _ = (u, rates);
    todo!("ADR-2611300700 §2")
}

pub fn cache_ratio(u: &RunUsage) -> Option<f64> {
    let _ = u;
    todo!("ADR-2611300700 §3")
}

pub fn flags(u: &RunUsage, outcome: Outcome, check: &CacheCheck) -> Vec<Flag> {
    let _ = (u, outcome, check);
    todo!("ADR-2611300700 §3")
}

pub fn outcome_of_subtype(subtype: &str, is_error: bool) -> Outcome {
    let _ = (subtype, is_error);
    todo!("ADR-2611300700 §4")
}

pub fn budget_alert(spent_today: f64, budget_per_day: Option<f64>, fraction: f64) -> bool {
    let _ = (spent_today, budget_per_day, fraction);
    todo!("ADR-2611300700 §3")
}

pub fn effective_cap(project: u32, task: Option<u32>) -> u32 {
    let _ = (project, task);
    todo!("ADR-2611300700 §4")
}

pub fn prune_due(whole_observations: usize, keep_recent: usize, batch: usize) -> bool {
    let _ = (whole_observations, keep_recent, batch);
    todo!("ADR-2611300700 §6")
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        todo!("ADR-2611300700 §1")
    }
}

impl Flag {
    pub fn as_str(self) -> &'static str {
        todo!("ADR-2611300700 §3")
    }
}

impl Default for CacheCheck {
    fn default() -> Self {
        CacheCheck {
            min_turns: 0,
            alert_ratio: 0.0,
        }
    }
}

impl Default for RunCaps {
    fn default() -> Self {
        RunCaps {
            max_turns: 0,
            max_run_usd: 0.0,
        }
    }
}

impl RunCaps {
    /// The caps a task gets: its own where lower, never higher (decision 4).
    pub fn lowered_by(self, task_turns: Option<u32>, task_usd: Option<f64>) -> RunCaps {
        let _ = (task_turns, task_usd);
        todo!("ADR-2611300700 §4")
    }

    /// `--max-turns <n> --max-budget-usd <d.dd>`.
    pub fn args(self) -> Vec<String> {
        todo!("ADR-2611300700 §4")
    }
}

impl RunRecord {
    /// The spend log's row for this run, stamped `ts`.
    pub fn row(&self, ts: &str) -> Value {
        let _ = ts;
        json!({})
    }
}

impl UpstreamPin {
    pub fn new() -> Self {
        Self::default()
    }
    /// The upstream the next request asks for alone; `None` is today's routing.
    pub fn pinned(&self) -> Option<&str> {
        None
    }
    /// A request succeeded and its response named `upstream`.
    pub fn on_served(&mut self, upstream: Option<&str>) {
        let _ = upstream;
    }
    /// A request failed. Returns true when the run should retry it on
    /// today's routing (the one move).
    pub fn on_failure(&mut self) -> bool {
        false
    }
    pub fn switches(&self) -> u32 {
        self.switches
    }
}
