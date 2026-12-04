//! ADR-2612031602 §6: the supervisor works only on the open release once any
//! ADR names one (S11, S12, S20). Written from the accepted scenarios, before
//! the code, against `classify_release_scoped` and `ReleaseView`.

use std::collections::BTreeMap;

use hexa_core::ports::release_scope::Version;
use hexa_core::ports::supervisor::{
    classify, classify_release_scoped, Action, AdrReading, Class, Config, History, Item, Readings, ReleaseView, SpecState,
};

fn v(s: &str) -> Version {
    let p: Vec<u32> = s.split('.').map(|x| x.parse().unwrap()).collect();
    Version { major: p[0], minor: p[1], patch: p[2] }
}

/// An accepted ADR with a red gate and a file to edit: the supervisor would dispatch it.
fn workable(id: &str) -> AdrReading {
    AdrReading {
        id: id.into(),
        status: "accepted".into(),
        age_days: 1,
        units_total: 1,
        unbuilt: vec!["F1".into()],
        gate: Some("cargo test --test gate".into()),
        gate_passes: Some(false),
        spec: SpecState::Sealed,
        owner_quote: Some("please build the thing".into()),
        edit_file: Some("src/lib.rs".into()),
        ..Default::default()
    }
}

fn cfg() -> Config {
    Config { budget_usd_per_day: Some(5.0), ..Config::default() }
}

fn view(rel: &[(&str, Option<&str>)], open: Option<&str>) -> ReleaseView {
    let release_of: BTreeMap<String, Option<Version>> = rel.iter().map(|(id, r)| (id.to_string(), r.map(v))).collect();
    ReleaseView { release_of, open: open.map(v), open_done: false }
}

fn items_for<'a>(items: &'a [Item], id: &str) -> Vec<&'a Item> {
    items.iter().filter(|i| i.adr.as_deref() == Some(id)).collect()
}

fn active(items: &[&Item]) -> bool {
    items.iter().any(|i| i.class == Class::Agent || (i.class == Class::Record && !matches!(i.action, Action::None)))
}

/// S11: ADRs in 26.12.2 and 26.12.3, tag 26.12.1: only 26.12.2's are worked on.
#[test]
fn s11_the_supervisor_works_only_on_the_open_release() {
    let r = Readings { adrs: vec![workable("ADR-1"), workable("ADR-2")], ..Default::default() };
    let h = History::default();
    // Precondition: unscoped, both get a step.
    let all = classify(&r, &h, &cfg());
    assert!(active(&items_for(&all, "ADR-1")) && active(&items_for(&all, "ADR-2")), "{all:?}");
    let rel = view(&[("ADR-1", Some("26.12.2")), ("ADR-2", Some("26.12.3"))], Some("26.12.2"));
    let got = classify_release_scoped(&r, &h, &cfg(), &rel);
    assert!(active(&items_for(&got, "ADR-1")), "the open release is worked on: {got:?}");
    assert!(!active(&items_for(&got, "ADR-2")), "a later release is not: {got:?}");
}

/// S12: An ADR scoped to a later release gets no step, and is recorded as scheduled.
#[test]
fn s12_an_adr_in_a_later_release_is_recorded_not_worked() {
    let r = Readings { adrs: vec![workable("ADR-1"), workable("ADR-9")], ..Default::default() };
    let rel = view(&[("ADR-1", Some("26.12.2")), ("ADR-9", Some("26.12.3"))], Some("26.12.2"));
    let got = classify_release_scoped(&r, &History::default(), &cfg(), &rel);
    let nine = items_for(&got, "ADR-9");
    assert_eq!(nine.len(), 1, "{nine:?}");
    assert_eq!(nine[0].class, Class::Record);
    assert!(matches!(nine[0].action, Action::None), "{nine:?}");
    assert!(nine[0].why.contains("scheduled for 26.12.3"), "{nine:?}");
    // With the switch off, it is worked on as before.
    let off = Config { release_scoped: false, ..cfg() };
    assert!(active(&items_for(&classify_release_scoped(&r, &History::default(), &off, &rel), "ADR-9")));
}

/// S20: Whenever some ADR names a release, no Agent item names an ADR outside
/// the open release, and each such ADR's one item is Record, `scheduled for
/// <v>` or `unscheduled`. With no ADR naming one, nothing changes; and a
/// done open release is told to the person once, with the command that tags it.
#[test]
fn s20_out_of_release_adrs_are_records_whatever_the_readings() {
    let rels = [None, Some("26.12.2"), Some("26.12.3")];
    let h = History::default();
    let mut checked = 0;
    for a in rels {
        for b in rels {
            for c in rels {
                let ids = ["ADR-1", "ADR-2", "ADR-3"];
                let r = Readings { adrs: ids.iter().map(|i| workable(i)).collect(), ..Default::default() };
                let named: Vec<(&str, Option<&str>)> = ids.iter().copied().zip([a, b, c]).collect();
                let open = [a, b, c].into_iter().flatten().min_by_key(|s| v(s));
                let rel = view(&named, open);
                let got = classify_release_scoped(&r, &h, &cfg(), &rel);
                if open.is_none() {
                    assert_eq!(got, classify(&r, &h, &cfg()), "no release named: unchanged");
                    continue;
                }
                for (id, rv) in &named {
                    let its = items_for(&got, id);
                    if *rv == open {
                        continue;
                    }
                    assert_eq!(its.len(), 1, "{id} {rv:?}: {its:?}");
                    assert_eq!(its[0].class, Class::Record);
                    let want = match rv {
                        Some(x) => format!("scheduled for {x}"),
                        None => "unscheduled".to_string(),
                    };
                    assert!(its[0].why.contains(&want), "{id}: {its:?}");
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 26);
    // The open release is done: the person is told once, with the tag command.
    let r = Readings { adrs: vec![], ..Default::default() };
    let rel = ReleaseView { open_done: true, ..view(&[("ADR-1", Some("26.12.2"))], Some("26.12.2")) };
    let got = classify_release_scoped(&r, &h, &cfg(), &rel);
    let done: Vec<&Item> = got.iter().filter(|i| i.class == Class::Person).collect();
    assert_eq!(done.len(), 1, "{got:?}");
    assert!(matches!(&done[0].action, Action::Report { command } if command == "scripts/release.sh 26.12.2"), "{done:?}");
    assert!(done[0].why.contains("26.12.2 is complete"), "{done:?}");
}
