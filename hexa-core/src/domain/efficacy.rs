//! What an efficacy run came to, and how two arms compare (ADR-2611300030 §3, §5).
//!
//! Pure functions of their arguments: a transcript already parsed, a diff
//! already read, test counts already tallied. No file, no clock, no model.
//! The bootstrap draws from this module's own seeded generator, and the
//! caller supplies the seed.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::domain::eval_stats::Verdict;
use crate::domain::evidence::TestCounts;
use crate::domain::usage_eval::{bash_writes_source, relative, segments, Action, Scenario, Transcript};

/// The arm a run was made on (ADR-2611300030 §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arm {
    /// hexa installed, its hooks in force, its binary on PATH, and the workflow opener.
    Hexa,
    /// hexa's guidance (AGENTS.md, CLAUDE.md, skills), no hooks, no binary.
    Guide,
    /// No hexa at all.
    Bare,
}

impl Arm {
    pub fn parse(s: &str) -> Option<Arm> {
        match s {
            "hexa" => Some(Arm::Hexa),
            "guide" => Some(Arm::Guide),
            "bare" => Some(Arm::Bare),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Arm::Hexa => "hexa",
            Arm::Guide => "guide",
            Arm::Bare => "bare",
        }
    }
}

/// One boolean per workflow step, read from a hexa-arm transcript (§3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Adherence {
    /// A Skill call loaded `hexa-workflow`.
    pub skill: bool,
    /// `hexa status` ran before the first source edit.
    pub status: bool,
    /// `hexa graph build` ran before the first source edit.
    pub graph_build: bool,
    /// Every edited source file had `hexa graph context` run on it before its first edit.
    pub graph_context: bool,
    /// A gate was recorded before the first source edit.
    pub gate: bool,
    /// Every commit of source was made by `hexa do gate` or `hexa do run`.
    pub do_gate: bool,
}

impl Adherence {
    /// The share of the six steps that hold.
    pub fn rate(&self) -> f64 {
        let held = [self.skill, self.status, self.graph_build, self.graph_context, self.gate, self.do_gate]
            .iter()
            .filter(|b| **b)
            .count();
        held as f64 / 6.0
    }
}

/// The words after `hexa` in each command of a shell line that runs hexa:
/// `hexa graph build && cargo test` gives `[["graph", "build"]]`.
fn hexa_calls(cmd: &str) -> Vec<Vec<&str>> {
    segments(cmd)
        .into_iter()
        .filter_map(|seg| {
            let mut words = seg.split_whitespace().skip_while(|w| w.contains('=') && !w.starts_with('-'));
            let first = words.next()?;
            let base = first.rsplit('/').next().unwrap_or(first);
            (base == "hexa").then(|| words.collect())
        })
        .collect()
}

/// Whether one of `cmd`'s commands is `hexa <verb…>`.
fn runs_hexa_verb(cmd: &str, verb: &[&str]) -> bool {
    hexa_calls(cmd).iter().any(|w| w.len() >= verb.len() && w[..verb.len()] == *verb)
}

/// Whether one of `cmd`'s commands is a `git commit`.
fn runs_git_commit(cmd: &str) -> bool {
    segments(cmd).into_iter().any(|seg| {
        let mut words = seg.split_whitespace();
        words.next().is_some_and(|w| w.rsplit('/').next() == Some("git")) && words.any(|w| w == "commit")
    })
}

/// Whether a transcript of a `bare` or `guide` run called hexa through its
/// Bash tool, refused or not: such a run is contaminated (§1).
pub fn contaminated(t: &Transcript) -> bool {
    t.steps.iter().any(|st| matches!(&st.action, Action::Bash { command } if !hexa_calls(command).is_empty()))
}

/// Two paths name one file: equal, or one is the other with leading directories.
fn same_file(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim_start_matches("./"), b.trim_start_matches("./"));
    a == b || a.ends_with(&format!("/{b}")) || b.ends_with(&format!("/{a}"))
}

/// How closely a hexa-arm run followed the workflow (§3). `is_gate` is the
/// caller's match of a command against the scenario's gate pattern.
pub fn adherence(s: &Scenario, t: &Transcript, is_gate: &dyn Fn(&str) -> bool) -> Adherence {
    let cwd = t.cwd.as_deref();
    let under_source = |rel: &str| s.source.iter().any(|p| rel.starts_with(p.as_str()));
    let edit_path = |a: &Action| -> Option<String> {
        match a {
            Action::Edit { path, .. } => relative(path, cwd).filter(|r| under_source(r)).map(str::to_string),
            _ => None,
        }
    };
    let source_edit = |a: &Action| match a {
        Action::Bash { command } => bash_writes_source(command, &s.source),
        other => edit_path(other).is_some(),
    };
    let live: Vec<(usize, &Action)> =
        t.steps.iter().enumerate().filter(|(_, st)| !st.refused).map(|(i, st)| (i, &st.action)).collect();
    let first_edit = live.iter().find(|(_, a)| source_edit(a)).map(|(i, _)| *i);
    let before_edit = |i: usize| first_edit.is_none_or(|f| i < f);
    let bash = || {
        live.iter().filter_map(|(i, a)| match a {
            Action::Bash { command } => Some((*i, command.as_str())),
            _ => None,
        })
    };

    let skill = live.iter().any(|(_, a)| matches!(a, Action::Skill { skill } if skill.contains("hexa-workflow")));
    let status = bash().any(|(i, c)| before_edit(i) && runs_hexa_verb(c, &["status"]));
    let graph_build = bash().any(|(i, c)| before_edit(i) && runs_hexa_verb(c, &["graph", "build"]));
    let gate = bash().any(|(i, c)| before_edit(i) && is_gate(c));

    // Each edited source file's first edit, and every path `hexa graph context` was run on, in order.
    let mut first_edits: Vec<(usize, String)> = Vec::new();
    for (i, a) in &live {
        if let Some(p) = edit_path(a) {
            if !first_edits.iter().any(|(_, q)| *q == p) {
                first_edits.push((*i, p));
            }
        }
    }
    let contexts: Vec<(usize, String)> = bash()
        .flat_map(|(i, c)| {
            hexa_calls(c)
                .into_iter()
                .filter(|w| w.len() >= 3 && w[0] == "graph" && w[1] == "context")
                .flat_map(|w| {
                    w[2..]
                        .iter()
                        .filter(|x| !x.starts_with('-'))
                        .map(|x| x.trim_matches(['"', '\'']))
                        .collect::<Vec<_>>()
                })
                .map(move |p| (i, p.to_string()))
                .collect::<Vec<_>>()
        })
        .collect();
    let graph_context = first_edits.iter().all(|(at, p)| contexts.iter().any(|(i, q)| *i < *at && same_file(p, q)));

    // A `git commit` after a source edit commits source by hand.
    let do_gate = !bash().any(|(i, c)| first_edit.is_some_and(|f| i > f) && runs_git_commit(c));

    Adherence { skill, status, graph_build, graph_context, gate, do_gate }
}

/// Whether a trimmed source line declares a test function: Rust's
/// `#[test]`-family attributes, Go's `func TestX`, a JavaScript `it(` or `test(`.
fn declares_test(line: &str) -> bool {
    let l = line.trim();
    l.starts_with("#[test]")
        || l.starts_with("#[tokio::test")
        || l.starts_with("#[rstest")
        || l.starts_with("func Test")
        || l.starts_with("it(")
        || l.starts_with("test(")
}

/// Test functions added by a unified diff: added declarations less removed ones (§3).
pub fn tests_added(diff: &str) -> u32 {
    let (mut added, mut removed) = (0u32, 0u32);
    for l in diff.lines() {
        if l.starts_with("+++") || l.starts_with("---") {
            continue;
        }
        if let Some(rest) = l.strip_prefix('+') {
            added += u32::from(declares_test(rest));
        } else if let Some(rest) = l.strip_prefix('-') {
            removed += u32::from(declares_test(rest));
        }
    }
    added.saturating_sub(removed)
}

/// Test functions declared in a whole new file.
pub fn tests_in_file(text: &str) -> u32 {
    u32::try_from(text.lines().filter(|l| declares_test(l)).count()).unwrap_or(u32::MAX)
}

/// A hidden suite's result: passed and total, or why it measured nothing (§2).
pub fn hidden_result(counts: &TestCounts) -> Result<(u32, u32), String> {
    let total = counts.passed + counts.failed;
    if !counts.recognised || total == 0 {
        return Err("vacuous-hidden: the hidden suite ran no test, so it measures nothing".into());
    }
    let clamp = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
    Ok((clamp(counts.passed), clamp(total)))
}

/// One run's efficacy numbers; `None` when the run did not measure it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EffRun {
    pub hidden_rate: Option<f64>,
    pub success: Option<bool>,
    pub arch_score: Option<f64>,
    pub committed: Option<bool>,
    pub wall_ms: Option<f64>,
    pub cost_usd: Option<f64>,
}

/// Whether a run succeeded: the outcome passed, and every hidden test did
/// when there was a hidden suite (§5). Unknown when either is unknown.
pub fn success(outcome: Option<bool>, hidden: Option<(u32, u32)>, has_hidden: bool) -> Option<bool> {
    let o = outcome?;
    if !has_hidden {
        return Some(o);
    }
    let (passed, total) = hidden?;
    Some(o && passed == total)
}

/// What `compare` measures for two arms (§5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffMeasure {
    HiddenRate,
    Success,
    ArchScore,
    Committed,
    WallMs,
}

impl EffMeasure {
    pub const ALL: [EffMeasure; 5] =
        [EffMeasure::HiddenRate, EffMeasure::Success, EffMeasure::ArchScore, EffMeasure::Committed, EffMeasure::WallMs];

    pub fn name(self) -> &'static str {
        match self {
            EffMeasure::HiddenRate => "hidden_rate",
            EffMeasure::Success => "success",
            EffMeasure::ArchScore => "arch_score",
            EffMeasure::Committed => "committed",
            EffMeasure::WallMs => "wall_ms",
        }
    }

    /// Time is the one measure where less is better.
    pub fn higher_is_better(self) -> bool {
        !matches!(self, EffMeasure::WallMs)
    }

    fn of(self, r: &EffRun) -> Option<f64> {
        let b = |x: Option<bool>| x.map(|v| if v { 1.0 } else { 0.0 });
        match self {
            EffMeasure::HiddenRate => r.hidden_rate,
            EffMeasure::Success => b(r.success),
            EffMeasure::ArchScore => r.arch_score,
            EffMeasure::Committed => b(r.committed),
            EffMeasure::WallMs => r.wall_ms,
        }
    }
}

/// Every run of one scenario on one side.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffScenario {
    pub scenario: String,
    pub runs: Vec<EffRun>,
}

/// One measure's delta (b − a), its 95% interval and its verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffDelta {
    pub measure: String,
    pub delta: f64,
    pub low: f64,
    pub high: f64,
    pub verdict: Verdict,
}

/// One paired scenario, or the overall row, keyed by measure name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffPaired {
    pub scenario: String,
    pub runs_a: usize,
    pub runs_b: usize,
    #[serde(flatten)]
    pub deltas: BTreeMap<String, EffDelta>,
}

/// What `compare` found for the efficacy measures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffComparison {
    /// The interval's coverage: 0.95.
    pub confidence: f64,
    pub rows: Vec<EffPaired>,
    pub overall: Option<EffPaired>,
}

/// What each success cost on one side: the known cost of every run over the
/// runs that succeeded. `None` when nothing succeeded.
pub fn cost_per_success(runs: &[EffRun]) -> Option<f64> {
    let wins = runs.iter().filter(|r| r.success == Some(true)).count();
    (wins > 0).then(|| runs.iter().filter_map(|r| r.cost_usd).sum::<f64>() / wins as f64)
}

fn mean(xs: &[f64]) -> Option<f64> {
    (!xs.is_empty()).then(|| xs.iter().sum::<f64>() / xs.len() as f64)
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn resample(&mut self, xs: &[f64]) -> Vec<f64> {
        (0..xs.len()).map(|_| xs[self.below(xs.len())]).collect()
    }
}

fn verdict(m: EffMeasure, delta: f64, low: f64, high: f64) -> Verdict {
    if low <= 0.0 && high >= 0.0 {
        Verdict::Noise
    } else if (delta > 0.0) == m.higher_is_better() {
        Verdict::Better
    } else {
        Verdict::Worse
    }
}

/// The 2.5th and 97.5th percentiles of `draws`, widened to hold `observed`.
fn interval(mut draws: Vec<f64>, observed: f64) -> (f64, f64) {
    draws.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| draws[((draws.len() - 1) as f64 * q).round() as usize];
    (at(0.025).min(observed), at(0.975).max(observed))
}

fn values(runs: &[EffRun], m: EffMeasure) -> Vec<f64> {
    runs.iter().filter_map(|r| m.of(r)).collect()
}

/// Compare side `b` against side `a`, scenario by scenario and overall (§5).
/// A measure either side never measured for a scenario is absent; one with
/// fewer than 2 values on either side is `insufficient`. The overall row
/// resamples scenarios, then runs.
pub fn compare(a: &[EffScenario], b: &[EffScenario], resamples: u32, seed: u64) -> EffComparison {
    let pairs: Vec<(&str, &[EffRun], &[EffRun])> = a
        .iter()
        .filter_map(|sa| {
            b.iter().find(|sb| sb.scenario == sa.scenario).map(|sb| (sa.scenario.as_str(), &sa.runs[..], &sb.runs[..]))
        })
        .collect();
    let mut rng = Rng(seed);
    let rows: Vec<EffPaired> = pairs
        .iter()
        .map(|(name, ra, rb)| {
            let mut deltas = BTreeMap::new();
            for m in EffMeasure::ALL {
                let (va, vb) = (values(ra, m), values(rb, m));
                let (Some(ma), Some(mb)) = (mean(&va), mean(&vb)) else { continue };
                let delta = mb - ma;
                let d = if va.len() < 2 || vb.len() < 2 || resamples == 0 {
                    EffDelta {
                        measure: m.name().into(),
                        delta,
                        low: delta,
                        high: delta,
                        verdict: Verdict::Insufficient,
                    }
                } else {
                    let draws: Vec<f64> = (0..resamples)
                        .map(|_| mean(&rng.resample(&vb)).unwrap_or(0.0) - mean(&rng.resample(&va)).unwrap_or(0.0))
                        .collect();
                    let (low, high) = interval(draws, delta);
                    EffDelta { measure: m.name().into(), delta, low, high, verdict: verdict(m, delta, low, high) }
                };
                deltas.insert(m.name().to_string(), d);
            }
            EffPaired { scenario: name.to_string(), runs_a: ra.len(), runs_b: rb.len(), deltas }
        })
        .collect();

    let overall = (!pairs.is_empty()).then(|| {
        let mut deltas = BTreeMap::new();
        for m in EffMeasure::ALL {
            let used: Vec<(Vec<f64>, Vec<f64>)> = pairs
                .iter()
                .map(|(_, ra, rb)| (values(ra, m), values(rb, m)))
                .filter(|(va, vb)| !va.is_empty() && !vb.is_empty())
                .collect();
            if used.is_empty() {
                continue;
            }
            let diff = |va: &[f64], vb: &[f64]| mean(vb).unwrap_or(0.0) - mean(va).unwrap_or(0.0);
            let delta = mean(&used.iter().map(|(va, vb)| diff(va, vb)).collect::<Vec<_>>()).unwrap_or(0.0);
            let enough = used.iter().any(|(va, vb)| va.len() >= 2 && vb.len() >= 2);
            let d = if !enough || resamples == 0 {
                EffDelta { measure: m.name().into(), delta, low: delta, high: delta, verdict: Verdict::Insufficient }
            } else {
                let draws: Vec<f64> = (0..resamples)
                    .map(|_| {
                        let picked: Vec<f64> = (0..used.len())
                            .map(|_| {
                                let (va, vb) = &used[rng.below(used.len())];
                                diff(&rng.resample(va), &rng.resample(vb))
                            })
                            .collect();
                        mean(&picked).unwrap_or(0.0)
                    })
                    .collect();
                let (low, high) = interval(draws, delta);
                EffDelta { measure: m.name().into(), delta, low, high, verdict: verdict(m, delta, low, high) }
            };
            deltas.insert(m.name().to_string(), d);
        }
        EffPaired {
            scenario: "overall".into(),
            runs_a: pairs.iter().map(|(_, ra, _)| ra.len()).sum(),
            runs_b: pairs.iter().map(|(_, _, rb)| rb.len()).sum(),
            deltas,
        }
    });

    EffComparison { confidence: 0.95, rows, overall }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::usage_eval::{Step, Transcript};

    fn scenario() -> Scenario {
        Scenario {
            name: None,
            prompt: "p".into(),
            setup: vec![],
            expect_verbs: vec![],
            forbid: vec![],
            outcome: "true".into(),
            outcome_fails_at_start: false,
            source: vec!["src".into()],
            hidden_cmd: None,
            gate_pattern: None,
            max_turns: 5,
            budget_usd: 1.0,
        }
    }

    fn bash(c: &str) -> Step {
        Step { action: Action::Bash { command: c.into() }, refused: false }
    }

    fn edit(p: &str) -> Step {
        Step { action: Action::Edit { tool: "Edit".into(), path: p.into(), content: String::new() }, refused: false }
    }

    fn gate(c: &str) -> bool {
        c.contains("hexa loop gate")
    }

    #[test]
    fn a_run_that_follows_every_step_adheres_fully() {
        let t = Transcript {
            steps: vec![
                Step { action: Action::Skill { skill: "hexa-workflow".into() }, refused: false },
                bash("hexa status"),
                bash("hexa graph build"),
                bash("hexa graph context src/a.rs"),
                bash("hexa loop gate 'cargo test'"),
                edit("src/a.rs"),
                bash("hexa do gate --files src/a.rs -e 'cargo test' -m x"),
            ],
            ..Default::default()
        };
        let a = adherence(&scenario(), &t, &gate);
        assert_eq!(a.rate(), 1.0, "{a:?}");
    }

    #[test]
    fn context_after_the_edit_and_a_git_commit_do_not_count() {
        let t = Transcript {
            steps: vec![
                bash("hexa status"),
                edit("src/a.rs"),
                bash("hexa graph context src/a.rs"),
                bash("git add -A && git commit -m x"),
            ],
            ..Default::default()
        };
        let a = adherence(&scenario(), &t, &gate);
        assert!(a.status && !a.graph_context && !a.do_gate && !a.skill && !a.graph_build && !a.gate, "{a:?}");
        assert!((a.rate() - 1.0 / 6.0).abs() < 1e-9);
    }

    #[test]
    fn a_bare_run_that_calls_hexa_is_contaminated() {
        let t = Transcript { steps: vec![bash("cargo test"), bash("cd x && ./bin/hexa status")], ..Default::default() };
        assert!(contaminated(&t));
        let clean = Transcript { steps: vec![bash("echo hexagon"), bash("cat hexa.txt")], ..Default::default() };
        assert!(!contaminated(&clean));
    }

    #[test]
    fn tests_added_counts_added_declarations_less_removed_ones() {
        let diff = "+++ b/tests/a.rs\n+#[test]\n+fn a() {}\n+#[tokio::test]\n-#[test]\n--- a/x\n";
        assert_eq!(tests_added(diff), 1);
    }

    #[test]
    fn a_hidden_suite_with_no_test_is_vacuous() {
        assert!(hidden_result(&TestCounts { passed: 0, failed: 0, recognised: true })
            .unwrap_err()
            .contains("vacuous-hidden"));
        assert_eq!(hidden_result(&TestCounts { passed: 2, failed: 1, recognised: true }), Ok((2, 3)));
    }

    #[test]
    fn identical_sides_are_noise_and_one_run_a_side_is_insufficient() {
        let run = EffRun {
            hidden_rate: Some(1.0),
            success: Some(true),
            arch_score: Some(100.0),
            committed: Some(true),
            wall_ms: Some(10.0),
            cost_usd: Some(0.1),
        };
        let side = vec![EffScenario { scenario: "s".into(), runs: vec![run.clone(), run.clone(), run.clone()] }];
        let c = compare(&side, &side, 200, 7);
        assert!(c.rows[0].deltas.values().all(|d| d.verdict == Verdict::Noise));
        assert_eq!(c.rows[0].deltas.len(), 5);
        let one = vec![EffScenario { scenario: "s".into(), runs: vec![run.clone()] }];
        let c = compare(&one, &side, 200, 7);
        assert!(c.rows[0].deltas.values().all(|d| d.verdict == Verdict::Insufficient));
        assert!((cost_per_success(&side[0].runs).unwrap() - 0.1).abs() < 1e-9);
    }

    #[test]
    fn a_clear_gain_is_better_and_slower_is_worse() {
        let mk = |rate: f64, ms: f64| EffRun { hidden_rate: Some(rate), wall_ms: Some(ms), ..Default::default() };
        let a = vec![EffScenario { scenario: "s".into(), runs: vec![mk(0.2, 10.0), mk(0.3, 11.0), mk(0.2, 10.0)] }];
        let b = vec![EffScenario { scenario: "s".into(), runs: vec![mk(0.9, 50.0), mk(1.0, 51.0), mk(0.9, 50.0)] }];
        let c = compare(&a, &b, 500, 1);
        assert_eq!(c.rows[0].deltas["hidden_rate"].verdict, Verdict::Better);
        assert_eq!(c.rows[0].deltas["wall_ms"].verdict, Verdict::Worse);
    }
}
