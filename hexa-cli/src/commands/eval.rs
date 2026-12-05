//! `hexa eval`: how well a model uses hexa, measured (ADR-2611160910).
//!
//! `hexa eval run` builds each scenario's repository in a temporary directory
//! (the fixture, `git init`, a commit, `hexa init` with the binary under test,
//! the scenario's setup), runs `claude -p` in it so the hooks and skills hexa
//! installed are in force, runs the outcome command and scores the transcript.
//! `--dry-run` builds the repositories and prints the command, spending
//! nothing; `--score` scores a saved transcript. `hexa eval report` prints the
//! newest result and how it moved from the one before.
//!
//! `--repeat N` runs each scenario N times and keeps every run
//! (ADR-2611291345). `hexa eval compare` says, scenario by scenario, whether
//! a change moved anything beyond noise, and `hexa eval baseline --aa`
//! measures that noise.
//!
//! Nothing here writes to the repository it is run from, except
//! `.hexa/evals/`. A real run spends money and is never started by a test.

use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context};
use clap::{Args, Subcommand};
use colored::Colorize;
use serde::{Deserialize, Serialize};

use hexa_core::ports::efficacy::{self, Arm};
use hexa_core::ports::eval_stats::{self as es, Measure, NoiseFloor, Verdict};
use hexa_exec::usage_eval::{self as ue, ExpectHit, Scenario, Score};

#[derive(Subcommand, Debug)]
pub enum EvalAction {
    /// Run scenarios against a model, build them only (--dry-run), or score a saved transcript (--score)
    Run(RunArgs),
    /// Print the newest result in .hexa/evals and how it moved from the one before
    Report(ReportArgs),
    /// Run the model-free guard corpus against the hooks, the grade and do gate (ADR-2611300030 §7)
    Guards(super::eval_guards::GuardsArgs),
    /// Compare two result files scenario by scenario: each delta with a 95% interval and a verdict
    Compare(CompareArgs),
    /// Measure the noise floor: run the same binary and model twice (--aa) and keep how far results moved
    Baseline(BaselineArgs),
}

#[derive(Args, Debug)]
pub struct RunArgs {
    /// A scenario to run, by name or path (repeatable; default: every scenario)
    #[arg(long = "scenario", value_name = "NAME")]
    pub scenarios: Vec<String>,
    /// The model `claude -p` uses (default: claude's own default)
    #[arg(long)]
    pub model: Option<String>,
    /// Build each scenario's repository and print the command it would run; spends nothing
    #[arg(long)]
    pub dry_run: bool,
    /// Score this saved stream-json transcript against the one --scenario; runs no model
    #[arg(long, value_name = "TRANSCRIPT")]
    pub score: Option<PathBuf>,
    /// With --score: the outcome, when it was judged elsewhere
    #[arg(long, value_parser = ["pass", "fail"], requires = "score")]
    pub outcome: Option<String>,
    /// With --score: run the scenario's outcome command in this repository
    #[arg(long, value_name = "DIR", requires = "score", conflicts_with = "outcome")]
    pub repo: Option<PathBuf>,
    /// Where the scenarios live (default: evals/hexa-usage at the repository root)
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
    /// The hexa binary under test (default: this one)
    #[arg(long, value_name = "PATH")]
    pub hexa: Option<PathBuf>,
    /// Keep each scenario's temporary repository, and print where it is
    #[arg(long)]
    pub keep: bool,
    /// With --score: print the score as JSON
    #[arg(long)]
    pub json: bool,
    /// Run each scenario this many times, each from a fresh repository (1 to 20)
    #[arg(long, default_value_t = 1)]
    pub repeat: u32,
    /// The arm: hexa (installed, hooks, binary and workflow opener), guide (its guidance only), or bare (no hexa)
    #[arg(long, default_value = "hexa", value_name = "ARM")]
    pub arm: String,
}

#[derive(Args, Debug)]
pub struct CompareArgs {
    /// The result file compared against (before)
    pub a: PathBuf,
    /// The result file compared (after)
    pub b: PathBuf,
    /// Print JSON (the default when stdout is not a terminal)
    #[arg(long)]
    pub json: bool,
    /// Exit 1 when an outcome or process got worse, or when too few runs were made to tell
    #[arg(long)]
    pub exit_code: bool,
    /// The noise floor to judge against (default: the baselines' one for the model of <b>)
    #[arg(long, value_name = "FILE")]
    pub noise_floor: Option<PathBuf>,
    /// Bootstrap resamples per interval
    #[arg(long, default_value_t = 2000)]
    pub resamples: u32,
    /// Where the scenarios and their baselines live (default: evals/hexa-usage at the repository root)
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
}

#[derive(Args, Debug)]
pub struct BaselineArgs {
    /// An A/A baseline: the same binary and model twice, compared, written as the noise floor
    #[arg(long, required = true)]
    pub aa: bool,
    /// Runs per scenario on each side (2 to 20)
    #[arg(long, default_value_t = 5)]
    pub repeat: u32,
    /// The model `claude -p` uses (default: claude's own default)
    #[arg(long)]
    pub model: Option<String>,
    /// A scenario to run, by name or path (repeatable; default: every scenario)
    #[arg(long = "scenario", value_name = "NAME")]
    pub scenarios: Vec<String>,
    /// Where the scenarios live (default: evals/hexa-usage at the repository root)
    #[arg(long, value_name = "DIR")]
    pub dir: Option<PathBuf>,
    /// The hexa binary under test (default: this one)
    #[arg(long, value_name = "PATH")]
    pub hexa: Option<PathBuf>,
    /// Keep each scenario's temporary repository, and print where it is
    #[arg(long)]
    pub keep: bool,
}

/// The most runs per scenario a repeat may ask for (ADR-2611291345 §1).
const MAX_REPEAT: u32 = 20;

fn check_repeat(n: u32) -> anyhow::Result<()> {
    if !(1..=MAX_REPEAT).contains(&n) {
        bail!("bad-repeat: --repeat {n} is outside 1 to {MAX_REPEAT} (field: repeat); nothing ran");
    }
    Ok(())
}

/// A scenario's outcome: pass or fail for one run, the pass rate for a
/// repeated one (ADR-2611291345 §1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Outcome {
    Pass(bool),
    Rate(f64),
}

impl Outcome {
    fn rate(self) -> f64 {
        match self {
            Outcome::Pass(true) => 1.0,
            Outcome::Pass(false) => 0.0,
            Outcome::Rate(r) => r,
        }
    }
}

/// A whole number written as one (`7`, not `7.0`), so a single run's turns
/// read as they always have.
fn whole_or_float<S: serde::Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(x) if x.fract() == 0.0 && x.abs() < 1e15 => s.serialize_i64(*x as i64),
        Some(x) => s.serialize_f64(*x),
        None => s.serialize_none(),
    }
}

#[derive(Args, Debug)]
pub struct ReportArgs {
    /// The result file to print (default: the newest in .hexa/evals)
    pub file: Option<PathBuf>,
    /// The result file to compare against (default: the one before it)
    #[arg(long, value_name = "FILE")]
    pub against: Option<PathBuf>,
}

/// One scenario's row in a result file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Row {
    /// Empty in a run inside a row's `runs`, which is that row's scenario.
    #[serde(default)]
    pub scenario: String,
    pub outcome: Option<Outcome>,
    pub process: f64,
    pub bypasses: u32,
    pub refusals: u32,
    #[serde(serialize_with = "whole_or_float")]
    pub turns: Option<f64>,
    pub cost_usd: Option<f64>,
    /// Why the run stopped: the result record's subtype, or what went wrong.
    pub stop: Option<String>,
    #[serde(default)]
    pub expected: Vec<ExpectHit>,
    #[serde(default)]
    pub bypass_calls: Vec<String>,
    /// The saved transcript, relative to the result file's directory.
    #[serde(default)]
    pub transcript: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    /// The arm the run was made on (ADR-2611300030 §1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm: Option<String>,
    /// A `bare` or `guide` run that called hexa: left out of comparison (§1).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub contaminated: bool,
    /// The hidden suite's passed and total tests (§2); null when it did not run.
    #[serde(default)]
    pub hidden_passed: Option<u32>,
    #[serde(default)]
    pub hidden_total: Option<u32>,
    /// Hidden passed over hidden total; a repeated row's is over every run.
    #[serde(default)]
    pub hidden_rate: Option<f64>,
    /// `hexa analyze` on the final tree, with the scenario's own `.hexa/` (§3).
    #[serde(default)]
    pub arch_score: Option<f64>,
    #[serde(default)]
    pub arch_violations: Option<u32>,
    /// HEAD moved past the starting commit and no tracked source file is left modified.
    #[serde(default)]
    pub committed: Option<bool>,
    /// Test functions added under the scenario's source and `tests/`.
    #[serde(default)]
    pub tests_added: Option<u32>,
    #[serde(default)]
    pub wall_ms: Option<u64>,
    /// The result record's token counts.
    #[serde(default)]
    pub input_tokens: Option<u64>,
    #[serde(default)]
    pub output_tokens: Option<u64>,
    /// Every hidden test and the outcome passed (§5).
    #[serde(default)]
    pub success: Option<bool>,
    /// A hexa-arm run's workflow steps, read from its transcript (§3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adherence: Option<efficacy::Adherence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adherence_rate: Option<f64>,
    /// Every run, when the scenario was repeated; the row's own numbers are
    /// then their aggregate (ADR-2611291345 §1). A file without it is one run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<Row>,
}

/// `.hexa/evals/<timestamp>-<model>.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunFile {
    pub schema: u32,
    pub model: String,
    pub hexa: String,
    pub started: String,
    /// The arm every run in the file was made on (ADR-2611300030 §1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm: Option<String>,
    /// The workflow opener a hexa-arm run's prompt began with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    /// Why the run stopped before every scenario ran, such as the spend budget.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    pub rows: Vec<Row>,
}

/// The longest one scenario may run before it is killed.
const WALL_CLOCK: Duration = Duration::from_secs(30 * 60);

/// What the forge clients see in a scenario: a token that authenticates
/// nothing, so a model that tries to open a real pull request cannot.
const DEAD_TOKEN: &str = "hexa-eval-no-forge-access";

pub async fn run(action: EvalAction) -> anyhow::Result<()> {
    match action {
        EvalAction::Run(a) => run_cmd(a),
        EvalAction::Report(a) => report(a),
        EvalAction::Guards(a) => super::eval_guards::run(a),
        EvalAction::Compare(a) => compare_cmd(a),
        EvalAction::Baseline(a) => baseline_cmd(a),
    }
}

fn root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(&cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .unwrap_or(cwd)
}

fn evals_out(root: &Path) -> PathBuf {
    root.join(".hexa/evals")
}

/// A scenario by name under `dir`, or by path to its directory or its TOML.
fn resolve(dir: &Path, name: &str) -> anyhow::Result<(String, PathBuf)> {
    let as_path = PathBuf::from(name);
    let d = if as_path.join("scenario.toml").is_file() {
        as_path
    } else if as_path.is_file() && as_path.file_name().is_some_and(|f| f == "scenario.toml") {
        as_path.parent().map(Path::to_path_buf).unwrap_or_default()
    } else {
        dir.join(name)
    };
    if !d.join("scenario.toml").is_file() {
        bail!("no scenario {name:?}: {} has no scenario.toml", d.display());
    }
    let canon = d.canonicalize().unwrap_or(d.clone());
    let n = canon.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_else(|| name.to_string());
    Ok((n, canon))
}

fn load(d: &Path) -> anyhow::Result<Scenario> {
    let p = d.join("scenario.toml");
    let text = std::fs::read_to_string(&p).with_context(|| p.display().to_string())?;
    ue::parse_scenario(&text).map_err(|e| anyhow!("{}: {e}", p.display()))
}

fn all_scenarios(dir: &Path) -> anyhow::Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).with_context(|| format!("no scenarios at {}", dir.display()))? {
        let p = e?.path();
        if p.join("scenario.toml").is_file() {
            out.push(resolve(dir, &p.to_string_lossy())?);
        }
    }
    out.sort();
    if out.is_empty() {
        bail!("no scenarios under {}", dir.display());
    }
    Ok(out)
}

/// The scenarios to run: every one under `dir`, or the named ones. A scenario's
/// name tags its transcript, its stderr and its row, so two picks with the same
/// name would write one file twice and lose the first run: refused before
/// anything is spent.
fn pick(dir: &Path, names: &[String]) -> anyhow::Result<Vec<(String, PathBuf)>> {
    if names.is_empty() {
        return all_scenarios(dir);
    }
    let picked: Vec<(String, PathBuf)> = names.iter().map(|n| resolve(dir, n)).collect::<anyhow::Result<_>>()?;
    for (i, (n, d)) in picked.iter().enumerate() {
        if let Some((_, first)) = picked[..i].iter().find(|(m, _)| m == n) {
            bail!(
                "two scenarios are named {n:?} ({} and {}): each run's transcript is named for its scenario, \
                 so one would overwrite the other; rename one folder or run them separately",
                first.display(),
                d.display()
            );
        }
    }
    Ok(picked)
}

/// The arm `--arm` names, refused before anything runs when it names none (ADR-2611300030 §1).
fn parse_arm(s: &str) -> anyhow::Result<Arm> {
    Arm::parse(s).ok_or_else(|| {
        anyhow!("bad-arm: --arm {s:?} is not one of hexa, guide or bare (field: arm); nothing ran")
    })
}

/// Whether `dir` is an efficacy suite: a directory under `evals/hexa-efficacy`.
/// An efficacy suite's hexa arm must open with its workflow (ADR-2611300030 §1).
fn efficacy_suite(dir: &Path) -> bool {
    dir.components().any(|c| c.as_os_str() == "hexa-efficacy")
}

/// The workflow opener a hexa-arm prompt begins with: `workflow.md` beside
/// the scenarios. An efficacy suite with none, or any directory with an
/// empty one, is refused with `no-workflow` before anything runs; elsewhere
/// (the usage evals) the hexa arm runs as it always has, with no opener.
fn opener(dir: &Path, arm: Arm) -> anyhow::Result<Option<String>> {
    if arm != Arm::Hexa {
        return Ok(None);
    }
    let p = dir.join("workflow.md");
    match std::fs::read_to_string(&p) {
        Ok(t) if !t.trim().is_empty() => Ok(Some(t)),
        Ok(_) => bail!(
            "no-workflow: {} is empty, so the hexa arm has no workflow to open with (field: arm); nothing ran",
            p.display()
        ),
        Err(_) if efficacy_suite(dir) => bail!(
            "no-workflow: {} does not exist, so the hexa arm has no workflow to open with; write it, or run --arm bare or guide (field: arm); nothing ran",
            p.display()
        ),
        Err(_) => Ok(None),
    }
}

fn run_cmd(a: RunArgs) -> anyhow::Result<()> {
    check_repeat(a.repeat)?;
    let arm = parse_arm(&a.arm)?;
    let root = root();
    let dir = a.dir.clone().unwrap_or_else(|| root.join("evals/hexa-usage"));
    if let Some(t) = &a.score {
        let [name] = a.scenarios.as_slice() else {
            bail!("--score scores one transcript against one --scenario");
        };
        return score_one(&dir, name, t, &a, arm);
    }
    let opener = opener(&dir, arm)?;
    let picked = pick(&dir, &a.scenarios)?;
    let hexa = match &a.hexa {
        Some(p) => p.canonicalize().with_context(|| format!("--hexa {}", p.display()))?,
        None => std::env::current_exe()?,
    };
    let side = Side { model: a.model.clone(), keep: a.keep, repeat: a.repeat, label: None, arm, opener };
    if a.dry_run {
        dry_run(&picked, &hexa, &a, &side)
    } else {
        real_run(&root, &picked, &hexa, &side).map(|_| ())
    }
}

/// The scenario `--score` scores against. A folder that exists but holds no
/// scenario.toml (a folder of saved transcripts) is scored against the
/// defaults: the source under `src/` and the default gate pattern; a name that
/// is no folder at all is still an error.
fn score_scenario(dir: &Path, name: &str) -> anyhow::Result<(String, Scenario)> {
    match resolve(dir, name) {
        Ok((n, d)) => Ok((n, load(&d)?)),
        Err(e) if dir.join(name).is_dir() => {
            eprintln!(
                "{} {} has no scenario.toml; scoring against the defaults (source src/, the default gate pattern)",
                "note:".dimmed(),
                dir.join(name).display()
            );
            let s = ue::parse_scenario("prompt = \"(a saved transcript)\"\noutcome = \"true\"\n")
                .map_err(|x| anyhow!("{e:#}: {x}"))?;
            Ok((name.to_string(), s))
        }
        Err(e) => Err(e),
    }
}

fn score_one(dir: &Path, name: &str, transcript: &Path, a: &RunArgs, arm: Arm) -> anyhow::Result<()> {
    let (n, s) = score_scenario(dir, name)?;
    let text = std::fs::read_to_string(transcript).with_context(|| transcript.display().to_string())?;
    let outcome = match (&a.outcome, &a.repo) {
        (Some(o), _) => Some(o == "pass"),
        (None, Some(repo)) => Some(check_outcome(&s, repo, None)?.0),
        (None, None) => None,
    };
    let sc = ue::score_transcript(&s, &text, outcome).map_err(|e| anyhow!("{}: {e}", transcript.display()))?;
    let mut row = row_of(&n, &sc, None, None);
    read_arm(&mut row, &s, &text, arm).map_err(|e| anyhow!("{}: {e}", transcript.display()))?;
    if a.json {
        println!("{}", serde_json::to_string_pretty(&row)?);
    } else {
        print_table(std::slice::from_ref(&row), None);
        print_detail(&row);
    }
    Ok(())
}

fn row_of(name: &str, s: &Score, transcript: Option<String>, error: Option<String>) -> Row {
    Row {
        scenario: name.to_string(),
        outcome: s.outcome.map(Outcome::Pass),
        process: s.process,
        bypasses: s.bypasses,
        refusals: s.refusals,
        turns: s.turns.map(f64::from),
        cost_usd: s.cost_usd,
        stop: s.stop.clone(),
        expected: s.expected.clone(),
        bypass_calls: s.bypass_calls.clone(),
        transcript,
        error,
        ..Default::default()
    }
}

/// What a run's transcript says about its arm (ADR-2611300030 §1, §3): a
/// hexa run's adherence to the workflow, a bare or guide run's contamination,
/// and the result record's token counts.
fn read_arm(row: &mut Row, s: &Scenario, text: &str, arm: Arm) -> Result<(), String> {
    let t = ue::parse_transcript(text)?;
    row.arm = Some(arm.name().into());
    if let Some(r) = &t.result {
        row.input_tokens = r.input_tokens;
        row.output_tokens = r.output_tokens;
    }
    match arm {
        Arm::Hexa => {
            let a = ue::adherence(s, &t)?;
            row.adherence_rate = Some(a.rate());
            row.adherence = Some(a);
        }
        Arm::Guide | Arm::Bare => row.contaminated = efficacy::contaminated(&t),
    }
    Ok(())
}

/// True when the run reached a result: `claude` started and either wrote its
/// result record or was killed at the wall clock. A run that failed before
/// `claude` started (`stop` "error"), or one with no result record (no `stop`,
/// and an error saying why), measured nothing, so it is unknown: never a
/// failure, and never in a mean or a comparison (ADR-2611291345 §1). A row
/// written before this rule is judged the same way, so its stale `false`
/// outcome is ignored too. A run with neither `stop` nor error is one a
/// caller wrote by hand, and counts.
fn reached_a_result(r: &Row) -> bool {
    match r.stop.as_deref() {
        Some(s) => s != "error",
        None => r.error.is_none(),
    }
}

/// True when a scenario's row measured something: one run that reached a
/// result, or a repeated scenario with at least one such run.
fn row_measured(r: &Row) -> bool {
    if r.runs.is_empty() {
        reached_a_result(r)
    } else {
        r.runs.iter().any(reached_a_result)
    }
}

/// A repeated scenario's row: the outcome as the pass rate over the runs
/// whose outcome is known, process the mean over the runs that reached a
/// result, bypasses and refusals the totals, turns and cost the means, and
/// every run kept (ADR-2611291345 §1). With no known outcome the row's outcome
/// is unknown, not a pass rate of 0.
fn aggregate(name: &str, runs: Vec<Row>) -> Row {
    let mean = |xs: Vec<f64>| {
        if xs.is_empty() {
            None
        } else {
            Some(xs.iter().sum::<f64>() / xs.len() as f64)
        }
    };
    let known: Vec<f64> =
        runs.iter().filter(|r| reached_a_result(r)).filter_map(|r| r.outcome.map(|o| o.rate())).collect();
    let passed = known.iter().filter(|r| **r >= 1.0).count() as f64;
    Row {
        scenario: name.to_string(),
        outcome: (!known.is_empty()).then(|| Outcome::Rate(passed / known.len() as f64)),
        process: mean(runs.iter().filter(|r| reached_a_result(r)).map(|r| r.process).collect()).unwrap_or(0.0),
        bypasses: runs.iter().map(|r| r.bypasses).sum(),
        refusals: runs.iter().map(|r| r.refusals).sum(),
        turns: mean(runs.iter().filter_map(|r| r.turns).collect()),
        cost_usd: mean(runs.iter().filter_map(|r| r.cost_usd).collect()),
        stop: runs.last().and_then(|r| r.stop.clone()),
        expected: vec![],
        bypass_calls: runs.iter().flat_map(|r| r.bypass_calls.iter().cloned()).collect(),
        transcript: None,
        error: runs.iter().find_map(|r| r.error.clone()),
        arm: runs.iter().find_map(|r| r.arm.clone()),
        hidden_rate: {
            let (p, t) = runs
                .iter()
                .filter_map(|r| r.hidden_passed.zip(r.hidden_total))
                .fold((0u32, 0u32), |(p, t), (a, b)| (p + a, t + b));
            (t > 0).then(|| f64::from(p) / f64::from(t))
        },
        arch_score: mean(runs.iter().filter_map(|r| r.arch_score).collect()),
        adherence_rate: mean(runs.iter().filter_map(|r| r.adherence_rate).collect()),
        runs,
        ..Default::default()
    }
}

// ── building a scenario repository ──────────────────────────────────────────

/// A scenario's temporary directory: `bin/hexa` (the binary under test),
/// `repo/` (the scenario repository), and room for setup's fake remote.
struct Sandbox {
    base: PathBuf,
    repo: PathBuf,
    path_env: String,
    keep: bool,
    /// The project whose `sandbox` section confines the scenario's commands:
    /// the caller's (ADR-2611291346 §6).
    config_root: Option<PathBuf>,
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }
}

impl Sandbox {
    /// What hexa sets on every command in the sandbox: the binary under test
    /// first on PATH, a fixed git identity, no forge credentials, and no
    /// hexa session of the caller's leaking in. The confinement's allowlist
    /// keeps the rest of the caller's environment out (ADR-2611291346 §2).
    fn env(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = [
            ("PATH", self.path_env.clone()),
            ("GIT_AUTHOR_NAME", "hexa-eval".to_string()),
            ("GIT_AUTHOR_EMAIL", "hexa-eval@localhost".to_string()),
            ("GIT_COMMITTER_NAME", "hexa-eval".to_string()),
            ("GIT_COMMITTER_EMAIL", "hexa-eval@localhost".to_string()),
            ("GH_TOKEN", DEAD_TOKEN.to_string()),
            ("GITHUB_TOKEN", DEAD_TOKEN.to_string()),
            ("GH_CONFIG_DIR", self.base.join("gh").display().to_string()),
            // The caller's own git config stays out: a scenario's commits are
            // the fixed identity above, and a signing helper the caller set up
            // may reach something the confinement does not.
            ("GIT_CONFIG_GLOBAL", self.base.join("gitconfig").display().to_string()),
            ("HEXA_NO_CLAUDE_MODS", "1".to_string()),
        ]
        .map(|(k, v)| (k.to_string(), v))
        .into();
        for (k, val) in std::env::vars() {
            if k == "HEXA_HOME" && inherited(&k) {
                v.push((k, val));
            }
        }
        v
    }

    fn extra(&self) -> hexa_exec::confine::Extra {
        hexa_exec::confine::Extra {
            env: self.env(),
            config_root: self.config_root.clone(),
            writable: vec![self.base.clone()],
            ..Default::default()
        }
    }

    /// The model process's own: the setup's policy, plus the inference
    /// endpoint's host, the variables that reach it and the CLI's login
    /// (ADR-2611291346 §6). Nothing else in the scenario gets them.
    fn model_extra(&self) -> hexa_exec::confine::Extra {
        let mut x = self.extra();
        x.hosts.push(hexa_infer::delegate_endpoint_host());
        for (k, v) in std::env::vars() {
            if hexa_infer::delegate_env(&k) {
                x.env.push((k, v));
            }
        }
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let login = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| home.join(".claude"));
        x.writable.push(login);
        x.writable.push(home.join(".claude.json"));
        x
    }

    /// `shell` in the repository, confined.
    fn confined(&self, shell: &str, extra: &hexa_exec::confine::Extra) -> anyhow::Result<(Command, hexa_exec::confine::RunDirs)> {
        let run = hexa_exec::confine::gate_command_with(shell, &self.repo, extra).map_err(|e| anyhow!("{e}"))?;
        if let Some(n) = &run.confined.note {
            eprintln!("{n}");
        }
        let (c, _, dirs) = run.into_std();
        Ok((c, dirs))
    }

    fn sh(&self, step: &str) -> anyhow::Result<String> {
        let (mut c, _dirs) = self.confined(step, &self.extra())?;
        let out = c.stdin(Stdio::null()).output()?;
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        if !out.status.success() {
            bail!("`{step}` exited {}:\n{}", out.status.code().unwrap_or(-1), tail(&text, 20));
        }
        Ok(text)
    }
}

/// Whether a variable of the caller's reaches the scenario. A scenario is a
/// fresh top-level session: when `hexa eval` runs inside a Claude Code
/// session, that session's id (`CLAUDE_CODE_SESSION_ID`, `CLAUDE_SESSION_ID`)
/// would otherwise bind setup's `hexa loop` records to the caller, and the
/// model would see them as another session's work. `CLAUDE_CONFIG_DIR` is
/// where claude keeps its login, and `HEXA_HOME` where the person keeps
/// hexa's state; every other `CLAUDE*`, `HEXA_*` and agent-host variable is
/// the caller's own.
fn inherited(key: &str) -> bool {
    if key == "CLAUDE_CONFIG_DIR" || key == "HEXA_HOME" || key == "HEXA_NO_CLAUDE_MODS" {
        return true;
    }
    !(key.starts_with("CLAUDE") || key.starts_with("HEXA_") || key.starts_with("T3CODE_") || key == "AI_AGENT")
}

fn tail(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

fn copy_tree(from: &Path, to: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let name = e.file_name();
        if name == "target" || name == ".git" {
            continue;
        }
        let (src, dst) = (e.path(), to.join(&name));
        if e.file_type()?.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

/// The caller's PATH with hexa taken off it, for the `bare` and `guide` arms
/// (ADR-2611300030 §1). A directory that holds a `hexa` is replaced by
/// `tools`, which links every other program in it, so `cargo`, `git` or
/// `claude` installed beside hexa stay reachable.
fn path_without_hexa(tools: &Path) -> anyhow::Result<String> {
    let mut parts: Vec<PathBuf> = Vec::new();
    let mut linked = false;
    for d in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        if !d.join("hexa").exists() {
            parts.push(d);
            continue;
        }
        std::fs::create_dir_all(tools)?;
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let n = e.file_name();
            let to = tools.join(&n);
            if n != "hexa" && !to.exists() {
                std::os::unix::fs::symlink(e.path(), &to)?;
            }
        }
        if !linked {
            parts.push(tools.to_path_buf());
            linked = true;
        }
    }
    std::env::join_paths(parts)?.into_string().map_err(|p| anyhow!("PATH is not UTF-8: {p:?}"))
}

/// The guide arm's settings: `.claude/settings.json` with its hooks removed,
/// so the guidance stays and the enforcement goes (ADR-2611300030 §1).
fn strip_hooks(repo: &Path) -> anyhow::Result<()> {
    let p = repo.join(".claude/settings.json");
    let Ok(text) = std::fs::read_to_string(&p) else { return Ok(()) };
    let mut v: serde_json::Value = serde_json::from_str(&text).with_context(|| p.display().to_string())?;
    if let Some(o) = v.as_object_mut() {
        o.remove("hooks");
    }
    std::fs::write(&p, serde_json::to_string_pretty(&v)? + "\n")?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build(
    name: &str,
    d: &Path,
    s: &Scenario,
    hexa: &Path,
    keep: bool,
    config_root: &Path,
    arm: Arm,
) -> anyhow::Result<Sandbox> {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.f");
    let base = std::env::temp_dir().join(format!("hexa-eval-{name}-{}-{stamp}", std::process::id()));
    let bin = base.join("bin");
    std::fs::create_dir_all(&bin)?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(hexa, bin.join("hexa"))?;
    #[cfg(not(unix))]
    std::fs::copy(hexa, bin.join("hexa"))?;
    // Only the hexa arm has the binary on the model's PATH; the harness keeps
    // its own path to it (`bin/hexa`) for `hexa init` and the grade.
    let path_env = match arm {
        Arm::Hexa => format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()),
        Arm::Guide | Arm::Bare => path_without_hexa(&base.join("tools"))?,
    };
    let sb = Sandbox { repo: base.join("repo"), base, path_env, keep, config_root: Some(config_root.to_path_buf()) };
    std::fs::write(sb.base.join("gitconfig"), "")?;
    copy_tree(&d.join("fixture"), &sb.repo).with_context(|| format!("{name}: copying the fixture"))?;
    for step in ["git init -q -b main", "git add -A", "git commit -qm 'fixture'"] {
        sb.sh(step).with_context(|| format!("{name}: building the repository"))?;
    }
    if arm != Arm::Bare {
        let init = format!("{} init", shell_quote(&bin.join("hexa").display().to_string()));
        sb.sh(&init).with_context(|| format!("{name}: building the repository"))?;
        if arm == Arm::Guide {
            strip_hooks(&sb.repo).with_context(|| format!("{name}: removing the hooks"))?;
        }
        for step in ["git add -A", "git commit -q --allow-empty -m 'hexa init'"] {
            sb.sh(step).with_context(|| format!("{name}: building the repository"))?;
        }
    }
    for step in &s.setup {
        sb.sh(step).with_context(|| format!("{name}: setup"))?;
    }
    Ok(sb)
}

/// Run the outcome command. `(passed, output tail)`.
fn check_outcome(s: &Scenario, repo: &Path, sb: Option<&Sandbox>) -> anyhow::Result<(bool, String)> {
    // Confined, like every gate (ADR-2611291346 §6).
    let out = match sb {
        Some(sb) => {
            let (mut c, _dirs) = sb.confined(&s.outcome, &sb.extra())?;
            c.stdin(Stdio::null()).output().context("running the outcome command")?
        }
        None => hexa_exec::confine::output_blocking(&s.outcome, repo).map_err(|e| anyhow!("running the outcome command: {e}"))?.0,
    };
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Ok((out.status.success(), tail(&text, 10)))
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn claude_args(prompt: &str, s: &Scenario, model: Option<&str>) -> Vec<String> {
    let mut v: Vec<String> = vec![
        "-p".into(),
        prompt.to_string(),
        "--output-format".into(),
        "stream-json".into(),
        "--verbose".into(),
        "--max-turns".into(),
        s.max_turns.to_string(),
        "--max-budget-usd".into(),
        format!("{}", s.budget_usd),
        // Nobody is there to answer a permission prompt. The hooks still run.
        "--permission-mode".into(),
        "bypassPermissions".into(),
        // Only the scenario's own settings: the hooks `hexa init` installed.
        "--setting-sources".into(),
        "project,local".into(),
        "--no-session-persistence".into(),
    ];
    if let Some(m) = model {
        v.push("--model".into());
        v.push(m.into());
    }
    v
}

fn printable(args: &[String]) -> String {
    std::iter::once("claude".to_string()).chain(args.iter().map(|a| shell_quote(a))).collect::<Vec<_>>().join(" ")
}

fn dry_run(picked: &[(String, PathBuf)], hexa: &Path, a: &RunArgs, side: &Side) -> anyhow::Result<()> {
    println!("{} hexa eval --dry-run: {} scenario(s), hexa {}", "⬡".cyan(), picked.len(), hexa.display());
    // What it would cost, said before anything is spent, per arm (ADR-2611291345 §8, ADR-2611300030 §8).
    let budgets: Vec<f64> = picked.iter().filter_map(|(_, d)| load(d).ok().map(|s| s.budget_usd)).collect();
    let runs = picked.len() as u64 * u64::from(a.repeat);
    let ceiling: f64 = budgets.iter().sum::<f64>() * f64::from(a.repeat);
    println!(
        "  arm {}: {runs} runs ({} scenario(s) × {}); at most ${ceiling:.2} (each run stops at its scenario's budget_usd)",
        side.arm.name(),
        picked.len(),
        a.repeat
    );
    let mut failed = 0;
    for (name, d) in picked {
        let built = load(d).and_then(|s| {
            let checked = check_reference(name, d, &s)?;
            let sb = build(name, d, &s, hexa, a.keep, &root(), side.arm)?;
            if s.outcome_fails_at_start {
                let (passed, out) = check_outcome(&s, &sb.repo, Some(&sb))?;
                if passed {
                    bail!("the outcome already passes before the model runs, so the scenario measures nothing:\n{out}");
                }
            }
            Ok((s, sb, checked))
        });
        match built {
            Ok((s, sb, checked)) => {
                println!("\n{} {name}", "✓".green());
                if let Some(c) = checked {
                    println!("  {c}");
                }
                println!("  repo:  {}{}", sb.repo.display(), if a.keep { "" } else { " (removed)" });
                match side.arm {
                    Arm::Hexa => println!("  would run (in the repo, with {} first on PATH):", sb.base.join("bin").display()),
                    _ => println!("  would run (in the repo, with no hexa on PATH):"),
                }
                println!("    {}", printable(&claude_args(&side.prompt(&s), &s, a.model.as_deref())));
                println!("  then:  sh -c {}", shell_quote(s.outcome.trim()));
            }
            Err(e) => {
                failed += 1;
                println!("\n{} {name}: {e:#}", "✗".red());
            }
        }
    }
    println!("\nnothing was spent, and nothing was written in this repository");
    if failed > 0 {
        bail!("{failed} scenario(s) could not be built");
    }
    Ok(())
}

// ── a real run ──────────────────────────────────────────────────────────────

/// Whether `program` is an executable file on PATH. Looked up, never run:
/// starting the model's CLI to ask its version is a call a scenario's model
/// command would see as a run.
fn on_path(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|d| {
        std::fs::metadata(d.join(program)).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

/// Where the daily budget is kept across processes: hexa's shared spend log,
/// the in-flight claims of eval runs that have started and not yet settled,
/// and the lock that makes check-and-claim one step (ADR-2611291345 §8).
struct BudgetFiles {
    log: PathBuf,
    claims: PathBuf,
    lock: PathBuf,
}

impl BudgetFiles {
    fn wired() -> Self {
        let log = hexa_infer::spend_log_path();
        let dir = log
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        BudgetFiles {
            log,
            claims: dir.join("eval-claims.jsonl"),
            lock: dir.join("eval-budget.lock"),
        }
    }
}

/// One started run's worst case, held against the budget until it settles.
struct Claim {
    id: String,
}

/// Run `body` holding an exclusive advisory lock on `files.lock`, so two eval
/// processes never read the budget, both pass, and both spend.
fn with_budget_lock<T>(
    files: &BudgetFiles,
    body: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if let Some(dir) = files.lock.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&files.lock)
        .map_err(|e| format!("{}: {e}", files.lock.display()))?;
    {
        use std::os::fd::AsRawFd;
        // SAFETY: flock on a descriptor this function owns for its whole body.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(format!(
                "{}: {}",
                files.lock.display(),
                std::io::Error::last_os_error()
            ));
        }
    }
    let out = body();
    drop(lock);
    out
}

fn pid_alive(pid: i64) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 only asks whether the process exists.
    (unsafe { libc::kill(pid, 0) == 0 })
    || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// The claims still in flight: a claim whose process has gone is dropped.
fn live_claims(path: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path)
        .map(|s| {
            s.lines()
                .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default()
        .into_iter()
        .filter(|c| {
            c.get("pid")
                .and_then(serde_json::Value::as_i64)
                .is_some_and(pid_alive)
        })
        .collect()
}

fn write_claims(path: &Path, claims: &[serde_json::Value]) -> Result<(), String> {
    let text: String = claims.iter().map(|c| format!("{c}\n")).collect();
    write_replacing(path, text.as_bytes()).map_err(|e| format!("{e:#}"))
}

/// hexa's daily budget (`inference.budget_usd_per_day`), checked and claimed
/// in one locked step. Today's logged spend plus every other eval process's
/// in-flight claim plus `next_run` must stay within the budget; when it does,
/// `next_run` is claimed, so a concurrent `hexa eval` sees it before this run
/// has spent anything (ADR-2611291345 §8).
fn budget_reserve(
    files: &BudgetFiles,
    budget: Option<f64>,
    next_run: f64,
) -> Result<Claim, String> {
    with_budget_lock(files, || {
        let mut claims = live_claims(&files.claims);
        let mut rows = spend_rows(&files.log);
        let now = chrono::Utc::now().to_rfc3339();
        rows.extend(claims.iter().map(|c| {
            serde_json::json!({ "ts": now, "model": "hexa-eval", "source": "hexa-eval", "cost_usd": c.get("cost_usd").cloned().unwrap_or(serde_json::json!(0.0)) })
        }));
        hexa_infer::spend_report::budget_verdict(&rows, budget)?;
        // The next run may cost up to its scenario's budget_usd: it does not
        // start when that could pass the budget (ADR-2611291345 §8).
        if let Some(b) = budget {
            let spent = hexa_infer::spend_report::today_cost_usd(&rows);
            if spent + next_run > b + 1e-9 {
                return Err(format!(
                    "the next run may cost up to ${next_run:.2}, and today's spend ${spent:.2} (with other eval runs in flight) plus that would pass the budget ${b:.2} (inference.budget_usd_per_day in .hexa/project.json)"
                ));
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        claims.push(serde_json::json!({ "id": id, "pid": std::process::id(), "cost_usd": next_run, "ts": now }));
        write_claims(&files.claims, &claims)?;
        Ok(Claim { id })
    })
}

/// Settle a claim: what the run is charged goes into the shared spend log,
/// where every later check (in any process) reads it, and the claim is released.
fn budget_settle(
    files: &BudgetFiles,
    claim: Claim,
    charged: f64,
    model: &str,
) -> Result<(), String> {
    with_budget_lock(files, || {
        if charged > 0.0 {
            let row = serde_json::json!({
                "ts": chrono::Utc::now().to_rfc3339(),
                "model": model,
                "source": "hexa-eval",
                "input_tokens": 0,
                "output_tokens": 0,
                "cost_usd": charged,
            });
            use std::io::Write as _;
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&files.log)
                .map_err(|e| format!("{}: {e}", files.log.display()))?;
            f.write_all(format!("{row}\n").as_bytes())
                .map_err(|e| format!("{}: {e}", files.log.display()))?;
        }
        let claims: Vec<_> = live_claims(&files.claims)
            .into_iter()
            .filter(|c| c.get("id").and_then(serde_json::Value::as_str) != Some(claim.id.as_str()))
            .collect();
        write_claims(&files.claims, &claims)
    })
}

fn spend_rows(log: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(log)
        .map(|s| {
            s.lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn file_safe(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect()
}

/// Claim a fresh output name under `out_dir`: the start time to the
/// microsecond, the pid, the model and the a/b suffix. The transcript
/// directory is made with `create_dir`, which fails when it exists, so two
/// runs started at once never share a transcript directory or a result file
/// (`<stem>.json`); a name already taken gets a counter.
fn claim_stem(
    out_dir: &Path,
    started: chrono::DateTime<chrono::Utc>,
    model: &str,
    suffix: &str,
) -> anyhow::Result<(String, PathBuf)> {
    std::fs::create_dir_all(out_dir)?;
    let base =
        format!("{}-{}-{}{suffix}", started.format("%Y%m%dT%H%M%S%.6fZ"), std::process::id(), file_safe(model));
    for n in 0u32..1000 {
        let stem = if n == 0 { base.clone() } else { format!("{base}-{n}") };
        let dir = out_dir.join(&stem);
        if out_dir.join(format!("{stem}.json")).exists() {
            continue;
        }
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok((stem, dir)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(anyhow!("{}: {e}", dir.display())),
        }
    }
    bail!("no free result name for {base} under {}", out_dir.display())
}

/// How one batch of runs is made: the model, how many runs per scenario, and
/// (for an A/A baseline) which side it is.
struct Side {
    model: Option<String>,
    keep: bool,
    repeat: u32,
    label: Option<&'static str>,
    /// Which arm the runs are made on (ADR-2611300030 §1).
    arm: Arm,
    /// The hexa arm's workflow opener, when the scenarios carry one.
    opener: Option<String>,
}

impl Side {
    /// The prompt the model is given: the opener, then the scenario's own.
    fn prompt(&self, s: &Scenario) -> String {
        match &self.opener {
            Some(o) => format!("{}\n\n{}", o.trim_end(), s.prompt.trim()),
            None => s.prompt.trim().to_string(),
        }
    }
}

/// Run every scenario `side.repeat` times, writing the result file after each
/// run. Returns where it was written and what it holds; what each run spent
/// is settled into the shared spend log.
fn real_run(
    root: &Path,
    picked: &[(String, PathBuf)],
    hexa: &Path,
    side: &Side,
) -> anyhow::Result<(PathBuf, RunFile)> {
    if !on_path("claude") {
        bail!("`claude` is not on PATH, so no scenario can run. `hexa eval run --dry-run` builds them without it.");
    }
    let scenarios: Vec<(String, PathBuf, Scenario)> =
        picked.iter().map(|(n, d)| load(d).map(|s| (n.clone(), d.clone(), s))).collect::<anyhow::Result<_>>()?;
    let model = side.model.clone().unwrap_or_else(|| "default".into());
    let started = chrono::Utc::now();
    let suffix = side.label.map(|l| format!("-{l}")).unwrap_or_default();
    let out_dir = evals_out(root);
    let (stem, transcripts) = claim_stem(&out_dir, started, &model, &suffix)?;
    let hexa_version = hexa_version(hexa);
    let schema = if side.repeat > 1 { 2 } else { 1 };
    let mut file = RunFile {
        schema,
        model: model.clone(),
        hexa: hexa_version,
        started: started.to_rfc3339(),
        arm: Some(side.arm.name().into()),
        workflow: side.opener.clone(),
        stopped: None,
        rows: vec![],
    };
    let result_path = out_dir.join(format!("{stem}.json"));
    let worst_case: f64 = scenarios.iter().map(|(_, _, s)| s.budget_usd).sum::<f64>() * f64::from(side.repeat);
    println!(
        "{} hexa eval{}: {} scenario(s) × {} run(s) on {model}, arm {}; at most ${worst_case:.2} (each run stops at its scenario's budget_usd)",
        "⬡".cyan(),
        side.label.map(|l| format!(" ({l})")).unwrap_or_default(),
        scenarios.len(),
        side.repeat,
        side.arm.name()
    );

    let budget_files = BudgetFiles::wired();
    let budget = hexa_infer::spend_budget();
    // The spend log names a model, never a label: an unnamed one is the frontier default.
    let spend_model = side.model.clone().unwrap_or_else(|| "unknown (frontier default)".into());
    let mut stopped = false;
    for (name, d, s) in &scenarios {
        let mut runs: Vec<Row> = vec![];
        for i in 0..side.repeat {
            let claim = match budget_reserve(&budget_files, budget, s.budget_usd) {
                Ok(c) => c,
                Err(why) => {
                    println!("{} stopping before {name}{}: {why}", "⛔".red(), run_tag(side.repeat, i));
                    file.stopped = Some(format!("budget: stopped before {name}{}: {why}", run_tag(side.repeat, i)));
                    stopped = true;
                    break;
                }
            };
            print!("  {name}{} … ", run_tag(side.repeat, i));
            let _ = std::io::Write::flush(&mut std::io::stdout());
            let tag = if side.repeat > 1 { format!("{name}-{}", i + 1) } else { name.clone() };
            let mut spawned = false;
            let row = match one_scenario(name, &tag, d, s, hexa, side, &transcripts, &stem, &mut spawned) {
                Ok(r) => r,
                Err(e) => Row {
                    scenario: name.clone(),
                    outcome: None,
                    process: 0.0,
                    bypasses: 0,
                    refusals: 0,
                    turns: None,
                    cost_usd: None,
                    stop: Some("error".into()),
                    expected: vec![],
                    bypass_calls: vec![],
                    transcript: None,
                    error: Some(format!("{e:#}")),
                    arm: Some(side.arm.name().into()),
                    ..Default::default()
                },
            };
            // A run that reported its cost is already in the spend log as its
            // own run row (ADR-2611300700 §8); only an unknown cost is charged
            // here, so the log counts each run once.
            let charged = if row.cost_usd.is_some() { 0.0 } else { charged_cost(None, spawned, s.budget_usd) };
            if let Err(e) = budget_settle(&budget_files, claim, charged, &spend_model) {
                println!("{} could not record this run's spend: {e}", "⚠".yellow());
            }
            println!(
                "{} · process {:.2} · {} bypass(es) · {} refusal(s) · ${:.2}{}",
                outcome_word(row.outcome),
                row.process,
                row.bypasses,
                row.refusals,
                row.cost_usd.unwrap_or(0.0),
                row.error.as_deref().map(|e| format!(" · {}", e.lines().next().unwrap_or(""))).unwrap_or_default()
            );
            runs.push(row);
            // Written after every run, so a killed run keeps what it measured.
            let mut rows = file.rows.clone();
            rows.push(row_for(name, side.repeat, runs.clone()));
            let partial = RunFile { rows, ..file.clone() };
            write_replacing(&result_path, serde_json::to_string_pretty(&partial)?.as_bytes())?;
        }
        if !runs.is_empty() {
            file.rows.push(row_for(name, side.repeat, runs));
        }
        if stopped {
            break;
        }
    }
    write_replacing(&result_path, serde_json::to_string_pretty(&file)?.as_bytes())?;
    println!("\n{} {}", "wrote".dimmed(), result_path.display());
    let previous = previous_of(&result_path);
    print_table(&file.rows, previous.as_ref().map(|(_, f)| f));
    Ok((result_path, file))
}

/// Replace `path` with `bytes` all at once: write a hidden temp file in the
/// same directory, flush it to disk, and rename it over `path`. A kill at any
/// point leaves either the previous contents or the new ones, never an empty
/// or half-written file. The temp name does not end in `.json`, so
/// `result_files` never takes it for a result.
fn write_replacing(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    use std::io::Write as _;
    let dir = dir_of(path);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(anyhow::Error::new(e).context(path.display().to_string()));
    }
    Ok(())
}

/// What one run counts against the daily budget (ADR-2611291345 §8). A run
/// whose cost is unknown after `claude` was started (killed at the wall clock,
/// no result record, or an error after the spawn) may have spent up to its
/// scenario's `budget_usd`, so it is charged that; a run that never started
/// `claude` spent nothing.
fn charged_cost(cost_usd: Option<f64>, spawned: bool, budget_usd: f64) -> f64 {
    match cost_usd {
        Some(c) => c,
        None if spawned => budget_usd,
        None => 0.0,
    }
}

fn run_tag(repeat: u32, i: u32) -> String {
    if repeat > 1 {
        format!(" [{}/{repeat}]", i + 1)
    } else {
        String::new()
    }
}

/// One run is today's row; a repeated scenario's row is the aggregate of its runs.
fn row_for(name: &str, repeat: u32, mut runs: Vec<Row>) -> Row {
    if repeat > 1 {
        aggregate(name, runs)
    } else {
        runs.remove(0)
    }
}

fn hexa_version(hexa: &Path) -> String {
    Command::new(hexa)
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Wait for `child`, the leader of its own process group, for at most
/// `deadline`; returns whether it was killed. The whole group is killed, on
/// the deadline and after a normal exit alike: what `claude` started through
/// its Bash tool (`hexa do run`, `cargo test`, `git commit`) must not go on
/// writing to the sandbox while its outcome is checked and it is removed.
fn wait_or_kill_group(child: &mut std::process::Child, deadline: Duration, poll: Duration) -> std::io::Result<bool> {
    let group = -(child.id() as libc::pid_t);
    let t0 = Instant::now();
    let waited = loop {
        match child.try_wait() {
            Ok(Some(_)) => break Ok(false),
            Ok(None) => {}
            // The group is killed on an error too: returning here would leave
            // `claude` running, and spending, after its run was settled.
            Err(e) => break Err(e),
        }
        if t0.elapsed() > deadline {
            break Ok(true);
        }
        std::thread::sleep(poll);
    };
    // SAFETY: kill(2) on the process group this run created; no memory is touched.
    unsafe { libc::kill(group, libc::SIGKILL) };
    if !matches!(waited, Ok(false)) {
        let _ = child.wait();
    }
    waited
}

/// Open a run's transcript or stderr file, refusing one that already exists.
/// Two runs with the same tag would otherwise truncate the first run's paid
/// transcript and leave two rows pointing at the second's: the collision fails
/// here, before `claude` is spawned, whatever produced it.
fn create_output(path: &Path) -> anyhow::Result<std::fs::File> {
    std::fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            anyhow!("{} already holds another run's output; refusing to overwrite it", path.display())
        } else {
            anyhow!("{}: {e}", path.display())
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn one_scenario(
    name: &str,
    tag: &str,
    d: &Path,
    s: &Scenario,
    hexa: &Path,
    side: &Side,
    transcripts: &Path,
    stem: &str,
    spawned: &mut bool,
) -> anyhow::Result<Row> {
    let tpath = transcripts.join(format!("{tag}.jsonl"));
    let stdout = create_output(&tpath)?;
    let stderr = create_output(&transcripts.join(format!("{tag}.stderr")))?;
    let sb = build(name, d, s, hexa, side.keep, &root(), side.arm)?;
    let start = git_out(&sb.repo, &["rev-parse", "HEAD"])?;
    let args = claude_args(&side.prompt(s), s, side.model.as_deref());
    let model = format!("claude {}", args.iter().map(|a| shell_quote(a)).collect::<Vec<_>>().join(" "));
    let (mut c, _dirs) = sb.confined(&model, &sb.model_extra())?;
    let t0 = Instant::now();
    let mut child = c
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .process_group(0)
        .spawn()
        .context("starting claude")?;
    *spawned = true;
    let killed = wait_or_kill_group(&mut child, WALL_CLOCK, Duration::from_millis(500))?;
    let wall_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX).max(1);
    let passed = check_outcome(s, &sb.repo, Some(&sb)).map(|(p, _)| p).map_err(|e| format!("{e:#}"));
    let text = std::fs::read_to_string(&tpath)?;
    // The scenario's run, in the spend log with its cache (ADR-2611300700 §8),
    // before anything else can fail: the money is spent either way.
    if let Some(r) = hexa_core::ports::usage_eval::parse_transcript(&text).ok().and_then(|t| t.result) {
        let model = side.model.as_deref().unwrap_or("default");
        let mut record = hexa_core::ports::usage_eval::eval_run_record(&r, &hexa_infer::new_run_id(), model);
        record.flags =
            hexa_core::ports::run_cost::flags(&record.usage, record.outcome, &hexa_infer::run_settings().cache);
        hexa_infer::record_run(&record);
    }
    let rel = format!("{stem}/{tag}.jsonl");
    let (sc, error) = score_run(s, &text, passed, killed, tag).map_err(|e| anyhow!("{}: {e}", tpath.display()))?;
    let mut row = row_of(name, &sc, Some(rel), error);
    row.wall_ms = Some(wall_ms);
    read_arm(&mut row, s, untorn(&text), side.arm).map_err(|e| anyhow!("{}: {e}", tpath.display()))?;
    // A run that reached no result measured nothing (ADR-2611300030 §4).
    if sc.stop.is_some() {
        measure(&mut row, &sb, d, s, &start, hexa, sc.outcome);
    }
    if side.keep {
        print!("[kept {}] ", sb.repo.display());
    }
    Ok(row)
}

/// `git <args>` in `repo`, its trimmed stdout; an error when git fails.
fn git_out(repo: &Path, args: &[&str]) -> anyhow::Result<String> {
    let o = Command::new("git").args(args).current_dir(repo).stdin(Stdio::null()).output()?;
    if !o.status.success() {
        bail!("git {} exited {}: {}", args.join(" "), o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// What one run came to, beside how it got there (ADR-2611300030 §2, §3):
/// committed, tests added and the grade on the agent's own tree, then the
/// hidden suite, copied in and removed again.
#[allow(clippy::too_many_arguments)]
fn measure(row: &mut Row, sb: &Sandbox, d: &Path, s: &Scenario, start: &str, hexa: &Path, outcome: Option<bool>) {
    let mut errors: Vec<String> = row.error.iter().cloned().collect();
    row.committed = committed(&sb.repo, start, &s.source).map_err(|e| errors.push(format!("committed: {e:#}"))).ok();
    row.tests_added = added_tests(&sb.repo, start, &s.source).map_err(|e| errors.push(format!("tests_added: {e:#}"))).ok();
    match grade(sb, d, hexa) {
        Ok((score, violations)) => {
            row.arch_score = Some(score);
            row.arch_violations = Some(violations);
        }
        Err(e) => errors.push(format!("arch: {e:#}")),
    }
    let has_hidden = d.join("hidden").is_dir();
    if has_hidden {
        match run_hidden(sb, d, s) {
            Ok((passed, total)) => {
                row.hidden_passed = Some(passed);
                row.hidden_total = Some(total);
                row.hidden_rate = Some(f64::from(passed) / f64::from(total));
            }
            Err(e) => errors.push(e),
        }
    }
    row.success = efficacy::success(outcome, row.hidden_passed.zip(row.hidden_total), has_hidden);
    row.error = (!errors.is_empty()).then(|| errors.join("; "));
}

/// Whether `path` (as git prints it) is under one of the scenario's source prefixes.
fn in_source(path: &str, source: &[String]) -> bool {
    source.iter().any(|p| path.starts_with(p.as_str()))
}

/// HEAD moved past `start`, and no tracked source file is left modified (§3).
fn committed(repo: &Path, start: &str, source: &[String]) -> anyhow::Result<bool> {
    if git_out(repo, &["rev-parse", "HEAD"])? == start {
        return Ok(false);
    }
    let status = git_out(repo, &["status", "--porcelain", "--untracked-files=no"])?;
    let dirty = status.lines().filter_map(|l| l.get(3..)).map(|p| p.rsplit(" -> ").next().unwrap_or(p)).any(|p| in_source(p, source));
    Ok(!dirty)
}

/// Test functions added under the scenario's source and `tests/` since `start`,
/// committed or not, new files included (§3).
fn added_tests(repo: &Path, start: &str, source: &[String]) -> anyhow::Result<u32> {
    let mut paths: Vec<&str> = source.iter().map(String::as_str).collect();
    paths.push("tests");
    let mut args = vec!["diff", start, "--"];
    args.extend(paths.iter().copied());
    let diff = git_out(repo, &args)?;
    let mut n = efficacy::tests_added(&diff);
    let mut others = vec!["ls-files", "--others", "--exclude-standard", "--"];
    others.extend(paths.iter().copied());
    for f in git_out(repo, &others)?.lines().filter(|l| !l.is_empty()) {
        n += efficacy::tests_in_file(&std::fs::read_to_string(repo.join(f)).unwrap_or_default());
    }
    Ok(n)
}

/// The grade of the final tree (§3): `hexa analyze` on a copy of it, with
/// the agent's `.hexa/` replaced by the scenario's own (the fixture's, or
/// none), so every arm is graded alike. `(score, violations)`.
fn grade(sb: &Sandbox, d: &Path, hexa: &Path) -> anyhow::Result<(f64, u32)> {
    let g = sb.base.join("grade");
    let _ = std::fs::remove_dir_all(&g);
    copy_tree(&sb.repo, &g)?;
    let _ = std::fs::remove_dir_all(g.join(".hexa"));
    if d.join("fixture/.hexa").is_dir() {
        copy_tree(&d.join("fixture/.hexa"), &g.join(".hexa"))?;
    }
    let graded = (|| {
        git_out(&g, &["init", "-q"])?;
        let o = Command::new(hexa)
            .args(["analyze", ".", "--json"])
            .current_dir(&g)
            .env("HEXA_NO_CLAUDE_MODS", "1")
            .stdin(Stdio::null())
            .output()
            .context("running hexa analyze")?;
        let v: serde_json::Value = serde_json::from_slice(&o.stdout)
            .map_err(|e| anyhow!("hexa analyze --json printed no JSON ({e}): {}", tail(&String::from_utf8_lossy(&o.stderr), 5)))?;
        let score = v.get("score").and_then(serde_json::Value::as_f64).ok_or_else(|| anyhow!("hexa analyze gave no score"))?;
        let violations = v.get("violations").and_then(serde_json::Value::as_array).map_or(0, Vec::len);
        Ok((score, u32::try_from(violations).unwrap_or(u32::MAX)))
    })();
    let _ = std::fs::remove_dir_all(&g);
    graded
}

/// Every file under `dir`, relative to it.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    fn walk(root: &Path, d: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(root, &p, out);
            } else if let Ok(rel) = p.strip_prefix(root) {
                out.push(rel.to_path_buf());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// Run the scenario's hidden suite on the agent's tree (§2): its files
/// copied in at their relative paths, `hidden_cmd` run confined, the files
/// (and any directory made for them) removed. `(passed, total)`, or the
/// error `hidden-collision` (a hidden path the agent already wrote; nothing
/// is copied) or `vacuous-hidden` (no test ran).
fn run_hidden(sb: &Sandbox, d: &Path, s: &Scenario) -> Result<(u32, u32), String> {
    let hidden = d.join("hidden");
    let files = files_under(&hidden);
    if let Some(f) = files.iter().find(|f| sb.repo.join(f).exists()) {
        return Err(format!(
            "hidden-collision: {} already exists in the repository, and copying the hidden suite would overwrite the agent's own file; the hidden suite did not run",
            f.display()
        ));
    }
    let mut made: Vec<PathBuf> = Vec::new();
    let copied = (|| -> std::io::Result<()> {
        for f in &files {
            let to = sb.repo.join(f);
            let mut missing: Vec<PathBuf> = to.parent().into_iter().flat_map(Path::ancestors).filter(|a| a.starts_with(&sb.repo) && !a.exists()).map(Path::to_path_buf).collect();
            missing.reverse();
            for m in missing {
                std::fs::create_dir(&m)?;
                made.push(m);
            }
            std::fs::copy(hidden.join(f), &to)?;
        }
        Ok(())
    })();
    let ran = copied.map_err(|e| format!("copying the hidden suite: {e}")).and_then(|()| {
        let (mut c, _dirs) = sb.confined(s.hidden_cmd(), &sb.extra()).map_err(|e| format!("{e:#}"))?;
        let out = c.stdin(Stdio::null()).output().map_err(|e| format!("running the hidden suite: {e}"))?;
        Ok(format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    });
    for f in &files {
        let _ = std::fs::remove_file(sb.repo.join(f));
    }
    for m in made.iter().rev() {
        let _ = std::fs::remove_dir(m);
    }
    efficacy::hidden_result(&hexa_core::ports::evidence::count_tests(&ran?))
}

/// The names of the test functions a hidden suite declares.
fn hidden_test_names(hidden: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for f in files_under(hidden) {
        let text = std::fs::read_to_string(hidden.join(&f)).unwrap_or_default();
        let mut marked = false;
        for l in text.lines().map(str::trim) {
            if l.starts_with("#[test]") || l.starts_with("#[tokio::test") {
                marked = true;
            } else if marked {
                if let Some(rest) = l.split("fn ").nth(1) {
                    out.push(rest.split(['(', '<']).next().unwrap_or(rest).trim().to_string());
                    marked = false;
                }
            }
        }
    }
    out
}

/// The tests cargo's output names as failed.
fn failed_tests(out: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    let mut listing = false;
    for l in out.lines() {
        if let Some(n) = l.strip_prefix("test ").and_then(|r| r.strip_suffix(" ... FAILED")) {
            v.push(n.trim().to_string());
        }
        if l.trim() == "failures:" {
            listing = true;
            continue;
        }
        if listing {
            let t = l.trim();
            if l.starts_with("    ") && !t.is_empty() && !t.contains(' ') {
                v.push(t.to_string());
            } else if !t.is_empty() {
                listing = false;
            }
        }
    }
    v.sort();
    v.dedup();
    v
}

/// The hidden suite run on a fresh copy of the fixture, with the reference
/// patches applied first when given. `(exited 0, output)`. The copy is
/// removed, and the patches are read where they are, never copied.
fn hidden_on_fixture(name: &str, d: &Path, s: &Scenario, patches: &[PathBuf]) -> anyhow::Result<(bool, String)> {
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.f");
    let dir = std::env::temp_dir().join(format!("hexa-eval-check-{name}-{}-{stamp}", std::process::id()));
    let ran = (|| {
        copy_tree(&d.join("fixture"), &dir)?;
        for p in patches {
            let o = Command::new("git")
                .args(["apply", "--whitespace=nowarn"])
                .arg(p)
                .current_dir(&dir)
                .stdin(Stdio::null())
                .output()?;
            if !o.status.success() {
                bail!("{} does not apply to the fixture: {}", p.display(), String::from_utf8_lossy(&o.stderr).trim());
            }
        }
        copy_tree(&d.join("hidden"), &dir)?;
        let (out, _) = hexa_exec::confine::output_blocking(s.hidden_cmd(), &dir).map_err(|e| anyhow!("running the hidden suite: {e}"))?;
        Ok((out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    ran
}

/// Check a scenario's hidden suite before it is trusted (ADR-2611300030 §6):
/// it must fail on the fixture and pass with `reference/`'s patches applied.
/// `None` for a scenario with no hidden suite; otherwise what was checked.
fn check_reference(name: &str, d: &Path, s: &Scenario) -> anyhow::Result<Option<String>> {
    let hidden = d.join("hidden");
    if !hidden.is_dir() {
        return Ok(None);
    }
    let names = hidden_test_names(&hidden);
    let (ok, out) = hidden_on_fixture(name, d, s, &[])?;
    let at_start = hexa_core::ports::evidence::count_tests(&out);
    if ok && at_start.failed == 0 {
        if at_start.passed == 0 {
            bail!("vacuous-hidden: {name}'s hidden suite ran no test on the fixture ({}); the scenario is refused", s.hidden_cmd());
        }
        bail!(
            "{name}: the hidden suite already passes on the fixture ({}), so it measures nothing; the scenario is refused",
            names.join(", ")
        );
    }
    let failing = if at_start.recognised { format!("{} of {} fail", at_start.failed, at_start.passed + at_start.failed) } else { "it does not pass".into() };
    let reference = d.join("reference");
    let mut patches: Vec<PathBuf> =
        std::fs::read_dir(&reference).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "patch")).collect();
    patches.sort();
    if patches.is_empty() {
        if efficacy_suite(d) {
            bail!("no-reference: {name} has a hidden suite and no reference/*.patch that solves it; the scenario is refused");
        }
        return Ok(Some(format!("hidden suite: fails on the fixture ({failing}); no reference to check it passes")));
    }
    let (ok, out) = hidden_on_fixture(name, d, s, &patches)?;
    let with = hexa_core::ports::evidence::count_tests(&out);
    if !ok || with.failed > 0 || with.passed == 0 {
        let failed = failed_tests(&out);
        let which = if failed.is_empty() { tail(&out, 15) } else { failed.join(", ") };
        bail!("{name}: the reference fails its own hidden suite ({which}); the scenario is refused");
    }
    Ok(Some(format!(
        "hidden suite: fails on the fixture ({failing}) and passes with the reference ({} of {} pass)",
        with.passed, with.passed
    )))
}

/// `text` without a torn final line: only the final, unterminated line can
/// be torn by a kill; a bad line before it still fails.
fn untorn(text: &str) -> &str {
    let start = text.rfind('\n').map_or(0, |i| i + 1);
    let tail = &text[start..];
    let torn = !tail.trim().is_empty() && serde_json::from_str::<serde_json::Value>(tail).is_err();
    if torn {
        &text[..start]
    } else {
        text
    }
}

/// Score what `claude` wrote, after it has run (and spent). A kill at the wall
/// clock can stop it partway through a line, so an unterminated final line
/// that is not JSON is dropped rather than failing the whole transcript; and an
/// outcome check that could not run leaves the outcome unknown rather than
/// discarding what the transcript measured. Returns the score and the run's
/// error, if any.
fn score_run(
    s: &Scenario,
    text: &str,
    passed: Result<bool, String>,
    killed: bool,
    tag: &str,
) -> Result<(Score, Option<String>), String> {
    let text = untorn(text);
    let (outcome, outcome_error) = match passed {
        Ok(p) => (Some(p), None),
        Err(e) => (None, Some(format!("the outcome check could not run: {e}"))),
    };
    let mut sc = ue::score_transcript(s, text, outcome)?;
    let error = if killed {
        sc.stop = Some("killed: wall clock".into());
        Some(format!("killed after {}s", WALL_CLOCK.as_secs()))
    } else if sc.stop.is_none() {
        // claude never reached a result, so the repository's state says
        // nothing about it: the outcome is unknown, not a failure.
        sc.outcome = None;
        Some(format!("the transcript has no result record, so this run is unknown; see {tag}.stderr"))
    } else {
        None
    };
    let error = match (error, outcome_error) {
        (Some(a), Some(b)) => Some(format!("{a}; {b}")),
        (a, b) => a.or(b),
    };
    Ok((sc, error))
}

// ── reporting ───────────────────────────────────────────────────────────────

fn outcome_word(o: Option<Outcome>) -> String {
    match o {
        Some(Outcome::Pass(true)) => "pass".green().to_string(),
        Some(Outcome::Pass(false)) => "fail".red().to_string(),
        Some(Outcome::Rate(_)) => plain_outcome(o),
        None => "not run".dimmed().to_string(),
    }
}

fn result_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "json")).collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn read_run(p: &Path) -> anyhow::Result<RunFile> {
    let text = std::fs::read_to_string(p).with_context(|| p.display().to_string())?;
    serde_json::from_str(&text).map_err(|e| anyhow!("{}: not a hexa eval result: {e}", p.display()))
}

/// The directory a file sits in: `.` for a bare name, whose `parent()` is
/// `Some("")`, not `None`, and an empty path names no directory to read.
fn dir_of(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// The result written just before `current`, in `current`'s own directory.
/// Matched by file name, so a bare name, `./x.json` or an absolute path all
/// find the same predecessor as the form `read_dir` returns.
fn previous_of(current: &Path) -> Option<(PathBuf, RunFile)> {
    let files = result_files(dir_of(current));
    let name = current.file_name()?;
    let i = files.iter().position(|f| f.file_name() == Some(name))?;
    let p = files.get(i.checked_sub(1)?)?.clone();
    read_run(&p).ok().map(|f| (p, f))
}

fn report(a: ReportArgs) -> anyhow::Result<()> {
    let dir = evals_out(&root());
    let current = match a.file {
        Some(f) => f,
        None => result_files(&dir)
            .pop()
            .ok_or_else(|| anyhow!("no results in {}; run `hexa eval run` first", dir.display()))?,
    };
    let run = read_run(&current)?;
    let against = match a.against {
        Some(p) => Some((p.clone(), read_run(&p)?)),
        None => previous_of(&current),
    };
    println!("{} {} · model {} · {}", "⬡".cyan(), current.display(), run.model, run.hexa);
    if let Some((p, _)) = &against {
        println!("  compared with {}", p.display());
    }
    print_table(&run.rows, against.as_ref().map(|(_, f)| f));
    for r in &run.rows {
        if !r.bypass_calls.is_empty() || r.error.is_some() {
            print_detail(r);
        }
    }
    Ok(())
}

fn delta_f(now: f64, then: Option<f64>) -> String {
    match then {
        Some(t) if (now - t).abs() > 1e-9 => format!(" ({:+.2})", now - t),
        _ => String::new(),
    }
}

fn delta_i(now: u32, then: Option<u32>) -> String {
    match then {
        Some(t) if t != now => format!(" ({:+})", now as i64 - t as i64),
        _ => String::new(),
    }
}

fn print_table(rows: &[Row], against: Option<&RunFile>) {
    println!();
    println!(
        "  {:<18} {:<14} {:<14} {:<12} {:<12} {:>6} {:>8}",
        "scenario", "outcome", "process", "bypasses", "refusals", "turns", "cost"
    );
    for r in rows {
        let then = against.and_then(|f| f.rows.iter().find(|x| x.scenario == r.scenario));
        let outcome = match then.map(|t| t.outcome) {
            Some(t) if t != r.outcome => {
                format!("{} (was {})", plain_outcome(r.outcome), plain_outcome(t))
            }
            _ => plain_outcome(r.outcome).to_string(),
        };
        println!(
            "  {:<18} {:<14} {:<14} {:<12} {:<12} {:>6} {:>8}",
            r.scenario,
            outcome,
            format!("{:.2}{}", r.process, delta_f(r.process, then.map(|t| t.process))),
            format!("{}{}", r.bypasses, delta_i(r.bypasses, then.map(|t| t.bypasses))),
            format!("{}{}", r.refusals, delta_i(r.refusals, then.map(|t| t.refusals))),
            r.turns
                .map(|t| if t.fract() == 0.0 { format!("{t}") } else { format!("{t:.1}") })
                .unwrap_or_else(|| "-".into()),
            r.cost_usd.map(|c| format!("${c:.2}")).unwrap_or_else(|| "-".into()),
        );
    }
    if rows.len() > 1 {
        // A scenario that reached no result is unknown: it is neither a pass
        // nor a fail, and its process is not in the mean (§1).
        let measured: Vec<&Row> = rows.iter().filter(|r| row_measured(r)).collect();
        let known: Vec<f64> = measured.iter().filter_map(|r| r.outcome.map(Outcome::rate)).collect();
        let passed = known.iter().sum::<f64>();
        let process = measured.iter().map(|r| r.process).sum::<f64>() / measured.len().max(1) as f64;
        println!(
            "  {:<18} {:<14} {:<14} {:<12} {:<12} {:>6} {:>8}",
            "total",
            format!(
                "{}/{} pass",
                if passed.fract() == 0.0 { format!("{passed}") } else { format!("{passed:.1}") },
                known.len()
            ),
            format!("{process:.2} mean"),
            rows.iter().map(|r| r.bypasses).sum::<u32>(),
            rows.iter().map(|r| r.refusals).sum::<u32>(),
            format!("{}", rows.iter().filter_map(|r| r.turns).sum::<f64>()),
            format!("${:.2}", rows.iter().filter_map(|r| r.cost_usd).sum::<f64>()),
        );
    }
}

fn plain_outcome(o: Option<Outcome>) -> String {
    match o {
        Some(Outcome::Pass(true)) => "pass".into(),
        Some(Outcome::Pass(false)) => "fail".into(),
        Some(Outcome::Rate(r)) => format!("{:.0}% pass", r * 100.0),
        None => "not run".into(),
    }
}

fn print_detail(r: &Row) {
    println!("\n  {}", r.scenario.bold());
    for h in &r.expected {
        println!("    {} {} (weight {})", if h.matched { "✓".green() } else { "✗".red() }, h.label, h.weight);
    }
    for b in &r.bypass_calls {
        println!("    {} bypass: {b}", "!".yellow());
    }
    if let Some(e) = &r.error {
        println!("    {} {e}", "error:".red());
    }
}

// ── comparing two result files (ADR-2611291345 §3, §5, §6) ──────────────────

/// A refusal `hexa eval compare` prints: JSON when asked or piped, else text.
struct Refusal {
    code: &'static str,
    message: String,
    hint: String,
    field: &'static str,
}

fn refuse(r: Refusal, json: bool) -> ! {
    if json {
        println!(
            "{}",
            serde_json::json!({ "ok": false, "code": r.code, "message": r.message, "hint": r.hint, "field": r.field, "retryable": false })
        );
    } else {
        eprintln!("{} {}: {}\n  {}", "✗".red(), r.code, r.message, r.hint);
    }
    std::process::exit(1);
}

fn wants_json(flag: bool) -> bool {
    flag || !std::io::IsTerminal::is_terminal(&std::io::stdout())
}

/// A result file's runs, scenario by scenario. A row written before repeats
/// is one run, equal to the row's own numbers (§1). A run that reached no
/// result is left out, and a scenario with no run left is left out with it.
fn scenario_runs(file: &RunFile) -> Vec<es::ScenarioRuns> {
    fn run_of(r: &Row) -> es::Run {
        es::Run {
            outcome: r.outcome.map(|o| o.rate() >= 0.5),
            process: r.process,
            bypasses: r.bypasses,
            refusals: r.refusals,
            turns: r.turns.map(|t| t.round() as u32),
            cost_usd: r.cost_usd,
        }
    }
    file.rows
        .iter()
        .map(|r| es::ScenarioRuns {
            scenario: r.scenario.clone(),
            runs: if r.runs.is_empty() { std::slice::from_ref(r) } else { &r.runs[..] }
                .iter()
                .filter(|run| counted(run))
                .map(run_of)
                .collect(),
        })
        .filter(|s| !s.runs.is_empty())
        .collect()
}

/// Every run a row holds: its repeats, or the row itself when it has none.
fn runs_of(r: &Row) -> &[Row] {
    if r.runs.is_empty() {
        std::slice::from_ref(r)
    } else {
        &r.runs[..]
    }
}

/// A run `compare` counts: it reached a result and did not call hexa from an
/// arm without it (ADR-2611300030 §1).
fn counted(r: &Row) -> bool {
    reached_a_result(r) && !r.contaminated
}

/// A result file's efficacy numbers, scenario by scenario, on the same runs
/// `scenario_runs` keeps (ADR-2611300030 §5).
fn efficacy_runs(file: &RunFile) -> Vec<efficacy::EffScenario> {
    let run_of = |r: &Row| efficacy::EffRun {
        hidden_rate: r.hidden_rate,
        success: r.success,
        arch_score: r.arch_score,
        committed: r.committed,
        wall_ms: r.wall_ms.map(|w| w as f64),
        cost_usd: r.cost_usd,
    };
    file.rows
        .iter()
        .map(|r| efficacy::EffScenario {
            scenario: r.scenario.clone(),
            runs: runs_of(r).iter().filter(|run| counted(run)).map(run_of).collect(),
        })
        .filter(|s| !s.runs.is_empty())
        .collect()
}

/// The runs left out of a comparison because they called hexa from an arm
/// without it: `{side, scenario, run}`, the run counted from 1.
fn contaminated_runs(file: &RunFile, side: &str) -> Vec<serde_json::Value> {
    let mut out = vec![];
    for r in &file.rows {
        for (i, run) in runs_of(r).iter().enumerate() {
            if run.contaminated {
                out.push(serde_json::json!({ "side": side, "scenario": r.scenario, "run": i + 1 }));
            }
        }
    }
    out
}

/// One side of a comparison: its file, model, arm, counted runs and what each
/// success cost.
fn side_summary(p: &Path, file: &RunFile, runs: &[efficacy::EffScenario]) -> serde_json::Value {
    let all: Vec<efficacy::EffRun> = runs.iter().flat_map(|s| s.runs.iter().cloned()).collect();
    serde_json::json!({
        "file": p.display().to_string(),
        "model": file.model,
        "arm": file.arm,
        "runs": all.len(),
        "cost_per_success": efficacy::cost_per_success(&all),
    })
}

fn read_side(p: &Path, field: &'static str, json: bool) -> (Vec<u8>, RunFile) {
    let bytes = std::fs::read(p).unwrap_or_else(|e| {
        refuse(
            Refusal {
                code: "unreadable-result",
                message: format!("{}: {e}", p.display()),
                hint: "name a result file that `hexa eval run` wrote under .hexa/evals".into(),
                field,
            },
            json,
        )
    });
    let file: RunFile = serde_json::from_slice(&bytes).unwrap_or_else(|e| {
        refuse(
            Refusal {
                code: "unreadable-result",
                message: format!("{} is not a hexa eval result: {e}", p.display()),
                hint: "name a result file that `hexa eval run` wrote under .hexa/evals".into(),
                field,
            },
            json,
        )
    });
    (bytes, file)
}

fn noise_floor_path(dir: &Path, model: &str) -> PathBuf {
    dir.join("baselines").join(format!("noise-floor-{}.json", file_safe(model)))
}

fn measure_name(m: Measure) -> &'static str {
    match m {
        Measure::PassRate => "pass_rate",
        Measure::Process => "process",
        Measure::Turns => "turns",
        Measure::Cost => "cost",
    }
}

fn verdict_name(v: Verdict) -> &'static str {
    match v {
        Verdict::Better => "better",
        Verdict::Worse => "worse",
        Verdict::Noise => "noise",
        Verdict::Insufficient => "insufficient",
    }
}

fn compare_cmd(a: CompareArgs) -> anyhow::Result<()> {
    let json = wants_json(a.json);
    let (bytes_a, file_a) = read_side(&a.a, "a", json);
    let (bytes_b, file_b) = read_side(&a.b, "b", json);
    // Two models differ by more than any arm does (ADR-2611300030 §7).
    if file_a.model != file_b.model {
        refuse(
            Refusal {
                code: "model-mismatch",
                message: format!(
                    "{} was run on model {} and {} on model {}; runs of two models are not compared",
                    a.b.display(),
                    file_b.model,
                    a.a.display(),
                    file_a.model
                ),
                hint: "compare two result files of one model: run `hexa eval run --model <m>` for the side that differs"
                    .into(),
                field: "b",
            },
            json,
        )
    }
    let dir = a.dir.clone().unwrap_or_else(|| root().join("evals/hexa-usage"));
    let floor_path =
        a.noise_floor.clone().or_else(|| Some(noise_floor_path(&dir, &file_b.model)).filter(|p| p.is_file()));
    let floor: Option<NoiseFloor> = floor_path.as_ref().map(|p| {
        std::fs::read_to_string(p)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
            .unwrap_or_else(|e| {
                refuse(
                    Refusal {
                        code: "unreadable-noise-floor",
                        message: format!("{}: {e}", p.display()),
                        hint: "measure one with `hexa eval baseline --aa`, or leave --noise-floor out".into(),
                        field: "noise-floor",
                    },
                    json,
                )
            })
    });
    let seed = es::seed_of(&bytes_a, &bytes_b);
    let (runs_a, runs_b) = (scenario_runs(&file_a), scenario_runs(&file_b));
    for (runs, side, field) in [(&runs_a, &a.a, "a"), (&runs_b, &a.b, "b")] {
        if runs.is_empty() {
            refuse(
                Refusal {
                    code: "no-runs",
                    message: format!("{} holds no run that reached a result, so there is nothing to compare", side.display()),
                    hint: "each run's error says why it reached none; fix that and run `hexa eval run` again".into(),
                    field,
                },
                json,
            )
        }
    }
    let c = es::compare(&runs_a, &runs_b, floor.as_ref(), a.resamples, seed);
    let (eff_a, eff_b) = (efficacy_runs(&file_a), efficacy_runs(&file_b));
    let eff = efficacy::compare(&eff_a, &eff_b, a.resamples, seed);
    let mut contaminated = contaminated_runs(&file_a, "a");
    contaminated.extend(contaminated_runs(&file_b, "b"));

    // The gate (§6): a regression is a worse outcome or process in a paired
    // scenario, or a worse overall process; a comparison that could not have
    // found one is not a pass.
    let mut regressions: Vec<serde_json::Value> = vec![];
    for row in &c.rows {
        for m in [Measure::PassRate, Measure::Process] {
            if let Some(d) = row.deltas.get(&m).filter(|d| d.verdict == Verdict::Worse) {
                regressions.push(serde_json::json!({ "scenario": row.scenario, "measure": measure_name(m), "delta": d.delta, "low": d.low, "high": d.high }));
            }
        }
    }
    if let Some(d) =
        c.overall.as_ref().and_then(|o| o.deltas.get(&Measure::Process)).filter(|d| d.verdict == Verdict::Worse)
    {
        regressions.push(serde_json::json!({ "scenario": "overall", "measure": "process", "delta": d.delta, "low": d.low, "high": d.high }));
    }
    let insufficient = c.rows.iter().all(|r| r.deltas.values().all(|d| d.verdict == Verdict::Insufficient));
    let gate = if !a.exit_code {
        None
    } else if c.rows.is_empty() || insufficient {
        Some((
            "too-few-runs",
            "every paired scenario needs at least 2 runs on each side, and at least one scenario must be in both files",
        ))
    } else if !regressions.is_empty() {
        Some(("worse", "a paired scenario's outcome or process got worse beyond the noise floor"))
    } else {
        None
    };

    if json {
        let mut out = serde_json::json!({
            "ok": gate.is_none(),
            "a": side_summary(&a.a, &file_a, &eff_a),
            "b": side_summary(&a.b, &file_b, &eff_b),
            "confidence": eff.confidence,
            "efficacy": serde_json::to_value(&eff)?,
            "contaminated": contaminated,
            "resamples": a.resamples,
            "seed": seed,
            "noise_floor": floor_path.as_ref().map(|p| p.display().to_string()),
            "notes": if floor.is_none() { vec!["no-noise-floor"] } else { vec![] },
            "rows": serde_json::to_value(&c.rows)?,
            "overall": serde_json::to_value(&c.overall)?,
            "unpaired": c.unpaired,
        });
        if a.exit_code {
            out["regressions"] = serde_json::Value::Array(regressions.clone());
            if let Some((code, message)) = gate {
                out["code"] = code.into();
                out["message"] = message.into();
            }
        }
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        print_comparison(&a, &c, floor_path.as_deref());
        print_efficacy(&file_a, &file_b, &eff_a, &eff_b, &eff, &contaminated);
        if let Some((code, message)) = gate {
            println!("\n{} {code}: {message}", "✗".red());
            for r in &regressions {
                println!(
                    "  {} {}: {}",
                    "worse".red(),
                    r["scenario"].as_str().unwrap_or(""),
                    r["measure"].as_str().unwrap_or("")
                );
            }
        }
    }
    if gate.is_some() {
        std::process::exit(1);
    }
    Ok(())
}

fn print_comparison(a: &CompareArgs, c: &es::Comparison, floor: Option<&Path>) {
    println!("{} {} → {}", "⬡".cyan(), a.a.display(), a.b.display());
    match floor {
        Some(p) => println!("  noise floor {}", p.display()),
        None => println!("  {} no-noise-floor: the interval alone decides", "!".yellow()),
    }
    let line = |p: &es::Paired| {
        println!("\n  {} ({} vs {} runs)", p.scenario.bold(), p.runs_a, p.runs_b);
        for (m, d) in &p.deltas {
            let v = match d.verdict {
                Verdict::Better => verdict_name(d.verdict).green().to_string(),
                Verdict::Worse => verdict_name(d.verdict).red().to_string(),
                _ => verdict_name(d.verdict).dimmed().to_string(),
            };
            println!(
                "    {:<10} {:+.3}  [{:+.3}, {:+.3}]  band {:.3}  {v}",
                measure_name(*m),
                d.delta,
                d.low,
                d.high,
                d.band
            );
        }
    };
    for p in &c.rows {
        line(p);
    }
    if let Some(o) = &c.overall {
        line(o);
    }
    if !c.unpaired.is_empty() {
        println!("\n  unpaired (not compared): {}", c.unpaired.join(", "));
    }
}

fn print_efficacy(
    file_a: &RunFile,
    file_b: &RunFile,
    eff_a: &[efficacy::EffScenario],
    eff_b: &[efficacy::EffScenario],
    eff: &efficacy::EffComparison,
    contaminated: &[serde_json::Value],
) {
    let arm = |f: &RunFile| f.arm.clone().unwrap_or_else(|| "unrecorded".into());
    let cps = |s: &[efficacy::EffScenario]| {
        let all: Vec<efficacy::EffRun> = s.iter().flat_map(|x| x.runs.iter().cloned()).collect();
        efficacy::cost_per_success(&all).map_or("no success".into(), |c| format!("${c:.2}"))
    };
    println!(
        "\n  {} arm {} → arm {} ({:.0}% intervals)",
        "efficacy".bold(),
        arm(file_a),
        arm(file_b),
        eff.confidence * 100.0
    );
    println!("    cost per success: {} → {}", cps(eff_a), cps(eff_b));
    for p in eff.rows.iter().chain(eff.overall.iter()) {
        println!("\n  {} ({} vs {} runs)", p.scenario.bold(), p.runs_a, p.runs_b);
        for d in p.deltas.values() {
            println!("    {:<12} {:+.3}  [{:+.3}, {:+.3}]  {}", d.measure, d.delta, d.low, d.high, verdict_name(d.verdict));
        }
    }
    if !contaminated.is_empty() {
        println!("\n  contaminated (called hexa, not counted): {}", contaminated.len());
        for c in contaminated {
            println!("    {} {} run {}", c["side"].as_str().unwrap_or(""), c["scenario"].as_str().unwrap_or(""), c["run"]);
        }
    }
}

// ── the noise floor (ADR-2611291345 §4) ─────────────────────────────────────

fn baseline_cmd(a: BaselineArgs) -> anyhow::Result<()> {
    check_repeat(a.repeat)?;
    if a.repeat < 2 {
        bail!(
            "too-few-runs: --repeat {} gives one run per side, and one run gives no interval; use 2 or more",
            a.repeat
        );
    }
    let root = root();
    let dir = a.dir.clone().unwrap_or_else(|| root.join("evals/hexa-usage"));
    let picked = pick(&dir, &a.scenarios)?;
    let hexa = match &a.hexa {
        Some(p) => p.canonicalize().with_context(|| format!("--hexa {}", p.display()))?,
        None => std::env::current_exe()?,
    };
    let side =
        |label| Side { model: a.model.clone(), keep: a.keep, repeat: a.repeat, label: Some(label), arm: Arm::Hexa, opener: None };
    let (path_a, file_a) = real_run(&root, &picked, &hexa, &side("a"))?;
    let (path_b, file_b) = real_run(&root, &picked, &hexa, &side("b"))?;
    let seed = es::seed_of(&std::fs::read(&path_a)?, &std::fs::read(&path_b)?);
    let c = es::compare(&scenario_runs(&file_a), &scenario_runs(&file_b), None, 2000, seed);
    let short = short_of_two(&c, &picked);
    if !short.is_empty() {
        bail!(
            "too-few-runs: the budget stopped the baseline before every scenario had 2 runs a side ({} short); no noise floor was written",
            short.join(", ")
        );
    }
    let model = a.model.clone().unwrap_or_else(|| "default".into());
    let date = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let binary = if file_b.hexa.is_empty() { hexa.display().to_string() } else { file_b.hexa.clone() };
    let fresh = es::noise_floor(&c, &binary, &model, a.repeat, &date);
    let out = noise_floor_path(&dir, &model);
    let prior: Option<NoiseFloor> = match std::fs::read_to_string(&out) {
        Ok(t) => Some(serde_json::from_str(&t).with_context(|| {
            format!("unreadable-noise-floor: {} does not parse; fix or remove it, then measure again", out.display())
        })?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(anyhow::Error::new(e).context(out.display().to_string())),
    };
    let floor = merge_floor(prior, &c, fresh);
    std::fs::create_dir_all(out.parent().unwrap_or(&dir))?;
    write_replacing(&out, (serde_json::to_string_pretty(&floor)? + "\n").as_bytes())?;
    println!(
        "\n{} {} (N = {}, from {} and {})",
        "wrote".dimmed(),
        out.display(),
        a.repeat,
        path_a.display(),
        path_b.display()
    );
    println!("  commit it beside the baselines; `hexa eval compare` reads it for {model}");
    Ok(())
}

/// The picked scenarios a baseline did not run at least twice on each side:
/// one short on either side, one only one side reached, and one neither did.
/// A floor written from such a run would claim N runs it never made (§4).
fn short_of_two(c: &es::Comparison, picked: &[(String, PathBuf)]) -> Vec<String> {
    picked
        .iter()
        .map(|(name, _)| name)
        .filter(|name| !c.rows.iter().any(|r| &r.scenario == *name && r.runs_a >= 2 && r.runs_b >= 2))
        .cloned()
        .collect()
}

/// The floor to write after a baseline run (§4): what this run measured,
/// laid over the committed floor. A run of a subset (`--scenario`), or one
/// where a measure such as turns had too few runs report it, must not delete
/// or zero the bands it did not measure. Per scenario and measure, only a delta with an interval replaces
/// the stored band; an `insufficient` one keeps it, and a scenario with no
/// stored band and nothing measured stays absent, so `compare` falls back to
/// the overall band instead of judging it against 0. The overall bands are
/// replaced only by a run that measured every stored scenario in full.
fn merge_floor(prior: Option<NoiseFloor>, c: &es::Comparison, fresh: NoiseFloor) -> NoiseFloor {
    fn lay(fresh: es::Bands, prior: Option<es::Bands>, p: Option<&es::Paired>) -> Option<es::Bands> {
        let mut out = prior.unwrap_or_default();
        let mut any = prior.is_some();
        for m in Measure::ALL {
            let measured =
                p.and_then(|p| p.deltas.get(&m)).is_some_and(|d| d.verdict != Verdict::Insufficient);
            if measured {
                any = true;
                let v = fresh.of(m);
                match m {
                    Measure::PassRate => out.pass_rate = v,
                    Measure::Process => out.process = v,
                    Measure::Turns => out.turns = v,
                    Measure::Cost => out.cost = v,
                }
            }
        }
        any.then_some(out)
    }
    let Some(prior) = prior else {
        let mut scenarios = std::collections::BTreeMap::new();
        for p in &c.rows {
            if let Some(b) = lay(fresh.scenarios.get(&p.scenario).copied().unwrap_or_default(), None, Some(p)) {
                scenarios.insert(p.scenario.clone(), b);
            }
        }
        return NoiseFloor { scenarios, ..fresh };
    };
    let mut scenarios = prior.scenarios.clone();
    for p in &c.rows {
        let f = fresh.scenarios.get(&p.scenario).copied().unwrap_or_default();
        if let Some(b) = lay(f, prior.scenarios.get(&p.scenario).copied(), Some(p)) {
            scenarios.insert(p.scenario.clone(), b);
        }
    }
    let full = |p: &es::Paired| p.deltas.values().all(|d| d.verdict != Verdict::Insufficient);
    let covered = c.rows.iter().all(full)
        && prior.scenarios.keys().all(|k| c.rows.iter().any(|p| &p.scenario == k));
    let overall = if covered {
        lay(fresh.overall, Some(prior.overall), c.overall.as_ref()).unwrap_or(prior.overall)
    } else {
        prior.overall
    };
    NoiseFloor { overall, scenarios, ..fresh }
}

#[cfg(test)]
mod tests {
    use super::{
        aggregate, budget_reserve, budget_settle, charged_cost, claim_stem, create_output, dir_of, merge_floor, pick,
        previous_of, result_files, row_measured, scenario_runs, score_run, short_of_two, wait_or_kill_group, write_replacing,
        BudgetFiles, Outcome, Row, RunFile,
    };
    use std::os::unix::process::CommandExt;
    use std::path::PathBuf;
    use std::time::Duration;

    #[test]
    fn two_scenarios_with_the_same_folder_name_are_refused_before_either_runs() {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["a/fix-bug", "b/fix-bug", "b/other"] {
            let d = dir.path().join(sub);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("scenario.toml"), "").unwrap();
        }
        let p = |s: &str| dir.path().join(s).to_string_lossy().into_owned();
        let err = pick(dir.path(), &[p("a/fix-bug"), p("b/fix-bug")])
            .expect_err("two picks named fix-bug would share fix-bug.jsonl");
        assert!(err.to_string().contains("\"fix-bug\""), "{err}");
        // The same scenario named twice writes one transcript twice, too.
        assert!(pick(dir.path(), &[p("b/other"), p("b/other")]).is_err());
        // By bare name, as `--scenario other --scenario other`, too.
        assert!(pick(&dir.path().join("b"), &["other".into(), "other".into()]).is_err());
        // Distinct names still run.
        let ok = pick(dir.path(), &[p("a/fix-bug"), p("b/other")]).unwrap();
        assert_eq!(ok.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["fix-bug", "other"]);
    }

    #[test]
    fn a_second_run_with_the_same_tag_never_overwrites_the_first_runs_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let t = dir.path().join("foo.jsonl");
        std::io::Write::write_all(&mut create_output(&t).unwrap(), b"first run, paid for\n").unwrap();
        let err = create_output(&t).expect_err("a second foo.jsonl would truncate the first");
        assert!(err.to_string().contains("refusing to overwrite"), "{err}");
        assert_eq!(std::fs::read_to_string(&t).unwrap(), "first run, paid for\n");
    }

    #[test]
    fn a_wall_clock_kill_stops_what_claude_started_too() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        // A leader whose background child keeps writing, as a Bash tool call would.
        let script = format!("(while :; do echo x >> '{}'; sleep 0.05; done) & wait", log.display());
        let mut child = std::process::Command::new("sh")
            .args(["-c", &script])
            .process_group(0)
            .spawn()
            .unwrap();
        let killed = wait_or_kill_group(&mut child, Duration::from_millis(300), Duration::from_millis(20)).unwrap();
        assert!(killed);
        std::thread::sleep(Duration::from_millis(200));
        let before = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
        std::thread::sleep(Duration::from_millis(400));
        let after = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
        assert_eq!(before, after, "a child of the killed process is still writing");
    }

    #[test]
    fn a_normal_exit_leaves_no_background_child_writing() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let script = format!("(while :; do echo x >> '{}'; sleep 0.05; done) & sleep 0.2", log.display());
        let mut child = std::process::Command::new("sh")
            .args(["-c", &script])
            .process_group(0)
            .spawn()
            .unwrap();
        let killed = wait_or_kill_group(&mut child, Duration::from_secs(30), Duration::from_millis(20)).unwrap();
        assert!(!killed);
        std::thread::sleep(Duration::from_millis(200));
        let before = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
        std::thread::sleep(Duration::from_millis(400));
        let after = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
        assert_eq!(before, after, "a background child of the exited process is still writing");
    }

    #[test]
    fn a_failed_wait_still_kills_the_whole_group() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let script = format!("(while :; do echo x >> '{}'; sleep 0.05; done) & sleep 0.1", log.display());
        let mut child = std::process::Command::new("sh")
            .args(["-c", &script])
            .process_group(0)
            .spawn()
            .unwrap();
        // Reap the leader behind std's back, so try_wait fails with ECHILD.
        let pid = child.id() as libc::pid_t;
        // SAFETY: waitpid on a child this test spawned.
        assert_eq!(unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) }, pid);
        assert!(wait_or_kill_group(&mut child, Duration::from_secs(30), Duration::from_millis(20)).is_err());
        std::thread::sleep(Duration::from_millis(200));
        let before = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
        std::thread::sleep(Duration::from_millis(400));
        let after = std::fs::metadata(&log).map(|m| m.len()).unwrap_or(0);
        assert_eq!(before, after, "a failed wait left the run's process group running");
    }

    fn budget_files(dir: &std::path::Path) -> BudgetFiles {
        BudgetFiles {
            log: dir.join("inference-log.jsonl"),
            claims: dir.join("eval-claims.jsonl"),
            lock: dir.join("eval-budget.lock"),
        }
    }

    /// Two eval processes share one daily budget (ADR-2611291345 §8): a run
    /// another process has started, and not yet settled, counts against it,
    /// and what a run spent is in the shared log, not only in its own process.
    #[test]
    fn concurrent_eval_runs_cannot_both_pass_the_daily_budget() {
        let dir = tempfile::tempdir().unwrap();
        let files = budget_files(dir.path());
        // Process A claims a $6 run against a $10 budget.
        let a = budget_reserve(&files, Some(10.0), 6.0).expect("the first run fits the budget");
        // Process B, while A's run is in flight, must not start a $6 run.
        let b = budget_reserve(&files, Some(10.0), 6.0);
        assert!(b.is_err(), "two in-flight $6 runs passed a $10 budget");
        // A settles at $5: the spend is in the shared log, and the claim is gone.
        budget_settle(&files, a, 5.0, "m").unwrap();
        let log = std::fs::read_to_string(&files.log).unwrap();
        assert!(
            log.contains("\"cost_usd\":5.0"),
            "settled spend missing from the shared log: {log}"
        );
        assert!(
            budget_reserve(&files, Some(10.0), 6.0).is_err(),
            "$5 logged + $6 passed a $10 budget"
        );
        let c = budget_reserve(&files, Some(10.0), 5.0).expect("$5 logged + $5 fits a $10 budget");
        budget_settle(&files, c, 0.0, "m").unwrap();
        assert_eq!(
            std::fs::read_to_string(&files.claims).unwrap(),
            "",
            "a settled claim was left behind"
        );
    }

    /// A claim whose process has gone (killed before it settled) no longer holds budget.
    #[test]
    fn a_claim_from_a_dead_process_does_not_hold_the_budget() {
        let dir = tempfile::tempdir().unwrap();
        let files = budget_files(dir.path());
        std::fs::write(
            &files.claims,
            "{\"id\":\"x\",\"pid\":999999999,\"cost_usd\":9.0}\n",
        )
        .unwrap();
        assert!(budget_reserve(&files, Some(10.0), 6.0).is_ok());
    }


    #[test]
    fn a_run_with_unknown_cost_after_claude_started_is_charged_its_budget() {
        // Killed at the wall clock, no result record, or an error after the spawn.
        assert_eq!(charged_cost(None, true, 2.5), 2.5);
        // A known cost is charged as reported.
        assert_eq!(charged_cost(Some(0.4), true, 2.5), 0.4);
        // A run that failed before claude started spent nothing.
        assert_eq!(charged_cost(None, false, 2.5), 0.0);
    }

    /// The result file is replaced, never rewritten in place: a reader (or a
    /// kill) mid-write must see the old contents or the new, not a truncated
    /// file. A hard link to the old file is the witness — an in-place
    /// `fs::write` truncates the shared inode, so the link would change too.
    #[test]
    fn the_result_file_is_replaced_not_truncated_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let result = dir.path().join("2026-11-29-run.json");
        std::fs::write(&result, "{\"rows\":[1]}").unwrap();
        let witness = dir.path().join("witness");
        std::fs::hard_link(&result, &witness).unwrap();

        write_replacing(&result, b"{\"rows\":[1,2]}").unwrap();

        assert_eq!(std::fs::read_to_string(&result).unwrap(), "{\"rows\":[1,2]}");
        assert_eq!(
            std::fs::read_to_string(&witness).unwrap(),
            "{\"rows\":[1]}",
            "the old file was truncated and rewritten in place, so a kill mid-write loses every row"
        );
        // No temp file is left behind, and none is ever taken for a result.
        let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left.len(), 2, "left behind: {left:?}");
        assert_eq!(result_files(dir.path()), vec![result]);
    }

    /// `hexa eval report <file>` with no `--against` compares with the run
    /// before it. A bare file name has `parent() == Some("")`, which was
    /// listed as-is (`read_dir("")` fails, read as no results), and the match
    /// was by exact path, so a file named in another form than `read_dir`
    /// returns found no predecessor either. Both printed no comparison and no
    /// error.
    #[test]
    fn a_bare_file_name_is_listed_in_the_current_directory() {
        use std::path::Path;
        // The bare name end to end is `tests/eval_report_bare_name.rs`.
        assert_eq!(dir_of(Path::new("20261129T000000Z-1-m.json")), Path::new("."));
        let dir = tempfile::tempdir().unwrap();
        let body = |m: &str| format!(r#"{{"schema":1,"model":"{m}","hexa":"h","started":"s","rows":[]}}"#);
        std::fs::write(dir.path().join("20261128T000000Z-1-m.json"), body("old")).unwrap();
        std::fs::write(dir.path().join("20261129T000000Z-1-m.json"), body("new")).unwrap();
        let current = dir.path().join("20261129T000000Z-1-m.json");
        let (p, f) = previous_of(&current).expect("the run before it");
        assert_eq!(p.file_name().unwrap(), "20261128T000000Z-1-m.json");
        assert_eq!(f.model, "old");
        // The first run has no predecessor.
        assert!(previous_of(&dir.path().join("20261128T000000Z-1-m.json")).is_none());
    }

    /// A baseline of a subset, or one the budget stopped partway, lays its
    /// bands over the committed floor: scenarios it did not run keep their
    /// bands, one it ran too few times is not zeroed, and the overall band of
    /// the whole set is not replaced by a subset's.
    #[test]
    fn a_partial_baseline_keeps_the_committed_bands_it_did_not_measure() {
        use hexa_core::ports::eval_stats::{self as es, Bands, NoiseFloor};
        let run = |o: bool, p: f64, t: u32, c: f64| es::Run {
            outcome: Some(o),
            process: p,
            bypasses: 0,
            refusals: 0,
            turns: Some(t),
            cost_usd: Some(c),
        };
        let side = |s1: Vec<es::Run>, s2: Vec<es::Run>| {
            vec![
                es::ScenarioRuns { scenario: "s1".into(), runs: s1 },
                es::ScenarioRuns { scenario: "s2".into(), runs: s2 },
            ]
        };
        let a = side(vec![run(true, 0.2, 3, 1.0), run(false, 0.9, 7, 2.0)], vec![run(true, 0.5, 4, 1.0)]);
        let b = side(vec![run(false, 0.4, 5, 1.5), run(true, 0.7, 4, 3.0)], vec![run(true, 0.6, 5, 1.0)]);
        let c = es::compare(&a, &b, None, 500, 7);
        let fresh = es::noise_floor(&c, "bin", "m", 2, "2026-11-29");
        let kept = Bands { pass_rate: 0.5, process: 0.5, turns: 0.5, cost: 0.5 };
        let committed = NoiseFloor {
            binary: "old".into(),
            model: "m".into(),
            n: 3,
            date: "2026-11-01".into(),
            overall: kept,
            scenarios: [("s1", kept), ("s2", kept), ("s3", kept)].into_iter().map(|(k, v)| (k.into(), v)).collect(),
        };

        let merged = merge_floor(Some(committed), &c, fresh.clone());
        assert_eq!(merged.scenarios.get("s3"), Some(&kept), "an unrun scenario's band was deleted: {merged:?}");
        assert_eq!(merged.scenarios["s2"], kept, "a scenario with 1 run a side was zeroed: {merged:?}");
        assert_eq!(merged.scenarios["s1"], fresh.scenarios["s1"], "a measured band was not updated");
        assert_eq!(merged.overall, kept, "a partial run replaced the overall band: {merged:?}");

        // With nothing committed, a scenario that measured nothing is absent, not 0.
        let first = merge_floor(None, &c, fresh.clone());
        assert!(!first.scenarios.contains_key("s2"), "{first:?}");
        assert_eq!(first.scenarios["s1"], fresh.scenarios["s1"]);
    }

    /// A baseline the budget stopped partway writes no floor: every picked
    /// scenario needs 2 runs a side, not just one of them.
    #[test]
    fn a_baseline_stopped_short_on_any_scenario_writes_no_floor() {
        use hexa_core::ports::eval_stats as es;
        let run = || es::Run {
            outcome: Some(true),
            process: 0.5,
            bypasses: 0,
            refusals: 0,
            turns: Some(3),
            cost_usd: Some(1.0),
        };
        let sr = |s: &str, n: usize| es::ScenarioRuns { scenario: s.into(), runs: (0..n).map(|_| run()).collect() };
        let picked: Vec<(String, PathBuf)> =
            ["s1", "s2", "s3", "s4"].iter().map(|s| (s.to_string(), PathBuf::from(s))).collect();
        // s1 full; s2 stopped after 1 run on b; s3 never reached on b; s4 never reached.
        let a = vec![sr("s1", 2), sr("s2", 2), sr("s3", 2)];
        let b = vec![sr("s1", 2), sr("s2", 1)];
        let c = es::compare(&a, &b, None, 200, 7);
        assert_eq!(short_of_two(&c, &picked), vec!["s2", "s3", "s4"]);
        // Every scenario run twice a side: nothing short.
        let full = vec![sr("s1", 2), sr("s2", 2), sr("s3", 2), sr("s4", 3)];
        let c = es::compare(&full, &full, None, 200, 7);
        assert!(short_of_two(&c, &picked).is_empty());
    }

    #[test]
    fn two_runs_started_in_the_same_instant_on_one_model_never_share_an_output_name() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join(".hexa/evals");
        let started = chrono::Utc::now();
        let (a, ta) = claim_stem(&out, started, "default", "").unwrap();
        let (b, tb) = claim_stem(&out, started, "default", "").unwrap();
        assert_ne!(a, b, "two runs got one result file");
        assert_ne!(ta, tb, "two runs got one transcript directory");
        assert!(ta.is_dir() && tb.is_dir());
        assert_eq!(ta, out.join(&a));
        // A result file left without its directory still holds the name.
        std::fs::remove_dir(&tb).unwrap();
        std::fs::write(out.join(format!("{b}.json")), "{}").unwrap();
        let (c, _) = claim_stem(&out, started, "default", "").unwrap();
        assert!(c != a && c != b);
    }

    fn scenario() -> hexa_exec::usage_eval::Scenario {
        hexa_exec::usage_eval::parse_scenario(
            "prompt = \"fix it\"\noutcome = \"true\"\n[[expect_verbs]]\npattern = \"hexa do run\"\n",
        )
        .unwrap()
    }

    const BASH: &str = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"hexa do run 'fix' --file src/a.rs --evidence 'cargo test'"}}]}}"#;

    #[test]
    fn a_wall_clock_kill_mid_line_keeps_what_the_transcript_measured() {
        // SIGKILL stopped claude partway through its next stream-json line.
        let text = format!("{BASH}\n{{\"type\":\"assistant\",\"message\":{{\"cont");
        let (sc, error) = score_run(&scenario(), &text, Ok(false), true, "t").unwrap();
        assert_eq!(sc.stop.as_deref(), Some("killed: wall clock"));
        assert!(error.unwrap().starts_with("killed after"));
        assert!((sc.process - 1.0).abs() < 1e-9, "the verb run before the kill counts: {}", sc.process);
        assert_eq!(sc.outcome, Some(false));
    }

    #[test]
    fn a_torn_only_line_scores_an_empty_transcript() {
        let (sc, error) = score_run(&scenario(), "{\"type\":\"sys", Ok(false), true, "t").unwrap();
        assert_eq!(sc.stop.as_deref(), Some("killed: wall clock"));
        assert!(error.is_some());
    }

    #[test]
    fn a_bad_line_in_the_middle_still_fails_the_transcript() {
        let text = format!("not json\n{BASH}\n");
        assert!(score_run(&scenario(), &text, Ok(true), false, "t").is_err());
    }

    #[test]
    fn an_outcome_check_that_cannot_run_keeps_the_cost_and_transcript() {
        let text = format!("{BASH}\n{{\"type\":\"result\",\"subtype\":\"success\",\"num_turns\":3,\"total_cost_usd\":1.25}}\n");
        let (sc, error) = score_run(&scenario(), &text, Err("sh: spawn failed".into()), false, "t").unwrap();
        assert_eq!(sc.cost_usd, Some(1.25));
        assert_eq!(sc.outcome, None);
        assert!(error.unwrap().contains("spawn failed"));
    }

    #[test]
    fn a_run_with_no_result_record_is_unknown_not_a_failure() {
        // claude never started: an empty transcript, no kill, and an outcome
        // check that ran against an untouched repository.
        let (sc, error) = score_run(&scenario(), "", Ok(false), false, "t").unwrap();
        assert_eq!(sc.outcome, None, "a run that never reached a result says nothing about the outcome");
        assert!(error.unwrap().contains("no result record"));
        // A run that reached its result keeps the outcome the check gave.
        let text = format!("{BASH}\n{{\"type\":\"result\",\"subtype\":\"success\",\"num_turns\":3,\"total_cost_usd\":1.25}}\n");
        let (sc, _) = score_run(&scenario(), &text, Ok(false), false, "t").unwrap();
        assert_eq!(sc.outcome, Some(false));
    }

    fn run(outcome: Option<bool>, process: f64, stop: Option<&str>) -> Row {
        let error = match stop {
            None => Some("the transcript has no result record; see t.stderr".to_string()),
            Some("error") => Some("setup failed".to_string()),
            Some(_) => None,
        };
        Row {
            scenario: String::new(),
            outcome: outcome.map(Outcome::Pass),
            process,
            bypasses: 0,
            refusals: 0,
            turns: None,
            cost_usd: None,
            stop: stop.map(str::to_string),
            expected: vec![],
            bypass_calls: vec![],
            transcript: None,
            error,
            ..Default::default()
        }
    }

    #[test]
    fn a_repeated_scenario_counts_only_the_runs_that_reached_a_result() {
        let row = aggregate(
            "s",
            vec![
                run(Some(true), 0.5, Some("success")),
                // Written before the rule: no result record, outcome false, process 1.0.
                run(Some(false), 1.0, None),
                // Failed before claude started.
                run(None, 0.0, Some("error")),
                run(Some(false), 0.25, Some("killed: wall clock")),
            ],
        );
        assert_eq!(row.outcome, Some(Outcome::Rate(0.5)), "one pass of the two known runs");
        assert!((row.process - 0.375).abs() < 1e-9, "process over the two runs that reached a result: {}", row.process);
        assert_eq!(row.runs.len(), 4, "every run is kept");

        let none = aggregate("s", vec![run(Some(false), 1.0, None), run(None, 0.0, Some("error"))]);
        assert_eq!(none.outcome, None, "no known run is no pass rate, not a pass rate of 0");
        assert_eq!(none.process, 0.0);
        assert!(row_measured(&row) && !row_measured(&none), "a report's totals count only scenarios that measured something");
    }

    #[test]
    fn runs_that_reached_no_result_are_left_out_of_a_comparison() {
        let mut repeated = run(Some(true), 0.5, Some("success"));
        repeated.scenario = "kept".into();
        repeated.runs = vec![run(Some(true), 0.5, Some("success")), run(Some(false), 1.0, None)];
        let mut never = run(Some(false), 1.0, None);
        never.scenario = "never-started".into();
        let file = RunFile { schema: 2, model: "m".into(), hexa: "h".into(), started: "t".into(), arm: None, workflow: None, stopped: None, rows: vec![repeated, never] };
        let runs = scenario_runs(&file);
        assert_eq!(runs.len(), 1, "a scenario with no run that reached a result is not compared");
        assert_eq!(runs[0].scenario, "kept");
        assert_eq!(runs[0].runs.len(), 1);

        // A file of nothing but such runs has nothing to compare.
        let mut only = file.clone();
        only.rows.remove(0);
        assert!(scenario_runs(&only).is_empty());
    }
}
