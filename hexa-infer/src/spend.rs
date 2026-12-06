//! Token and dollar spend, appended locally, and the budget that reads it.
//!
//! Every inference hexa makes lands here as one JSON line in
//! `~/.hexa/inference-log.jsonl`: the model, input and output tokens, the
//! cost in dollars when it is known, and the source (`react`, `harden`,
//! `complete`). Local models cost nothing and record no dollar figure; a
//! `claude -p` call reports its own `total_cost_usd`, which is recorded as
//! given. `hexa spend` reads the file; the frontier path asks `budget_check`
//! before it spends.
//!
//! Best-effort on the write side: a failed append must never fail an
//! inference that succeeded.

use std::fs::{create_dir_all, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use hexa_core::ports::run_cost::{CacheCheck, RunCaps, RunRecord, RunUsage};
use serde_json::Value;

/// `~/.hexa`, or `$HEXA_HOME`; `HEXA_STATE_DIR` in managed mode (ADR-2610281500 §6).
pub fn home() -> PathBuf {
    if let Some(m) = crate::managed::active() {
        return m.state_dir.clone();
    }
    std::env::var("HEXA_HOME").map(PathBuf::from).unwrap_or_else(|_| {
        PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".hexa")
    })
}

fn log_path() -> PathBuf {
    home().join("inference-log.jsonl")
}

/// The source a call is logged under: `HEXA_SPEND_SOURCE` when a caller set it
/// for its children (the supervisor sets `supervise`, ADR-2611290029 §9), else
/// the call's own.
fn tagged(source: &str) -> String {
    std::env::var("HEXA_SPEND_SOURCE").ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| source.to_string())
}

/// Append one call's usage with no dollar figure. Local and API completions.
pub fn record(model: &str, input_tokens: u64, output_tokens: u64) {
    record_with(model, input_tokens, output_tokens, None, "complete");
}

/// Append one call's usage. `cost_usd` is recorded only when the provider
/// reported it; a made-up number would be worse than none.
pub fn record_with(model: &str, input_tokens: u64, output_tokens: u64, cost_usd: Option<f64>, source: &str) {
    let source = tagged(source);
    let path = log_path();
    if let Some(dir) = path.parent() {
        if create_dir_all(dir).is_err() {
            return;
        }
    }
    let mut row = serde_json::json!({
        "model": model,
        "input_tokens": input_tokens,
        "output_tokens": output_tokens,
        "source": source,
        "ts": chrono::Utc::now().to_rfc3339(),
        "pid": std::process::id(),
    });
    if let Some(c) = cost_usd {
        row["cost_usd"] = serde_json::json!(c);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(format!("{row}\n").as_bytes());
    }
}

/// [`record_with`], with the cache-read tokens the provider reported
/// (ADR-2610281516 §1).
pub fn record_usage(model: &str, input_tokens: u64, output_tokens: u64, cache_read_tokens: u64, cost_usd: Option<f64>) {
    let path = log_path();
    if let Some(dir) = path.parent() {
        if create_dir_all(dir).is_err() {
            return;
        }
    }
    let mut row = serde_json::json!({
        "model": model,
        "input_tokens": input_tokens,
        "output_tokens": output_tokens,
        "cache_read_tokens": cache_read_tokens,
        "source": tagged("complete"),
        "ts": chrono::Utc::now().to_rfc3339(),
        "pid": std::process::id(),
    });
    if let Some(c) = cost_usd {
        row["cost_usd"] = serde_json::json!(c);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(format!("{row}\n").as_bytes());
    }
}

/// The model that served a frontier (`claude -p`) call, read out of its JSON
/// answer.
///
/// The spend log must name a model, not a code path. `claude-code` is the name
/// of the process hexa shells out to; recording it means `hexa spend` can
/// report dollars it cannot attribute to anything that ran, and a spend log
/// that cannot name what served a call cannot support any cost claim. When the
/// answer names nothing, say so — `"unknown (frontier default)"` is an honest
/// gap, a code-path name is a false attribution.
///
/// Resolution order: the top-level `model` field, then the keys of
/// `modelUsage` (sorted, joined with `+`, since one answer may be served by
/// more than one model), then the unknown marker.
pub fn model_from_frontier_json(v: &Value) -> String {
    if let Some(m) = v.get("model").and_then(Value::as_str).filter(|m| !m.is_empty()) {
        return m.to_string();
    }
    if let Some(map) = v.get("modelUsage").and_then(Value::as_object) {
        if !map.is_empty() {
            let mut names: Vec<&str> = map.keys().map(String::as_str).collect();
            names.sort_unstable();
            return names.join("+");
        }
    }
    "unknown (frontier default)".to_string()
}

/// Every recorded call, oldest first.
pub fn entries() -> Vec<Value> {
    entries_in(&log_path())
}

pub fn entries_in(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .map(|s| s.lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
        .unwrap_or_default()
}

/// Append one row to `path`. Best-effort: a failed append never fails the
/// inference that produced it.
fn append_in(path: &Path, row: &Value) {
    if let Some(dir) = path.parent() {
        if create_dir_all(dir).is_err() {
            return;
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = f.write_all(format!("{row}\n").as_bytes());
    }
}

/// Append one call's row, with its cache tokens and the run it belongs to
/// (ADR-2611300700 §1).
pub fn record_call_in(path: &Path, model: &str, usage: &crate::ports::Usage, run_id: Option<&str>, source: &str) {
    let mut row = serde_json::json!({
        "model": model,
        "input_tokens": usage.input_tokens,
        "output_tokens": usage.output_tokens,
        "cache_read_tokens": usage.cache_read_tokens,
        "cache_write_tokens": usage.cache_write_tokens,
        "source": source,
        "ts": chrono::Utc::now().to_rfc3339(),
        "pid": std::process::id(),
    });
    if let Some(c) = usage.cost_usd {
        row["cost_usd"] = serde_json::json!(c);
    }
    if let Some(id) = run_id {
        row["run_id"] = serde_json::json!(id);
    }
    append_in(path, &row);
}

/// [`record_call_in`] on the spend log.
pub fn record_call(model: &str, usage: &crate::ports::Usage, run_id: Option<&str>, source: &str) {
    record_call_in(&log_path(), model, usage, run_id, source);
}

/// Append one run's `"kind":"run"` row (ADR-2611300700 §1).
pub fn record_run_in(path: &Path, record: &RunRecord) {
    append_in(path, &record.row(&chrono::Utc::now().to_rfc3339()));
}

/// [`record_run_in`] on the spend log.
pub fn record_run(record: &RunRecord) {
    record_run_in(&log_path(), record);
}

/// A delegate's usage, read out of its JSON answer: `num_turns`, the four
/// token counts under `usage`, and `total_cost_usd`. A field the answer does
/// not carry stays absent (`turns: None`), never a guessed 0 turns.
pub fn run_usage_of_answer(v: &Value) -> RunUsage {
    let usage = v.get("usage");
    let tokens = |k: &str| usage.and_then(|u| u.get(k)).and_then(Value::as_u64).unwrap_or(0);
    RunUsage {
        turns: v.get("num_turns").and_then(Value::as_u64).map(|t| u32::try_from(t).unwrap_or(u32::MAX)),
        input_tokens: tokens("input_tokens"),
        output_tokens: tokens("output_tokens"),
        cache_read_tokens: tokens("cache_read_input_tokens"),
        cache_write_tokens: tokens("cache_creation_input_tokens"),
        reported_cost_usd: v.get("total_cost_usd").and_then(Value::as_f64),
    }
}

/// A fresh id for one run: the time, this process, and a counter, so two
/// runs in one process or two processes in one instant do not share one.
pub fn new_run_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("run-{}-{}-{n}", chrono::Utc::now().format("%Y%m%dT%H%M%S%.6f"), std::process::id())
}

/// The run settings a project declares under `inference` in
/// `<root>/.hexa/project.json` (ADR-2611300700 §3, §4), with the ADR's
/// defaults for what it leaves out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunSettings {
    pub caps: RunCaps,
    pub cache: CacheCheck,
    pub budget_alert_fraction: f64,
}

pub fn run_settings_in(root: &Path) -> RunSettings {
    let inference = std::fs::read_to_string(root.join(".hexa").join("project.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("inference").cloned())
        .unwrap_or(Value::Null);
    let num = |k: &str| inference.get(k).and_then(Value::as_f64).filter(|x| x.is_finite() && *x > 0.0);
    let caps = RunCaps::default();
    let cache = CacheCheck::default();
    RunSettings {
        caps: RunCaps {
            max_turns: num("max_turns").map_or(caps.max_turns, |t| t.trunc().min(f64::from(u32::MAX)) as u32),
            max_run_usd: num("max_run_usd").unwrap_or(caps.max_run_usd),
        },
        cache: CacheCheck {
            min_turns: inference
                .get("cache_check_min_turns")
                .and_then(Value::as_u64)
                .map_or(cache.min_turns, |t| u32::try_from(t).unwrap_or(u32::MAX)),
            alert_ratio: num("cache_alert_ratio").unwrap_or(cache.alert_ratio),
        },
        budget_alert_fraction: num("budget_alert_fraction").filter(|f| *f <= 1.0).unwrap_or(0.8),
    }
}

/// `inference.budget_usd_per_day` from `<root>/.hexa/project.json`, if
/// declared. Which root is wiring: the crate root passes the project's.
pub fn budget_in(root: &Path) -> Option<f64> {
    budget_in_project_json(root).or_else(|| budget_in_config_toml(root))
}

/// `.hexa/project.json → inference.budget_usd_per_day`.
fn budget_in_project_json(root: &Path) -> Option<f64> {
    let text = std::fs::read_to_string(root.join(".hexa").join("project.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    v.get("inference")?.get("budget_usd_per_day")?.as_f64().filter(|b| *b > 0.0)
}

/// `.hexa/config.toml → [inference] budget_usd_per_day`, read when
/// project.json names no budget, as the tier models are.
fn budget_in_config_toml(root: &Path) -> Option<f64> {
    let text = std::fs::read_to_string(root.join(".hexa").join("config.toml")).ok()?;
    let cfg: toml::Value = toml::from_str(&text).ok()?;
    let b = cfg.get("inference")?.get("budget_usd_per_day")?;
    b.as_float().or_else(|| b.as_integer().map(|i| i as f64)).filter(|b| *b > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spend_report::{since, totals};

    #[test]
    fn budget_reads_project_json_first_then_config_toml() {
        let t = tempfile::tempdir().unwrap();
        let hexa = t.path().join(".hexa");
        std::fs::create_dir_all(&hexa).unwrap();
        assert_eq!(budget_in(t.path()), None);
        std::fs::write(hexa.join("config.toml"), "[inference]\nbudget_usd_per_day = 0.5\n").unwrap();
        assert_eq!(budget_in(t.path()), Some(0.5));
        std::fs::write(hexa.join("project.json"), r#"{"inference":{"budget_usd_per_day":2}}"#).unwrap();
        assert_eq!(budget_in(t.path()), Some(2.0));
    }

    fn row(model: &str, i: u64, o: u64, cost: Option<f64>, ts: &str) -> Value {
        let mut r = serde_json::json!({ "model": model, "input_tokens": i, "output_tokens": o, "source": "t", "ts": ts });
        if let Some(c) = cost {
            r["cost_usd"] = serde_json::json!(c);
        }
        r
    }

    #[test]
    fn totals_sum_tokens_and_only_reported_costs() {
        let rows = vec![
            row("local", 100, 50, None, "2026-09-12T10:00:00+00:00"),
            row("claude-code", 2000, 400, Some(0.031), "2026-09-12T11:00:00+00:00"),
            row("claude-code", 1000, 100, Some(0.010), "2026-09-11T11:00:00+00:00"),
        ];
        let t = totals(&rows);
        assert_eq!((t.calls, t.input_tokens, t.output_tokens, t.priced_calls), (3, 3100, 550, 2));
        assert!((t.cost_usd - 0.041).abs() < 1e-9);
        let today = since(&rows, "2026-09-12T00:00:00+00:00");
        assert_eq!(today.len(), 2);
    }

    #[test]
    fn a_budget_is_read_from_the_project_and_zero_means_none() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join(".hexa")).unwrap();
        let p = d.path().join(".hexa/project.json");
        std::fs::write(&p, r#"{ "inference": { "budget_usd_per_day": 5.0 } }"#).unwrap();
        assert_eq!(budget_in(d.path()), Some(5.0));
        std::fs::write(&p, r#"{ "inference": { "budget_usd_per_day": 0 } }"#).unwrap();
        assert_eq!(budget_in(d.path()), None);
        std::fs::write(&p, r#"{ "inference": {} }"#).unwrap();
        assert_eq!(budget_in(d.path()), None);
    }

    #[test]
    fn entries_read_back_what_record_wrote() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("inference-log.jsonl");
        std::fs::write(&path, format!("{}\n{}\n", row("a", 1, 2, None, "2026-01-01T00:00:00+00:00"), row("b", 3, 4, Some(0.5), "2026-01-02T00:00:00+00:00"))).unwrap();
        let rows = entries_in(&path);
        assert_eq!(rows.len(), 2);
        assert_eq!(totals(&rows).cost_usd, 0.5);
    }
}

#[cfg(test)]
mod spend_names_a_model {
    //! ADR-2609160300 §4: the spend log names a model, not a code path.
    //! `record_with("claude-code", ...)` wrote the name of the process hexa
    //! shelled out to, so `hexa spend` could report $107 without being able to
    //! say what served any of it.
    use super::model_from_frontier_json;
    use serde_json::json;

    #[test]
    fn the_models_own_id_wins_when_the_answer_carries_one() {
        let v = json!({"result": "ok", "model": "claude-opus-5", "usage": {"input_tokens": 1}});
        assert_eq!(model_from_frontier_json(&v), "claude-opus-5");
    }

    #[test]
    fn a_per_model_usage_map_is_read_when_there_is_no_top_level_model() {
        let v = json!({"result": "ok", "modelUsage": {"claude-opus-5": {"inputTokens": 12}}});
        assert_eq!(model_from_frontier_json(&v), "claude-opus-5");
    }

    #[test]
    fn several_models_in_one_answer_are_all_named() {
        let v = json!({"modelUsage": {"claude-haiku-4-5": {"inputTokens": 3}, "claude-opus-5": {"inputTokens": 9}}});
        let got = model_from_frontier_json(&v);
        assert!(got.contains("claude-opus-5") && got.contains("claude-haiku-4-5"), "got {got}");
    }

    #[test]
    fn an_answer_that_names_nothing_says_so_rather_than_naming_the_code_path() {
        let v = json!({"result": "ok", "usage": {"input_tokens": 1}});
        let got = model_from_frontier_json(&v);
        assert_ne!(got, "claude-code", "a code path is not a model");
        assert!(got.contains("unknown"), "an unnamed model must be recorded as unknown, got {got}");
    }
}
