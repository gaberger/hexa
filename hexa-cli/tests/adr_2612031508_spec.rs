//! ADR-2612031508: the supervisor writes and seals an accepted spec's tests.
//! Written from the accepted scenarios and the ADR's signatures, before the
//! code: S01-S05 and S11 here, against the domain; S06-S10, which need the
//! service end to end, in `adr_2612031508_e2e.rs`.

use hexa_core::ports::supervisor::{
    classify, guard_seal_spec, Action, AdrReading, Class, Config, Delegation, History, Readings, SpecState,
};

const ID: &str = "ADR-2612031508";

/// An accepted ADR whose spec is accepted and unsealed, gated by `gate`.
fn accepted(gate: Option<&str>) -> AdrReading {
    AdrReading {
        id: ID.into(),
        status: "accepted".into(),
        spec: SpecState::Accepted,
        gate: gate.map(str::to_string),
        units_total: 1,
        unbuilt: vec!["all".into()],
        ..Default::default()
    }
}

/// Every switch on, with a budget to spend.
fn on() -> Config {
    Config {
        budget_usd_per_day: Some(10.0),
        ..Config::default()
    }
}

fn readings(a: AdrReading) -> Readings {
    Readings {
        adrs: vec![a],
        ..Default::default()
    }
}

/// S01: Supervisor seals tests for an accepted spec with a valid gate and crate
#[test]
fn s01_an_accepted_unsealed_spec_with_a_crate_in_its_gate_is_sealed() {
    let items = classify(&readings(accepted(Some("cargo test -p hexa-cli --test x"))), &History::default(), &on());
    let seal = items.iter().find(|i| matches!(i.action, Action::SealSpec { .. }));
    assert!(
        matches!(&seal.map(|i| &i.action), Some(Action::SealSpec { adr, krate }) if adr == ID && krate == "hexa-cli"),
        "{items:?}"
    );
    assert!(
        !items.iter().any(|i| i.class == Class::Person && i.adr.as_deref() == Some(ID)),
        "the person is not asked: {items:?}"
    );
}

/// S02: Supervisor refuses to seal tests when the switch is off
#[test]
fn s02_with_the_switch_off_the_seal_is_the_persons_and_says_why() {
    let cfg = Config {
        delegate: Delegation {
            seal_spec: false,
            ..Delegation::default()
        },
        ..on()
    };
    let items = classify(&readings(accepted(Some("cargo test -p hexa-cli"))), &History::default(), &cfg);
    assert!(!items.iter().any(|i| matches!(i.action, Action::SealSpec { .. })), "{items:?}");
    let p = items.iter().find(|i| i.class == Class::Person && i.adr.as_deref() == Some(ID));
    assert!(p.is_some_and(|i| i.why.contains("seal_spec")), "names the switch: {items:?}");
}

/// S03: Guard allows sealing only when all conditions are met
#[test]
fn s03_the_guard_allows_only_when_every_condition_holds() {
    let cfg = on();
    let gate = Some("cargo test -p hexa-cli");
    assert_eq!(guard_seal_spec(&cfg, &accepted(gate)), Ok("hexa-cli".to_string()));
    let off = Config {
        delegate: Delegation {
            seal_spec: false,
            ..Delegation::default()
        },
        ..on()
    };
    let mut refused = 0;
    for (cfg, a) in [
        (off, accepted(gate)),
        (on(), AdrReading { spec: SpecState::Sealed, ..accepted(gate) }),
        (on(), AdrReading { spec: SpecState::None, ..accepted(gate) }),
        (on(), AdrReading { spec: SpecState::Drafted { complete: true, committed: true }, ..accepted(gate) }),
        (on(), accepted(None)),
        (on(), AdrReading { held_by: Some("another task".into()), ..accepted(gate) }),
    ] {
        assert!(guard_seal_spec(&cfg, &a).is_err(), "refused: {a:?}");
        refused += 1;
    }
    assert_eq!(refused, 6, "every case was checked");
}

/// S04: Guard picks the first crate from the gate
#[test]
fn s04_the_first_crate_the_gate_names_is_taken() {
    let a = accepted(Some("cargo test -p foo -p bar"));
    assert_eq!(guard_seal_spec(&on(), &a), Ok("foo".to_string()));
    let b = accepted(Some("cargo build && cargo test -p hexa-core --lib x && cargo test -p hexa-cli"));
    assert_eq!(guard_seal_spec(&on(), &b), Ok("hexa-core".to_string()));
}

/// S05: Guard refuses when the gate names no crate
#[test]
fn s05_a_gate_that_names_no_crate_is_refused_with_the_command() {
    let a = accepted(Some("hexa spec verify ADR-2612031508"));
    let r = guard_seal_spec(&on(), &a).expect_err("no crate to put the tests in");
    assert!(r.command.contains("hexa spec tests ADR-2612031508 --crate"), "{r:?}");
    assert!(r.reason.contains("crate"), "says what is missing: {r:?}");
}

/// S11: Sealing is skipped when budget is spent
#[test]
fn s11_with_todays_budget_spent_there_is_no_seal_and_the_refusal_names_the_budget() {
    let r = Readings {
        spent_today_usd: 10.0,
        ..readings(accepted(Some("cargo test -p hexa-cli")))
    };
    let items = classify(&r, &History::default(), &on());
    assert!(!items.iter().any(|i| matches!(i.action, Action::SealSpec { .. })), "{items:?}");
    let p = items.iter().find(|i| i.class == Class::Person && i.adr.as_deref() == Some(ID));
    assert!(p.is_some_and(|i| i.why.contains("budget")), "names the budget: {items:?}");
}
