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

/// One paired scenario, or the overall row. `deltas` holds only the
/// measures both sides report; one either side lacks is absent.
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
///
/// Scenarios are paired by name; one in only one side is `unpaired`. Each
/// paired measure gets the delta of the means (b − a) and a 95% bootstrap
/// interval from `resamples` resamplings of each side's runs with
/// replacement. The overall row resamples scenarios, then runs. The interval
/// always holds the observed delta. A scenario with fewer than 2 runs on
/// either side, or any comparison with `resamples` = 0, is `insufficient`
/// for every measure.
pub fn compare(
    a: &[ScenarioRuns],
    b: &[ScenarioRuns],
    floor: Option<&NoiseFloor>,
    resamples: u32,
    seed: u64,
) -> Comparison {
    let merged_a = by_scenario(a);
    let merged_b = by_scenario(b);
    let side_a: BTreeMap<&str, &[Run]> = merged_a.iter().map(|(k, v)| (*k, v.as_slice())).collect();
    let side_b: BTreeMap<&str, &[Run]> = merged_b.iter().map(|(k, v)| (*k, v.as_slice())).collect();
    let mut unpaired: Vec<String> = side_a
        .keys()
        .filter(|k| !side_b.contains_key(*k))
        .chain(side_b.keys().filter(|k| !side_a.contains_key(*k)))
        .map(|k| k.to_string())
        .collect();
    unpaired.sort();
    unpaired.dedup();

    let pairs: Vec<(&str, &[Run], &[Run])> =
        side_a.iter().filter_map(|(k, ra)| side_b.get(k).map(|rb| (*k, *ra, *rb))).collect();
    let band = |scenario: Option<&str>, m: Measure| -> f64 {
        floor.map(|f| scenario.and_then(|s| f.scenarios.get(s)).copied().unwrap_or(f.overall).of(m)).unwrap_or(0.0)
    };

    let rows: Vec<Paired> = pairs
        .iter()
        .map(|(name, ra, rb)| {
            let enough = sufficient(ra, rb);
            let mut rng = Rng::new(seed ^ fnv(name.as_bytes()));
            let observed = diff(ra, rb);
            // Grown as draws are pushed, never reserved from `resamples` up
            // front: that value is the user's, unbounded, and a failed
            // reservation aborts the process.
            let mut draws: Vec<[Option<f64>; 4]> = Vec::new();
            if ra.len() >= 2 && rb.len() >= 2 {
                for _ in 0..resamples {
                    draws.push(diff(&rng.resample(ra), &rng.resample(rb)));
                }
            }
            Paired {
                scenario: name.to_string(),
                runs_a: ra.len(),
                runs_b: rb.len(),
                deltas: deltas(&observed, &draws, enough, |m| band(Some(name), m)),
            }
        })
        .collect();

    let overall = if pairs.is_empty() {
        None
    } else {
        let two_a_side: Vec<&(&str, &[Run], &[Run])> =
            pairs.iter().filter(|(_, ra, rb)| ra.len() >= 2 && rb.len() >= 2).collect();
        let enough_runs = !two_a_side.is_empty();
        let used: Vec<&(&str, &[Run], &[Run])> = if enough_runs { two_a_side } else { pairs.iter().collect() };
        let observed = mean_diff(used.iter().map(|(_, ra, rb)| diff(ra, rb)).collect());
        // A measure is decided overall only when some scenario has 2 runs a
        // side that report it.
        let enough: [bool; 4] =
            std::array::from_fn(|i| enough_runs && used.iter().any(|(_, ra, rb)| sufficient(ra, rb)[i]));
        let mut rng = Rng::new(seed ^ fnv(b"overall"));
        // Grown as pushed, never reserved from `resamples` (see above).
        let mut draws: Vec<[Option<f64>; 4]> = Vec::new();
        if enough_runs {
            for _ in 0..resamples {
                let picked: Vec<[Option<f64>; 4]> = (0..used.len())
                    .map(|_| {
                        let (_, ra, rb) = used[rng.below(used.len())];
                        diff(&rng.resample(ra), &rng.resample(rb))
                    })
                    .collect();
                draws.push(mean_diff(picked));
            }
        }
        Some(Paired {
            scenario: "overall".to_string(),
            runs_a: used.iter().map(|(_, ra, _)| ra.len()).sum(),
            runs_b: used.iter().map(|(_, _, rb)| rb.len()).sum(),
            deltas: deltas(&observed, &draws, enough, |m| band(None, m)),
        })
    };

    Comparison { rows, overall, unpaired, no_noise_floor: floor.is_none() }
}

/// Every run of each scenario name, in order. A name that appears in more
/// than one entry (a re-run appended to a result file) has its runs merged,
/// never overwritten by the later entry.
fn by_scenario(side: &[ScenarioRuns]) -> BTreeMap<&str, Vec<Run>> {
    let mut merged: BTreeMap<&str, Vec<Run>> = BTreeMap::new();
    for s in side {
        merged.entry(s.scenario.as_str()).or_default().extend(s.runs.iter().cloned());
    }
    merged
}

/// The verdict for one delta (§5): `noise` when the interval includes zero or
/// the delta is inside the band, else `better` or `worse` by the measure's
/// direction. `insufficient` is decided by the run counts, before this.
pub fn verdict(measure: Measure, delta: f64, low: f64, high: f64, band: f64) -> Verdict {
    if (low <= 0.0 && high >= 0.0) || delta.abs() <= band {
        return Verdict::Noise;
    }
    let higher_is_better = matches!(measure, Measure::PassRate | Measure::Process);
    if (delta > 0.0) == higher_is_better {
        Verdict::Better
    } else {
        Verdict::Worse
    }
}

/// The bootstrap seed for two result files, from their contents (§3).
pub fn seed_of(a: &[u8], b: &[u8]) -> u64 {
    let mut h = FNV_OFFSET;
    for byte in a.iter().chain(std::iter::once(&0xff)).chain(b.iter()) {
        h ^= u64::from(*byte);
        h = h.wrapping_mul(FNV_PRIME);
    }
    h
}

/// The noise floor an A/A comparison measured (§4): per scenario and overall,
/// each measure's band is the larger absolute end of its interval.
pub fn noise_floor(aa: &Comparison, binary: &str, model: &str, n: u32, date: &str) -> NoiseFloor {
    fn bands_of(p: &Paired) -> Bands {
        // An `insufficient` delta has no interval, so it measured no band.
        let end = |m: Measure| {
            p.deltas
                .get(&m)
                .filter(|d| d.verdict != Verdict::Insufficient)
                .map(|d| d.low.abs().max(d.high.abs()))
                .unwrap_or(0.0)
        };
        Bands {
            pass_rate: end(Measure::PassRate),
            process: end(Measure::Process),
            turns: end(Measure::Turns),
            cost: end(Measure::Cost),
        }
    }
    NoiseFloor {
        binary: binary.to_string(),
        model: model.to_string(),
        n,
        date: date.to_string(),
        overall: aa.overall.as_ref().map(bands_of).unwrap_or_default(),
        scenarios: aa.rows.iter().map(|p| (p.scenario.clone(), bands_of(p))).collect(),
    }
}

// ── the arithmetic ──────────────────────────────────────────────────────────

/// Per measure, whether both sides have at least 2 runs that report it (§5:
/// an interval from one run is not an interval). Every run reports pass rate
/// and process; turns and cost count only the runs that carry them, so a
/// scenario with 3 runs of which one reports turns has one turns sample.
fn sufficient(a: &[Run], b: &[Run]) -> [bool; 4] {
    let reporting = |runs: &[Run], i: usize| match i {
        2 => runs.iter().filter(|r| r.turns.is_some()).count(),
        3 => runs.iter().filter(|r| r.cost_usd.is_some()).count(),
        _ => runs.len(),
    };
    std::array::from_fn(|i| reporting(a, i) >= 2 && reporting(b, i) >= 2)
}

/// The four measures of one side's runs. Turns and cost are the means of the
/// runs that report them, and absent when none does.
fn stats(runs: &[Run]) -> [Option<f64>; 4] {
    if runs.is_empty() {
        return [None; 4];
    }
    let n = runs.len() as f64;
    let passed = runs.iter().filter(|r| r.outcome == Some(true)).count() as f64;
    let process = runs.iter().map(|r| r.process).sum::<f64>() / n;
    let mean_of = |xs: Vec<f64>| {
        if xs.is_empty() {
            None
        } else {
            Some(xs.iter().sum::<f64>() / xs.len() as f64)
        }
    };
    let turns = mean_of(runs.iter().filter_map(|r| r.turns.map(f64::from)).collect());
    let cost = mean_of(runs.iter().filter_map(|r| r.cost_usd).collect());
    [Some(passed / n), Some(process), turns, cost]
}

/// b − a for each measure, absent when either side lacks it.
fn diff(a: &[Run], b: &[Run]) -> [Option<f64>; 4] {
    let (x, y) = (stats(a), stats(b));
    std::array::from_fn(|i| match (x[i], y[i]) {
        (Some(p), Some(q)) => Some(q - p),
        _ => None,
    })
}

/// The mean of several scenarios' deltas, measure by measure, over the
/// scenarios that have that measure.
fn mean_diff(ds: Vec<[Option<f64>; 4]>) -> [Option<f64>; 4] {
    let mut out = [None; 4];
    for (i, slot) in out.iter_mut().enumerate() {
        let xs: Vec<f64> = ds.iter().filter_map(|d| d[i]).collect();
        if !xs.is_empty() {
            *slot = Some(xs.iter().sum::<f64>() / xs.len() as f64);
        }
    }
    out
}

/// One delta per measure both sides report. A measure either side lacks
/// (`observed` is `None`) was never compared, so it has no entry: it is
/// absent, never a measured 0.0 judged `noise`.
fn deltas(
    observed: &[Option<f64>; 4],
    draws: &[[Option<f64>; 4]],
    enough: [bool; 4],
    band: impl Fn(Measure) -> f64,
) -> BTreeMap<Measure, Delta> {
    Measure::ALL
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let delta = observed[i]?;
            let mut xs: Vec<f64> = draws.iter().filter_map(|d| d[i]).collect();
            xs.sort_by(|p, q| p.total_cmp(q));
            let (low, high) = if xs.is_empty() {
                (delta, delta)
            } else {
                let last = xs.len() - 1;
                let at = |p: f64| xs[((p * last as f64).round() as usize).min(last)];
                (at(0.025).min(delta), at(0.975).max(delta))
            };
            let band = band(*m);
            // Better or worse only from a bootstrap interval that excludes
            // zero (§5). With no draws (resamples = 0) no interval was
            // computed, so a point estimate cannot decide: insufficient.
            // The same holds per measure: fewer than 2 runs a side that
            // report it, or no draw that carried it, is no interval.
            let bootstrapped = enough[i] && !xs.is_empty();
            let verdict = if bootstrapped { verdict(*m, delta, low, high, band) } else { Verdict::Insufficient };
            Some((*m, Delta { delta, low, high, band, verdict }))
        })
        .collect()
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |h, b| (h ^ u64::from(*b)).wrapping_mul(FNV_PRIME))
}

/// The module's own small seeded generator (splitmix64): the same seed always
/// draws the same sequence, and nothing outside the arguments is read.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A uniform index below `n` (n > 0).
    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    fn resample(&mut self, runs: &[Run]) -> Vec<Run> {
        (0..runs.len()).map(|_| runs[self.below(runs.len())].clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(outcome: bool) -> Run {
        Run { outcome: Some(outcome), process: 0.5, bypasses: 0, refusals: 0, turns: Some(10), cost_usd: Some(0.1) }
    }

    fn scenario(name: &str, runs: Vec<Run>) -> ScenarioRuns {
        ScenarioRuns { scenario: name.to_string(), runs }
    }

    /// With resamples = 0 no bootstrap interval exists, so no scenario row
    /// and no overall row may be better or worse from the point estimate.
    #[test]
    fn zero_resamples_is_insufficient_never_better_or_worse() {
        let a = vec![scenario("s1", vec![run(true), run(true)])];
        let b = vec![scenario("s1", vec![run(true), run(false)])];
        let c = compare(&a, &b, None, 0, 7);
        let overall = c.overall.as_ref().expect("overall row");
        for row in c.rows.iter().chain(std::iter::once(overall)) {
            let pass = &row.deltas[&Measure::PassRate];
            assert!((pass.delta + 0.5).abs() < 1e-9, "{row:?}");
            for d in row.deltas.values() {
                assert_eq!(d.verdict, Verdict::Insufficient, "{row:?}");
            }
        }

        // The same data with a real bootstrap still decides.
        let c = compare(&a, &b, None, 2000, 7);
        assert_ne!(c.rows[0].deltas[&Measure::PassRate].verdict, Verdict::Insufficient, "{c:?}");
    }

    /// A measure one side never reports (turns and cost missing from every
    /// run, as in errored runs or old files) was never compared: it is absent
    /// from the scenario row, the overall row and the noise floor's input,
    /// never a delta of 0.0 judged noise.
    #[test]
    fn a_measure_one_side_never_reports_is_absent_not_noise() {
        let bare = |outcome: bool| Run { turns: None, cost_usd: None, ..run(outcome) };
        let a = vec![scenario("s1", vec![bare(true), bare(true), bare(false)])];
        let b = vec![scenario("s1", vec![run(true), run(true), run(false)])];
        for (x, y) in [(&a, &b), (&b, &a)] {
            let c = compare(x, y, None, 2000, 7);
            let overall = c.overall.as_ref().expect("overall row");
            for row in c.rows.iter().chain(std::iter::once(overall)) {
                assert!(!row.deltas.contains_key(&Measure::Turns), "{row:?}");
                assert!(!row.deltas.contains_key(&Measure::Cost), "{row:?}");
                // The measures both sides report are still compared.
                assert_eq!(row.deltas[&Measure::PassRate].verdict, Verdict::Noise, "{row:?}");
                assert!(row.deltas.contains_key(&Measure::Process), "{row:?}");
            }
        }
    }

    /// `enough` counted runs, but turns and cost are means over only the runs
    /// that report them. Three runs a side with one reporting turns is one
    /// turns sample a side: every draw repeats it, the interval collapses to
    /// the point delta, and it was judged better or worse from one
    /// observation. It is insufficient, in the row, overall and the floor.
    #[test]
    fn a_measure_fewer_than_two_runs_report_is_insufficient() {
        let bare = |outcome: bool| Run { turns: None, cost_usd: None, ..run(outcome) };
        let one = |turns: u32, cost: f64| Run { turns: Some(turns), cost_usd: Some(cost), ..run(true) };
        let a = vec![scenario("s1", vec![one(10, 0.1), bare(true), bare(true)])];
        let b = vec![scenario("s1", vec![one(30, 0.5), bare(true), bare(true)])];
        let c = compare(&a, &b, None, 2000, 7);
        let overall = c.overall.as_ref().expect("overall row");
        for row in c.rows.iter().chain(std::iter::once(overall)) {
            for m in [Measure::Turns, Measure::Cost] {
                assert_eq!(row.deltas[&m].verdict, Verdict::Insufficient, "{m:?} {row:?}");
            }
            // Pass rate is reported by every run and is still decided.
            assert_eq!(row.deltas[&Measure::PassRate].verdict, Verdict::Noise, "{row:?}");
        }
        let floor = noise_floor(&c, "bin", "model", 3, "2026-11-29");
        for bands in std::iter::once(&floor.overall).chain(floor.scenarios.values()) {
            assert_eq!((bands.turns, bands.cost), (0.0, 0.0), "{floor:?}");
        }

        // Two reporting runs a side is enough to decide.
        let a = vec![scenario("s1", vec![one(10, 0.1), one(11, 0.1), bare(true)])];
        let b = vec![scenario("s1", vec![one(30, 0.5), one(31, 0.5), bare(true)])];
        let c = compare(&a, &b, None, 2000, 7);
        assert_eq!(c.rows[0].deltas[&Measure::Turns].verdict, Verdict::Worse, "{c:?}");
    }

    /// An A/A baseline taken with `--repeat 1` has one run a side: every
    /// delta is insufficient and its "interval" is the observed delta itself.
    /// Pass rate there is 0.0 or 1.0, and a band of 1.0 would silence every
    /// later verdict for the scenario (§5: an interval from one run is not an
    /// interval). Such a row, and an overall row built only from such rows,
    /// measures no band. A scenario short of runs beside a sufficient one
    /// measures none either, and does not leak into the overall band.
    #[test]
    fn an_insufficient_row_measures_no_band() {
        let a = vec![scenario("s1", vec![run(true)])];
        let b = vec![scenario("s1", vec![run(false)])];
        let c = compare(&a, &b, None, 2000, 7);
        assert!((c.rows[0].deltas[&Measure::PassRate].delta + 1.0).abs() < 1e-9, "{c:?}");
        let floor = noise_floor(&c, "bin", "model", 1, "2026-11-29");
        assert_eq!(floor.overall, Bands::default(), "{floor:?}");
        assert_eq!(floor.scenarios["s1"], Bands::default(), "{floor:?}");

        let a = vec![scenario("short", vec![run(true)]), scenario("s2", vec![run(true), run(true), run(true)])];
        let b = vec![scenario("short", vec![run(false)]), scenario("s2", vec![run(true), run(true), run(true)])];
        let c = compare(&a, &b, None, 2000, 7);
        let floor = noise_floor(&c, "bin", "model", 3, "2026-11-29");
        assert_eq!(floor.scenarios["short"], Bands::default(), "{floor:?}");
        assert_eq!(floor.overall.pass_rate, 0.0, "{floor:?}");
    }

    /// Two entries with one scenario name (a re-run appended to a result
    /// file) are one scenario: their runs are merged on either side, never
    /// overwritten by the later entry, and the name is not unpaired.
    #[test]
    fn duplicate_scenario_entries_merge_their_runs() {
        let a = vec![scenario("s1", vec![run(true), run(true), run(true)]), scenario("s1", vec![run(false)])];
        let b = vec![scenario("s1", vec![run(true)]), scenario("s1", vec![run(true), run(true)])];
        let c = compare(&a, &b, None, 2000, 7);
        assert!(c.unpaired.is_empty(), "{c:?}");
        assert_eq!(c.rows.len(), 1, "{c:?}");
        let row = &c.rows[0];
        assert_eq!((row.runs_a, row.runs_b), (4, 3), "{row:?}");
        let pass = &row.deltas[&Measure::PassRate];
        assert!((pass.delta - 0.25).abs() < 1e-9, "{row:?}");
        assert_ne!(pass.verdict, Verdict::Insufficient, "{row:?}");
        let overall = c.overall.as_ref().expect("overall row");
        assert_eq!((overall.runs_a, overall.runs_b), (4, 3), "{overall:?}");
    }

    /// `resamples` is the user's `--resamples`, unbounded. A comparison that
    /// draws nothing (every scenario under 2 runs) must not reserve memory
    /// sized by it: `u32::MAX` draws would be ~275 GB and abort the process.
    #[test]
    fn a_huge_resamples_with_nothing_to_draw_reserves_nothing() {
        let a = vec![scenario("s1", vec![run(true)])];
        let b = vec![scenario("s1", vec![run(false)])];
        let c = compare(&a, &b, None, u32::MAX, 7);
        let overall = c.overall.as_ref().expect("overall row");
        for row in c.rows.iter().chain(std::iter::once(overall)) {
            for d in row.deltas.values() {
                assert_eq!(d.verdict, Verdict::Insufficient, "{row:?}");
            }
        }
    }
}
