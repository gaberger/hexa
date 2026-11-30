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

/// What a run cost: the provider's reported figure when there is one, else
/// the operator's rates times the tokens, else `None` (unpriced, not $0).
pub fn cost(u: &RunUsage, rates: Option<&Rates>) -> Option<f64> {
    if let Some(c) = u.reported_cost_usd {
        return Some(c);
    }
    let r = rates?;
    let dollars = (u.input_tokens as f64 * r.input
        + u.output_tokens as f64 * r.output
        + u.cache_write_tokens as f64 * r.cache_write
        + u.cache_read_tokens as f64 * r.cache_read)
        / 1_000_000.0;
    Some(dollars.max(0.0))
}

/// Cache reads per cache write; `None` when nothing was written.
pub fn cache_ratio(u: &RunUsage) -> Option<f64> {
    (u.cache_write_tokens > 0).then(|| u.cache_read_tokens as f64 / u.cache_write_tokens as f64)
}

/// What `hexa spend --check` names this run for.
pub fn flags(u: &RunUsage, outcome: Outcome, check: &CacheCheck) -> Vec<Flag> {
    let mut out = Vec::new();
    let long_enough = u.turns.is_some_and(|t| t >= check.min_turns);
    if long_enough && cache_ratio(u).is_some_and(|r| r < check.alert_ratio) {
        out.push(Flag::CacheBroken);
    }
    match outcome {
        Outcome::TurnCap => out.push(Flag::TurnCap),
        Outcome::RunBudget => out.push(Flag::RunBudget),
        Outcome::Success | Outcome::Error => {}
    }
    out
}

/// How a delegate's `result` record ended, from its `subtype`.
pub fn outcome_of_subtype(subtype: &str, is_error: bool) -> Outcome {
    match subtype {
        "error_max_turns" => Outcome::TurnCap,
        "error_max_budget_usd" => Outcome::RunBudget,
        "success" if !is_error => Outcome::Success,
        _ => Outcome::Error,
    }
}

/// Whether today's spend has reached `fraction` of the daily budget. No
/// budget, no alert.
pub fn budget_alert(spent_today: f64, budget_per_day: Option<f64>, fraction: f64) -> bool {
    budget_per_day.is_some_and(|b| b > 0.0 && spent_today >= fraction * b)
}

/// A task's cap: its own where lower than the project's, never higher.
pub fn effective_cap(project: u32, task: Option<u32>) -> u32 {
    task.map_or(project, |t| t.min(project))
}

/// Whether the next batch of observations collapses now: `keep_recent`
/// stay whole, and only a full batch past them is collapsed.
pub fn prune_due(whole_observations: usize, keep_recent: usize, batch: usize) -> bool {
    whole_observations > keep_recent && whole_observations - keep_recent >= batch
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Success => "success",
            Outcome::TurnCap => "turn-cap",
            Outcome::RunBudget => "run-budget",
            Outcome::Error => "error",
        }
    }
}

impl Flag {
    pub fn as_str(self) -> &'static str {
        match self {
            Flag::CacheBroken => "cache-broken",
            Flag::TurnCap => "turn-cap",
            Flag::RunBudget => "run-budget",
        }
    }
}

impl Default for CacheCheck {
    fn default() -> Self {
        CacheCheck { min_turns: 5, alert_ratio: 2.0 }
    }
}

impl Default for RunCaps {
    fn default() -> Self {
        RunCaps { max_turns: 50, max_run_usd: 5.0 }
    }
}

impl RunCaps {
    /// The caps a task gets: its own where lower, never higher (decision 4).
    pub fn lowered_by(self, task_turns: Option<u32>, task_usd: Option<f64>) -> RunCaps {
        RunCaps {
            max_turns: effective_cap(self.max_turns, task_turns),
            max_run_usd: task_usd.filter(|u| *u > 0.0).map_or(self.max_run_usd, |u| u.min(self.max_run_usd)),
        }
    }

    /// `--max-turns <n> --max-budget-usd <d.dd>`.
    pub fn args(self) -> Vec<String> {
        vec![
            "--max-turns".into(),
            self.max_turns.to_string(),
            "--max-budget-usd".into(),
            format!("{:.2}", self.max_run_usd),
        ]
    }
}

impl RunRecord {
    /// The spend log's row for this run, stamped `ts`.
    pub fn row(&self, ts: &str) -> Value {
        let u = &self.usage;
        let mut row = json!({
            "kind": "run",
            "ts": ts,
            "run_id": self.run_id,
            "source": self.source,
            "model": self.model,
            "input_tokens": u.input_tokens,
            "output_tokens": u.output_tokens,
            "cache_read_tokens": u.cache_read_tokens,
            "cache_write_tokens": u.cache_write_tokens,
            "outcome": self.outcome.as_str(),
            "flags": self.flags.iter().map(|f| f.as_str()).collect::<Vec<_>>(),
        });
        if let Some(t) = u.turns {
            row["turns"] = json!(t);
        }
        if let Some(c) = self.cost_usd {
            row["cost_usd"] = json!(c);
        }
        if let Some(s) = self.upstream_switches {
            row["upstream_switches"] = json!(s);
        }
        row
    }
}

impl UpstreamPin {
    pub fn new() -> Self {
        Self::default()
    }
    /// The upstream the next request asks for alone; `None` is today's routing.
    pub fn pinned(&self) -> Option<&str> {
        self.pinned.as_deref()
    }
    /// A request succeeded and its response named `upstream`. The first one
    /// pins the run; after the one move, nothing pins it again.
    pub fn on_served(&mut self, upstream: Option<&str>) {
        if self.pinned.is_none() && self.switches == 0 {
            self.pinned = upstream.filter(|u| !u.is_empty()).map(str::to_string);
        }
    }
    /// A request failed. Returns true when the run should retry it on
    /// today's routing (the one move).
    pub fn on_failure(&mut self) -> bool {
        if self.pinned.is_some() && self.switches == 0 {
            self.pinned = None;
            self.switches = 1;
            return true;
        }
        false
    }
    pub fn switches(&self) -> u32 {
        self.switches
    }
}
