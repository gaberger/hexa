//! ADR-2611291345: repeated evals compared against a measured noise floor.
//! The scenarios the statistics decide on their own (§5, §7), through the
//! port `hexa-core/src/ports/eval_stats.rs`. Written from the accepted spec
//! `docs/specs/ADR-2611291345.json` before the code.

use hexa_core::ports::eval_stats::{compare, verdict, Bands, Measure, NoiseFloor, Run, ScenarioRuns, Verdict};
use std::collections::BTreeMap;

fn run(outcome: bool, process: f64, turns: u32, cost: f64) -> Run {
    Run { outcome: Some(outcome), process, bypasses: 0, refusals: 0, turns: Some(turns), cost_usd: Some(cost) }
}

fn scenario(name: &str, runs: Vec<Run>) -> ScenarioRuns {
    ScenarioRuns { scenario: name.to_string(), runs }
}

fn floor(s1: Bands) -> NoiseFloor {
    let mut scenarios = BTreeMap::new();
    scenarios.insert("s1".to_string(), s1);
    NoiseFloor {
        binary: "hexa 26.11.29".into(),
        model: "m".into(),
        n: 5,
        date: "2026-11-29".into(),
        overall: s1,
        scenarios,
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// S12: a delta outside the band whose interval excludes zero is better or
/// worse; for turns, more is worse.
#[test]
fn s12_a_delta_outside_the_band_with_an_interval_excluding_zero_is_better_or_worse() {
    assert_eq!(verdict(Measure::Process, 0.30, 0.20, 0.40, 0.05), Verdict::Better);
    assert_eq!(verdict(Measure::Turns, 3.0, 2.0, 4.0, 1.0), Verdict::Worse);

    // The same through `compare` reading the floor: process 0.5 → 0.8 and
    // turns 10 → 13 in every run.
    let a = vec![scenario("s1", (0..5).map(|_| run(true, 0.5, 10, 0.1)).collect())];
    let b = vec![scenario("s1", (0..5).map(|_| run(true, 0.8, 13, 0.1)).collect())];
    let f = floor(Bands { pass_rate: 0.1, process: 0.05, turns: 1.0, cost: 0.05 });
    let c = compare(&a, &b, Some(&f), 2000, 7);
    assert_eq!(c.rows.len(), 1, "{c:?}");
    let s1 = &c.rows[0];
    assert_eq!(s1.scenario, "s1");
    let process = &s1.deltas[&Measure::Process];
    assert!(close(process.delta, 0.30), "{process:?}");
    assert!(close(process.band, 0.05), "{process:?}");
    assert_eq!(process.verdict, Verdict::Better, "{process:?}");
    let turns = &s1.deltas[&Measure::Turns];
    assert!(close(turns.delta, 3.0), "{turns:?}");
    assert_eq!(turns.verdict, Verdict::Worse, "{turns:?}");
    assert!(!c.no_noise_floor);
}

/// S13: a delta inside the band, or one whose interval includes zero, is noise.
#[test]
fn s13_a_delta_inside_the_band_or_with_an_interval_including_zero_is_noise() {
    assert_eq!(verdict(Measure::Process, 0.06, 0.02, 0.10, 0.10), Verdict::Noise);
    assert_eq!(verdict(Measure::Process, 0.30, -0.05, 0.60, 0.10), Verdict::Noise);
    // And neither is noise once the band and the interval allow a verdict,
    // so the two above are noise for the reason the decision gives.
    assert_eq!(verdict(Measure::Process, 0.30, 0.05, 0.60, 0.10), Verdict::Better);
    assert_eq!(verdict(Measure::Process, -0.30, -0.60, -0.05, 0.10), Verdict::Worse);
}

/// S14: fewer than two runs on either side is insufficient, for every measure.
#[test]
fn s14_a_scenario_with_fewer_than_two_runs_on_either_side_is_insufficient() {
    let a = vec![scenario("s1", vec![run(false, 0.0, 20, 0.5)])];
    let b = vec![scenario("s1", (0..5).map(|_| run(true, 1.0, 5, 0.1)).collect())];
    let c = compare(&a, &b, None, 2000, 7);
    assert_eq!(c.rows.len(), 1, "{c:?}");
    let s1 = &c.rows[0];
    assert_eq!((s1.runs_a, s1.runs_b), (1, 5), "{s1:?}");
    for m in Measure::ALL {
        let d = s1.deltas.get(&m).unwrap_or_else(|| panic!("no {m:?} delta: {s1:?}"));
        assert_eq!(d.verdict, Verdict::Insufficient, "{m:?}: {d:?}");
    }
}

/// S19: compare is a pure function of its arguments.
#[test]
fn s19_compare_is_a_pure_function_of_its_inputs() {
    let a = vec![
        scenario("s1", vec![run(true, 0.5, 10, 0.20), run(false, 0.25, 12, 0.30), run(true, 0.75, 9, 0.25), run(true, 0.5, 11, 0.20)]),
        scenario("s2", vec![run(false, 0.0, 15, 0.50), run(true, 0.5, 14, 0.40), run(false, 0.25, 15, 0.45)]),
    ];
    let b = vec![
        scenario("s1", vec![run(true, 1.0, 8, 0.15), run(true, 0.75, 9, 0.20), run(true, 1.0, 7, 0.10), run(false, 0.5, 10, 0.25)]),
        scenario("s2", vec![run(true, 0.75, 10, 0.30), run(true, 0.5, 12, 0.35), run(false, 0.25, 13, 0.40)]),
    ];
    let f = floor(Bands { pass_rate: 0.1, process: 0.05, turns: 1.0, cost: 0.05 });
    let first = compare(&a, &b, Some(&f), 2000, 7);
    let second = compare(&a, &b, Some(&f), 2000, 7);
    assert_eq!(first, second);

    // The deltas are the differences of the means (b − a), whatever the seed.
    assert_eq!(first.rows.len(), 2, "{first:?}");
    let s1 = first.rows.iter().find(|r| r.scenario == "s1").expect("s1 is paired");
    assert!(close(s1.deltas[&Measure::PassRate].delta, 0.75 - 0.75), "{s1:?}");
    assert!(close(s1.deltas[&Measure::Process].delta, 0.8125 - 0.5), "{s1:?}");
    assert!(close(s1.deltas[&Measure::Turns].delta, 8.5 - 10.5), "{s1:?}");
    assert!(close(s1.deltas[&Measure::Cost].delta, 0.175 - 0.2375), "{s1:?}");

    let other = compare(&a, &b, Some(&f), 2000, 8);
    for (x, y) in first.rows.iter().zip(&other.rows) {
        assert_eq!(x.scenario, y.scenario);
        for m in Measure::ALL {
            assert!(close(x.deltas[&m].delta, y.deltas[&m].delta), "{m:?}: {x:?} vs {y:?}");
        }
    }
    let (x, y) = (first.overall.as_ref().expect("an overall row"), other.overall.as_ref().expect("an overall row"));
    for m in Measure::ALL {
        assert!(close(x.deltas[&m].delta, y.deltas[&m].delta), "{m:?}");
    }
}
