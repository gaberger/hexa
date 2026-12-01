//! What the spend log says: sums, a day's rows, and whether the budget allows
//! another frontier call. Pure — the log itself is read by `crate::spend`.

use serde_json::Value;

/// Sums over a set of rows.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Totals {
    pub calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Dollars, over the rows that reported a cost.
    pub cost_usd: f64,
    /// How many rows reported a cost.
    pub priced_calls: u64,
}

pub fn totals(rows: &[Value]) -> Totals {
    let mut t = Totals::default();
    let rows: Vec<&Value> = rows.iter().collect();
    let runs = Runs::of(&rows);
    for r in rows {
        // A run row's tokens are its calls' tokens: it adds them only for a
        // run with no call rows (an eval scenario), and its cost only for a
        // run whose calls carry none (ADR-2611300700 §8).
        let (tokens, cost) = if is_run(r) { (!runs.called(r), !runs.priced(r)) } else { (true, true) };
        if tokens {
            t.calls += 1;
            t.input_tokens += r.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
            t.output_tokens += r.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
        }
        if let Some(c) = r.get("cost_usd").and_then(Value::as_f64).filter(|_| cost) {
            t.cost_usd += c;
            t.priced_calls += 1;
        }
    }
    t
}

fn is_run(r: &Value) -> bool {
    r.get("kind").and_then(Value::as_str) == Some("run")
}

/// Which runs have call rows in the log, and which of those carry a cost.
struct Runs<'a> {
    called: std::collections::HashSet<&'a str>,
    priced: std::collections::HashSet<&'a str>,
}

impl<'a> Runs<'a> {
    fn of(rows: &[&'a Value]) -> Self {
        let mut runs = Runs { called: Default::default(), priced: Default::default() };
        for r in rows.iter().filter(|r| !is_run(r)) {
            if let Some(id) = r.get("run_id").and_then(Value::as_str) {
                runs.called.insert(id);
                if r.get("cost_usd").and_then(Value::as_f64).is_some() {
                    runs.priced.insert(id);
                }
            }
        }
        runs
    }

    fn id(r: &Value) -> Option<&str> {
        r.get("run_id").and_then(Value::as_str)
    }

    /// The run row `r` has call rows of its own.
    fn called(&self, r: &Value) -> bool {
        Self::id(r).is_some_and(|id| self.called.contains(id))
    }

    /// The run row `r`'s calls carry its cost.
    fn priced(&self, r: &Value) -> bool {
        Self::id(r).is_some_and(|id| self.priced.contains(id))
    }
}

/// Rows whose `ts` is on or after `since` (RFC 3339 compares as text).
pub fn since<'a>(rows: &'a [Value], since: &str) -> Vec<&'a Value> {
    rows.iter()
        .filter(|r| r.get("ts").and_then(Value::as_str).map(|t| t >= since).unwrap_or(false))
        .collect()
}

/// Start of today, UTC, as RFC 3339.
pub fn start_of_today() -> String {
    chrono::Utc::now().format("%Y-%m-%dT00:00:00+00:00").to_string()
}

/// Dollars spent today over the rows that reported a cost, each run once.
pub fn today_cost_usd(rows: &[Value]) -> f64 {
    spent_since(rows, &start_of_today())
}

/// Whether the frontier path may spend, given the log and the declared
/// budget. `Ok` when there is no budget or today's priced spend is under it;
/// `Err` names the numbers and the key.
pub fn budget_verdict(rows: &[Value], budget: Option<f64>) -> Result<(), String> {
    let Some(budget) = budget else {
        return Ok(());
    };
    let spent = today_cost_usd(rows);
    if spent >= budget {
        return Err(format!(
            "today's frontier spend ${spent:.2} has reached the budget ${budget:.2} (inference.budget_usd_per_day in .hexa/project.json)"
        ));
    }
    Ok(())
}

/// Dollars spent since `since`, counting each run once (ADR-2611300700 §8).
///
/// A run's cost lives in its call rows when they carry one (they carry its
/// `run_id`), and its `"kind":"run"` row repeats that sum. The run row counts
/// only when its calls carry no cost: an eval scenario, which has no call
/// rows, or a run priced from the rate table, whose calls are unpriced.
pub fn spent_since(rows: &[Value], since: &str) -> f64 {
    let rows = self::since(rows, since);
    let runs = Runs::of(&rows);
    rows.iter()
        .filter(|r| !is_run(r) || !runs.priced(r))
        .filter_map(|r| r.get("cost_usd").and_then(Value::as_f64))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const T: &str = "2026-11-30T09:00:00+00:00";

    /// ADR-2611300700 §8: a run whose calls carry no cost (priced from the
    /// rate table on its run row) is counted from its run row, once.
    #[test]
    fn a_run_priced_from_the_rate_table_counts_in_the_budget() {
        let rows = vec![
            json!({"ts": T, "run_id": "r", "input_tokens": 10, "output_tokens": 5}),
            json!({"ts": T, "run_id": "r", "input_tokens": 10, "output_tokens": 5}),
            json!({"ts": T, "kind": "run", "run_id": "r", "input_tokens": 20, "output_tokens": 10, "cost_usd": 0.5}),
        ];
        assert_eq!(spent_since(&rows, "2026-11-30"), 0.5);
        let t = totals(&rows);
        assert_eq!((t.calls, t.input_tokens, t.cost_usd, t.priced_calls), (2, 20, 0.5, 1));
    }

    /// A run whose calls carry the cost is counted from its calls alone.
    #[test]
    fn a_reported_cost_is_not_counted_twice() {
        let rows = vec![
            json!({"ts": T, "run_id": "r", "input_tokens": 10, "cost_usd": 0.25}),
            json!({"ts": T, "kind": "run", "run_id": "r", "input_tokens": 10, "cost_usd": 0.25}),
        ];
        assert_eq!(spent_since(&rows, "2026-11-30"), 0.25);
        let t = totals(&rows);
        assert_eq!((t.calls, t.input_tokens, t.cost_usd), (1, 10, 0.25));
    }

    /// An eval scenario has a run row and no call rows: the totals show it.
    #[test]
    fn a_run_with_no_call_rows_is_in_the_totals() {
        let rows = vec![json!({"ts": T, "kind": "run", "run_id": "e", "source": "hexa-eval",
            "input_tokens": 40, "output_tokens": 20, "cost_usd": 0.31})];
        let t = totals(&rows);
        assert_eq!((t.calls, t.input_tokens, t.output_tokens, t.cost_usd), (1, 40, 20, 0.31));
        assert_eq!(spent_since(&rows, "2026-11-30"), 0.31);
    }
}
