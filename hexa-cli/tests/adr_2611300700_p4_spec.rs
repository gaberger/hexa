//! ADR-2611300700 P4: the supervisor counts a capped run as a failed attempt
//! and reports flagged runs and a budget alert.
//!
//! One test per scenario S46-S51 of docs/specs/ADR-2611300700.json, written
//! from the accepted scenarios before the code, not derived from it. They
//! test decision 8's supervisor bullet against the pure rules of
//! `hexa-core/src/domain/supervisor.rs`, reached through its port. S1-S45
//! are in adr_2611300700_spec.rs.

use hexa_core::ports::supervisor::{
    cap_failure, classify, news, Action, AdrReading, Class, Config, FlaggedRun, History, Item,
    Readings, SpecState, Workplan,
};

/// An accepted ADR whose gate fails, with a file to edit: a dispatch.
fn failing_adr(id: &str) -> AdrReading {
    AdrReading {
        id: id.into(),
        status: "accepted".into(),
        age_days: 1,
        units_total: 1,
        unbuilt: vec!["P1".into()],
        gate: Some("cargo test".into()),
        gate_passes: Some(false),
        spec: SpecState::Sealed,
        legacy: false,
        held_by: None,
        owner_quote: Some("build it".into()),
        supervisor_authored: false,
        edit_file: Some("src/lib.rs".into()),
        sealed_drift: vec![],
        unlanded: false,
        declined: false,
        workplan: Workplan::Done,
        suite: Some("cargo test --workspace".into()),
        suite_passes: Some(true),
    }
}

fn with_adr() -> Readings {
    Readings {
        adrs: vec![failing_adr("ADR-1")],
        ..Default::default()
    }
}

fn dispatch_item(items: &[Item]) -> &Item {
    items
        .iter()
        .find(|i| i.key == "ADR-1:dispatch")
        .unwrap_or_else(|| panic!("no dispatch item: {items:?}"))
}

fn flagged_r1() -> Readings {
    Readings {
        flagged_runs: vec![FlaggedRun {
            run_id: "r-1".into(),
            source: "supervise".into(),
            flags: vec!["cache-broken".into()],
        }],
        ..Default::default()
    }
}

#[test]
fn s46_a_capped_run_is_one_failed_attempt_then_backoff() {
    let cfg = Config {
        max_attempts: 3,
        ..Config::default()
    };
    let msg = cap_failure("turn-cap").expect("turn-cap is a cap");
    assert!(msg.contains("turn cap"), "names the turn cap: {msg}");

    let mut h = History {
        pass: 4,
        ..Default::default()
    };
    h.failed("ADR-1:dispatch", &msg);
    assert_eq!(h.attempts["ADR-1:dispatch"].count, 1);

    let items = classify(&with_adr(), &h, &cfg);
    assert_eq!(dispatch_item(&items).class, Class::Waiting, "pass 4 backs off");

    h.pass = 5;
    let items = classify(&with_adr(), &h, &cfg);
    let it = dispatch_item(&items);
    assert_eq!(it.class, Class::Agent, "pass 5 tries again");
    assert!(matches!(it.action, Action::Dispatch { .. }));
}

#[test]
fn s47_a_cap_does_not_park_at_once_and_other_codes_are_not_caps() {
    let cfg = Config {
        max_attempts: 3,
        ..Config::default()
    };
    let msg = cap_failure("run-budget").expect("run-budget is a cap");
    assert!(msg.contains("dollar cap"), "names the dollar cap: {msg}");
    for other in ["gate-failed", "error", ""] {
        assert_eq!(cap_failure(other), None, "{other:?} is not a cap");
    }

    let mut h = History {
        pass: 1,
        ..Default::default()
    };
    h.failed("ADR-1:dispatch", &msg);
    let items = classify(&with_adr(), &h, &cfg);
    assert_ne!(dispatch_item(&items).class, Class::Parked);

    h.failed("ADR-1:dispatch", &msg);
    h.failed("ADR-1:dispatch", &msg);
    let items = classify(&with_adr(), &h, &cfg);
    let it = dispatch_item(&items);
    assert_eq!(it.class, Class::Parked);
    assert!(it.why.contains(&msg), "names the last error: {}", it.why);
}

#[test]
fn s48_a_flagged_run_is_a_person_item() {
    let items = classify(&flagged_r1(), &History::default(), &Config::default());
    let runs: Vec<&Item> = items.iter().filter(|i| i.key == "run:r-1").collect();
    assert_eq!(runs.len(), 1, "{items:?}");
    let it = runs[0];
    assert_eq!(it.class, Class::Person);
    for word in ["r-1", "supervise", "cache-broken"] {
        assert!(it.why.contains(word), "why names {word}: {}", it.why);
    }
    assert_eq!(
        it.action,
        Action::Report {
            command: "hexa spend --runs".into()
        }
    );
}

#[test]
fn s49_a_flagged_run_is_said_once_and_nothing_flagged_says_nothing() {
    let items = classify(&flagged_r1(), &History::default(), &Config::default());
    assert!(items.iter().any(|i| i.key == "run:r-1"), "{items:?}");
    let mut h = History::default();
    h.reported.insert("run:r-1".into());
    assert!(news(&items, &h).iter().all(|i| i.key != "run:r-1"));

    let quiet = classify(&Readings::default(), &History::default(), &Config::default());
    assert!(
        quiet
            .iter()
            .all(|i| !i.key.starts_with("run:") && !i.key.starts_with("spend:")),
        "{quiet:?}"
    );
}

#[test]
fn s50_a_budget_alert_is_a_person_item_for_notify() {
    let r = Readings {
        budget_alert: true,
        spent_today_usd: 85.0,
        ..Default::default()
    };
    let items = classify(&r, &History::default(), &Config::default());
    let alerts: Vec<&Item> = items
        .iter()
        .filter(|i| i.key == "spend:budget-alert")
        .collect();
    assert_eq!(alerts.len(), 1, "{items:?}");
    assert_eq!(alerts[0].class, Class::Person);
    assert!(alerts[0].why.contains("budget alert"), "{}", alerts[0].why);
    assert!(alerts[0].why.contains("85.00"), "{}", alerts[0].why);
    assert!(news(&items, &History::default())
        .iter()
        .any(|i| i.key == "spend:budget-alert"));
}

#[test]
fn s51_an_alert_does_not_stop_dispatch_a_reached_budget_does() {
    let cfg = Config {
        budget_usd_per_day: Some(100.0),
        ..Config::default()
    };
    let r = Readings {
        budget_alert: true,
        spent_today_usd: 85.0,
        ..with_adr()
    };
    let items = classify(&r, &History::default(), &cfg);
    let it = dispatch_item(&items);
    assert_eq!(it.class, Class::Agent);
    assert!(matches!(it.action, Action::Dispatch { .. }));
    assert!(items.iter().any(|i| i.key == "spend:budget-alert"));

    let r = Readings {
        spent_today_usd: 100.0,
        ..r
    };
    let items = classify(&r, &History::default(), &cfg);
    assert!(
        items
            .iter()
            .all(|i| !matches!(i.action, Action::Dispatch { .. })),
        "{items:?}"
    );
    assert!(
        items.iter().any(|i| i.why.contains("budget is spent")),
        "{items:?}"
    );
}
