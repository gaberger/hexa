//! Whether a change made hexa better, worse, or moved nothing beyond noise
//! (ADR-2611291345 §3, §5, §7).
//!
//! `compare` pairs two sets of repeated eval runs by scenario and gives each
//! paired measure a delta (b − a), a 95% bootstrap interval and a verdict. It
//! is a pure function of its arguments: no file, no clock, no operating-system
//! randomness, no model. The bootstrap draws from the module's own seeded
//! generator, and the caller supplies the seed.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One run of one scenario: the numbers ADR-2611160910 §1 defines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub outcome: Option<bool>,
    pub process: f64,
    pub bypasses: u32,
    pub refusals: u32,
    pub turns: Option<u32>,
    pub cost_usd: Option<f64>,
}

/// Every run of one scenario in one result file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScenarioRuns {
    pub scenario: String,
    pub runs: Vec<Run>,
}

/// What a delta measures. For turns and cost, lower is better.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measure {
    PassRate,
    Process,
    Turns,
    Cost,
}

impl Measure {
    pub const ALL: [Measure; 4] = [Measure::PassRate, Measure::Process, Measure::Turns, Measure::Cost];
}

/// A band per measure: how far a measure moves when nothing changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Bands {
    pub pass_rate: f64,
    pub process: f64,
    pub turns: f64,
    pub cost: f64,
}

impl Bands {
    pub fn of(&self, m: Measure) -> f64 {
        match m {
            Measure::PassRate => self.pass_rate,
            Measure::Process => self.process,
            Measure::Turns => self.turns,
            Measure::Cost => self.cost,
        }
    }
}

/// A measured noise floor (§4): `evals/hexa-usage/baselines/noise-floor-<model>.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoiseFloor {
    pub binary: String,
    pub model: String,
    pub n: u32,
    pub date: String,
    pub overall: Bands,
    pub scenarios: BTreeMap<String, Bands>,
}

/// One delta's verdict (§5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Better,
    Worse,
    Noise,
    Insufficient,
}

/// One measure's delta (b − a), its 95% interval, the band it was judged
/// against, and the verdict.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    pub delta: f64,
    pub low: f64,
    pub high: f64,
    pub band: f64,
    pub verdict: Verdict,
}

/// One paired scenario, or the overall row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Paired {
    pub scenario: String,
    pub runs_a: usize,
    pub runs_b: usize,
    pub deltas: BTreeMap<Measure, Delta>,
}

/// What `compare` found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub rows: Vec<Paired>,
    pub overall: Option<Paired>,
    pub unpaired: Vec<String>,
    pub no_noise_floor: bool,
}

/// Compare `b` against `a`, scenario by scenario (§3, §5, §7).
pub fn compare(
    _a: &[ScenarioRuns],
    _b: &[ScenarioRuns],
    _floor: Option<&NoiseFloor>,
    _resamples: u32,
    _seed: u64,
) -> Comparison {
    Comparison { rows: vec![], overall: None, unpaired: vec![], no_noise_floor: false }
}

/// The verdict for one delta (§5): `noise` when the interval includes zero or
/// the delta is inside the band, else `better` or `worse` by the measure's
/// direction. `insufficient` is decided by the run counts, before this.
pub fn verdict(_measure: Measure, _delta: f64, _low: f64, _high: f64, _band: f64) -> Verdict {
    Verdict::Insufficient
}

/// The bootstrap seed for two result files, from their contents (§3).
pub fn seed_of(_a: &[u8], _b: &[u8]) -> u64 {
    0
}

/// The noise floor an A/A comparison measured (§4): per scenario and overall,
/// each measure's band is the larger absolute end of its interval.
pub fn noise_floor(_aa: &Comparison, binary: &str, model: &str, n: u32, date: &str) -> NoiseFloor {
    NoiseFloor {
        binary: binary.to_string(),
        model: model.to_string(),
        n,
        date: date.to_string(),
        overall: Bands::default(),
        scenarios: BTreeMap::new(),
    }
}
