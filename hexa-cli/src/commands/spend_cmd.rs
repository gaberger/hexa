//! `hexa spend`: what inference has cost, from the local log.
//!
//! Every call hexa makes appends a line to `~/.hexa/inference-log.jsonl`
//! with tokens, source and, when the provider reported one, a dollar cost.
//! Local models report none. `claude -p` reports its own `total_cost_usd`.
//! This verb sums that file: today, the last seven days, and all of it, by
//! source and by model, and shows the daily budget if the project declares
//! one in `.hexa/project.json` under `inference.budget_usd_per_day`.

use clap::Args;
use colored::Colorize;
use serde_json::Value;
use std::collections::BTreeMap;

use hexa_infer::spend_report::{self as spend, Totals};

#[derive(Args, Debug)]
pub struct SpendArgs {
    /// Machine-readable output
    #[arg(long)]
    pub json: bool,
    /// Only the calls tagged with this source, such as `supervise` for the supervisor's runs
    #[arg(long)]
    pub source: Option<String>,
    /// One line per agent run: turns, tokens, cache ratio, cost, outcome and
    /// flags, and per source the runs, their median and their largest
    /// (ADR-2611300700 §3). Today's runs unless --since says otherwise.
    #[arg(long)]
    pub runs: bool,
    /// Exit non-zero when a run is flagged (cache-broken, turn-cap,
    /// run-budget) or today's spend has reached the budget-alert fraction.
    /// Prints one JSON object when stdout is not a terminal. Sends nothing.
    #[arg(long)]
    pub check: bool,
    /// With --runs or --check: from this day (YYYY-MM-DD) or RFC 3339 time.
    #[arg(long)]
    pub since: Option<String>,
}

fn is_run(r: &Value) -> bool {
    r.get("kind").and_then(Value::as_str) == Some("run")
}

fn since_arg(since: Option<&str>) -> String {
    match since {
        Some(d) if d.len() == 10 => format!("{d}T00:00:00+00:00"),
        Some(t) => t.to_string(),
        None => spend::start_of_today(),
    }
}

/// One run, as `--runs` lists it.
fn run_line(r: &Value) -> Value {
    let read = r.get("cache_read_tokens").and_then(Value::as_u64).unwrap_or(0);
    let write = r.get("cache_write_tokens").and_then(Value::as_u64).unwrap_or(0);
    let ratio = if write > 0 { serde_json::json!(read as f64 / write as f64) } else { Value::Null };
    let field = |k: &str| r.get(k).cloned().unwrap_or(Value::Null);
    serde_json::json!({
        "run_id": field("run_id"), "ts": field("ts"), "source": field("source"), "model": field("model"),
        "turns": field("turns"), "input_tokens": field("input_tokens"), "output_tokens": field("output_tokens"),
        "cache_read_tokens": read, "cache_write_tokens": write, "cache_ratio": ratio,
        "cost_usd": field("cost_usd"), "outcome": field("outcome"),
        "flags": r.get("flags").cloned().unwrap_or_else(|| serde_json::json!([])),
        "upstream_switches": field("upstream_switches"),
    })
}

/// Per source: how many runs, how many priced, and the priced runs' total,
/// median and largest. An unpriced run is counted, never summed as $0.
fn run_sources(runs: &[&Value]) -> Value {
    let mut by: BTreeMap<String, Vec<&Value>> = BTreeMap::new();
    for r in runs {
        by.entry(r.get("source").and_then(Value::as_str).unwrap_or("unknown").to_string()).or_default().push(r);
    }
    let mut out = serde_json::Map::new();
    for (source, rs) in by {
        let mut costs: Vec<f64> = rs.iter().filter_map(|r| r.get("cost_usd").and_then(Value::as_f64)).collect();
        costs.sort_by(|a, b| a.total_cmp(b));
        let median = match costs.len() {
            0 => Value::Null,
            n if n % 2 == 1 => serde_json::json!(costs[n / 2]),
            n => serde_json::json!((costs[n / 2 - 1] + costs[n / 2]) / 2.0),
        };
        out.insert(
            source,
            serde_json::json!({
                "runs": rs.len(),
                "priced": costs.len(),
                "unpriced": rs.len() - costs.len(),
                "total_usd": costs.iter().sum::<f64>(),
                "median_usd": median,
                "largest_usd": costs.last().copied(),
            }),
        );
    }
    out.into()
}

fn runs_report(rows: &[Value], args: &SpendArgs) -> anyhow::Result<()> {
    let from = since_arg(args.since.as_deref());
    let runs: Vec<&Value> = spend::since(rows, &from).into_iter().filter(|r| is_run(r)).collect();
    let sources = run_sources(&runs);
    if args.json {
        let lines: Vec<Value> = runs.iter().map(|r| run_line(r)).collect();
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "since": from, "runs": lines, "by_source": sources }))?);
        return Ok(());
    }
    println!("{} Agent runs since {from}", "\u{2b21}".cyan());
    if runs.is_empty() {
        println!("  none recorded");
        return Ok(());
    }
    for r in &runs {
        let l = run_line(r);
        let cost = l["cost_usd"].as_f64().map_or("unpriced".to_string(), |c| format!("${c:.2}"));
        let ratio = l["cache_ratio"].as_f64().map_or("-".to_string(), |x| format!("{x:.2}"));
        let turns = l["turns"].as_u64().map_or("?".to_string(), |t| t.to_string());
        let flags: Vec<&str> = l["flags"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        println!(
            "  {:<10} {:<24} {:>4} turns · cache {:>6} · {:>9} · {}{}",
            l["source"].as_str().unwrap_or("?"),
            l["model"].as_str().unwrap_or("?"),
            turns,
            ratio,
            cost,
            l["outcome"].as_str().unwrap_or("?"),
            if flags.is_empty() { String::new() } else { format!(" · {}", flags.join(", ")).red().to_string() }
        );
    }
    println!();
    for (source, s) in sources.as_object().into_iter().flatten() {
        println!(
            "  {:<10} {} runs · {} priced · ${:.2} total · median {} · largest {}",
            source,
            s["runs"],
            s["priced"],
            s["total_usd"].as_f64().unwrap_or(0.0),
            s["median_usd"].as_f64().map_or("-".into(), |c| format!("${c:.2}")),
            s["largest_usd"].as_f64().map_or("-".into(), |c| format!("${c:.2}")),
        );
    }
    Ok(())
}

/// `--check`: the flagged runs and the budget alert. Reads only.
fn check_report(rows: &[Value], args: &SpendArgs) -> anyhow::Result<()> {
    use std::io::IsTerminal;
    let from = since_arg(args.since.as_deref());
    let flagged: Vec<Value> = spend::since(rows, &from)
        .into_iter()
        .filter(|r| is_run(r) && r.get("flags").and_then(Value::as_array).is_some_and(|f| !f.is_empty()))
        .map(|r| serde_json::json!({ "run_id": r.get("run_id"), "source": r.get("source"), "flags": r.get("flags") }))
        .collect();
    let budget = hexa_infer::spend_budget();
    let fraction = hexa_infer::run_settings().budget_alert_fraction;
    let spent_today = spend::spent_since(rows, &spend::start_of_today());
    let alert = hexa_core::ports::run_cost::budget_alert(spent_today, budget, fraction);
    let report = serde_json::json!({
        "flagged": flagged,
        "budget": { "spent_today": spent_today, "budget_usd_per_day": budget, "fraction": fraction, "alert": alert },
    });
    if args.json || !std::io::stdout().is_terminal() {
        println!("{report}");
    } else if flagged.is_empty() && !alert {
        println!("{} no flagged runs; today's spend ${spent_today:.2} is under the alert line", "\u{2b21}".cyan());
    } else {
        for f in &flagged {
            println!("  {} {}: {}", "!".red(), f["run_id"].as_str().unwrap_or("?"), f["flags"]);
        }
        if alert {
            println!(
                "  {} today's spend ${spent_today:.2} has reached {:.0}% of the ${:.2} daily budget",
                "!".red(),
                fraction * 100.0,
                budget.unwrap_or(0.0)
            );
        }
    }
    if !flagged.is_empty() || alert {
        std::process::exit(1);
    }
    Ok(())
}

fn by_key(rows: &[&Value], key: &str) -> BTreeMap<String, Totals> {
    let mut out: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for r in rows {
        let k = r.get(key).and_then(Value::as_str).unwrap_or("unknown").to_string();
        out.entry(k).or_default().push((*r).clone());
    }
    out.into_iter().map(|(k, v)| (k, spend::totals(&v))).collect()
}

fn line(label: &str, t: &Totals) -> String {
    let cost = if t.priced_calls > 0 {
        format!("${:.2} over {} priced call{}", t.cost_usd, t.priced_calls, if t.priced_calls == 1 { "" } else { "s" })
    } else {
        "no priced calls".to_string()
    };
    format!("{:<10} {:>5} calls · {:>9} in · {:>8} out · {}", label, t.calls, t.input_tokens, t.output_tokens, cost)
}

pub async fn run(args: SpendArgs) -> anyhow::Result<()> {
    let mut rows = hexa_infer::spend_entries();
    if let Some(src) = &args.source {
        rows.retain(|r| r.get("source").and_then(Value::as_str) == Some(src.as_str()));
    }
    if args.check {
        return check_report(&rows, &args);
    }
    if args.runs {
        return runs_report(&rows, &args);
    }
    let week = (chrono::Utc::now() - chrono::Duration::days(7)).to_rfc3339();
    let today_rows = spend::since(&rows, &spend::start_of_today());
    let week_rows = spend::since(&rows, &week);
    let _all_rows: Vec<&Value> = rows.iter().collect();
    let today = spend::totals(&today_rows.iter().map(|r| (*r).clone()).collect::<Vec<_>>());
    let seven = spend::totals(&week_rows.iter().map(|r| (*r).clone()).collect::<Vec<_>>());
    let all = spend::totals(&rows);
    let budget = hexa_infer::spend_budget();

    if args.json {
        let t = |t: &Totals| serde_json::json!({ "calls": t.calls, "input_tokens": t.input_tokens, "output_tokens": t.output_tokens, "cost_usd": t.cost_usd, "priced_calls": t.priced_calls });
        let group = |m: BTreeMap<String, Totals>| -> Value { m.iter().map(|(k, v)| (k.clone(), t(v))).collect::<serde_json::Map<_, _>>().into() };
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({
            "log": hexa_infer::spend_log_path().display().to_string(),
            "source": args.source,
            "today": t(&today), "last_7_days": t(&seven), "all": t(&all),
            "by_source_7_days": group(by_key(&week_rows, "source")),
            "by_model_7_days": group(by_key(&week_rows, "model")),
            "budget_usd_per_day": budget,
            "explain": {
                "cost_usd": "sum of costs the provider reported; a local model reports none and is not priced",
                "priced_calls": "how many calls carried a cost",
                "budget": "inference.budget_usd_per_day in .hexa/project.json; the frontier path refuses once today's priced spend reaches it"
            }
        }))?);
        return Ok(());
    }

    match &args.source {
        Some(src) => println!("{} Inference spend, source {src} ({})", "\u{2b21}".cyan(), hexa_infer::spend_log_path().display()),
        None => println!("{} Inference spend ({})", "\u{2b21}".cyan(), hexa_infer::spend_log_path().display()),
    }
    if rows.is_empty() {
        println!("  nothing recorded yet");
        return Ok(());
    }
    println!();
    println!("  {}", line("today", &today));
    println!("  {}", line("7 days", &seven));
    println!("  {}", line("all", &all));
    println!();
    println!("  {}", "By source, last 7 days".bold());
    for (k, t) in by_key(&week_rows, "source") {
        println!("  {}", line(&k, &t));
    }
    println!();
    println!("  {}", "By model, last 7 days".bold());
    for (k, t) in by_key(&week_rows, "model") {
        println!("  {}", line(&k, &t));
    }
    println!();
    match budget {
        Some(b) => {
            let spent = spend::spent_since(&rows, &spend::start_of_today());
            let left = (b - spent).max(0.0);
            println!("  budget  ${b:.2} per day · ${spent:.2} spent today · ${left:.2} left");
        }
        None => println!("  budget  none (set inference.budget_usd_per_day in .hexa/project.json)"),
    }
    println!("  {}", "A local model reports no cost and is not priced. A claude -p call reports its own.".dimmed());
    Ok(())
}
