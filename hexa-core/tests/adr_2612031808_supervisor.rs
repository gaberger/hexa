//! ADR-2612031808 §1: the supervisor does not dispatch unconfined, unless the
//! person says so (S01 to S04).
//!
//! `Readings.unconfined` says the resolved adapter for the project is `none`;
//! `Readings.unconfined_prs` names the supervisor's pull requests whose gate
//! evidence records `confined: none`; `supervise.allow_unconfined` is the
//! person's setting that allows both.

use hexa_core::ports::supervisor::{
    branch_for, classify, guard_merge_confined, Action, AdrReading, Ci, Class, Config, History, Mode, PrReading, Readings,
    SpecState, Workplan,
};

fn adr(id: &str) -> AdrReading {
    AdrReading {
        id: id.into(),
        status: "accepted".into(),
        age_days: 1,
        units_total: 1,
        unbuilt: vec!["F1".into()],
        gate: Some("cargo test --test gate".into()),
        gate_passes: Some(false),
        spec: SpecState::Sealed,
        legacy: false,
        held_by: None,
        owner_quote: Some("please build the thing".into()),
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

fn own_pr(n: u64) -> PrReading {
    PrReading {
        number: n,
        branch: branch_for("ADR-1"),
        adr: Some("ADR-1".into()),
        open: true,
        merged: false,
        ci: Ci::Green,
        mergeable: true,
        changes_requested: false,
        approvals: 0,
        head_matches: true,
        head_sha: "deadbeefcafe".into(),
        closed_days: None,
    }
}

fn unconfined(adrs: Vec<AdrReading>) -> Readings {
    Readings { adrs, unconfined: true, ..Default::default() }
}

fn allowing() -> Config {
    Config { allow_unconfined: true, ..Config::default() }
}

/// S01: an agent item under the adapter `none` is a person item that names
/// this decision and the setting, and nothing is dispatched.
#[test]
fn s01_no_dispatch_when_the_adapter_is_none() {
    let items = classify(&unconfined(vec![adr("ADR-1")]), &History::default(), &Config::default());
    assert_eq!(items.len(), 1, "{items:?}");
    let it = &items[0];
    assert_eq!(it.class, Class::Person, "{it:?}");
    assert!(!matches!(it.action, Action::Dispatch { .. } | Action::SealSpec { .. }), "nothing dispatched: {it:?}");
    let said = format!("{} {:?}", it.why, it.action);
    assert!(said.contains("ADR-2612031808"), "names the decision: {said}");
    assert!(said.contains("supervise.allow_unconfined"), "names the setting: {said}");
}

/// S02: with allow_unconfined set by the person, the item is dispatched under none.
#[test]
fn s02_allow_unconfined_dispatches_under_none() {
    let items = classify(&unconfined(vec![adr("ADR-1")]), &History::default(), &allowing());
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].class, Class::Agent, "{items:?}");
    assert!(matches!(items[0].action, Action::Dispatch { .. }), "{items:?}");
}

/// S03: a green, mergeable pull request of its own whose gate evidence ran
/// unconfined is not merged without allow_unconfined, and is with it.
#[test]
fn s03_guard_merge_refuses_unconfined_evidence() {
    let pr = own_pr(12);
    let refused = guard_merge_confined(&Config::default(), &pr, true).unwrap_err();
    assert!(refused.reason.contains("confined"), "names the confinement: {refused:?}");
    assert!(guard_merge_confined(&allowing(), &pr, true).is_ok());
    assert!(guard_merge_confined(&Config::default(), &pr, false).is_ok(), "confined evidence merges as before");

    let r = Readings { prs: vec![own_pr(12)], unconfined_prs: vec![12], ..Default::default() };
    let items = classify(&r, &History::default(), &Config::default());
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].class, Class::Person, "not merged: {items:?}");
    assert!(!matches!(items[0].action, Action::Merge { .. }), "{items:?}");
    let items = classify(&r, &History::default(), &allowing());
    assert!(matches!(items[0].action, Action::Merge { pr: 12, .. }), "merged when allowed: {items:?}");
}

/// S04: report mode and record items are not affected by confinement.
#[test]
fn s04_report_mode_and_record_items_are_unaffected() {
    let report = Config { mode: Mode::Report, ..Config::default() };
    let items = classify(&unconfined(vec![adr("ADR-1")]), &History::default(), &report);
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(items[0].why.contains("report mode"), "reports as before: {items:?}");
    assert!(!format!("{} {:?}", items[0].why, items[0].action).contains("allow_unconfined"), "{items:?}");

    let mut built = adr("ADR-2");
    built.gate_passes = Some(true);
    let items = classify(&unconfined(vec![built]), &History::default(), &Config::default());
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].class, Class::Record, "{items:?}");
    assert!(matches!(items[0].action, Action::MarkBuilt { .. }), "{items:?}");
}
