//! ADR-2612031602: a release is the set of ADRs that name it, and it ships
//! when they are done. Written from the accepted scenarios and the ADR's
//! signatures, before the code: the domain (S01-S04, S15, S17, S24). The
//! verbs, the supervisor and `hexa go` are in `adr_2612031602_e2e.rs`.

use hexa_core::ports::release_scope::{open_release, parse_version, release_of, scope, unscheduled_plans, ScopedAdr, Version, WorkplanFacts};

fn v(s: &str) -> Version {
    let p: Vec<u32> = s.split('.').map(|x| x.parse().unwrap()).collect();
    Version { major: p[0], minor: p[1], patch: p[2] }
}

/// S01: An ADR with the header line `**Release:** 26.12.2` names 26.12.2.
#[test]
fn s01_the_release_header_line_is_read() {
    let adr = "# ADR-1: X\n\n**Status:** Accepted\n**Date:** 2026-12-03\n**Release:** 26.12.2\n\n## Decision\n\n1. **X.** Y.\n";
    assert_eq!(release_of(adr), Some(v("26.12.2")));
    assert_eq!(parse_version("v26.12.2"), Some(v("26.12.2")));
}

/// S02: An ADR with no `**Release:**` line is unscheduled. A body that only
/// mentions the format, or a malformed version, names no release.
#[test]
fn s02_no_release_line_names_no_release() {
    assert_eq!(release_of("# ADR-1: X\n\n**Status:** Accepted\n"), None);
    assert_eq!(release_of("# ADR-1: X\n\n1. The line is `**Release:** <YY.M.N>`.\n"), None, "a mention in the body");
    assert_eq!(release_of("# ADR-1: X\n\n**Release:** next\n"), None, "not a version");
    // The same ADR with the line at the margin does name one: the absence is what decides.
    assert_eq!(release_of("# ADR-1: X\n\n**Status:** Accepted\n**Release:** 26.12.3\n"), Some(v("26.12.3")));
}

/// S03: Named [26.12.1, 26.12.2, 26.12.3], latest tag 26.12.1: open is 26.12.2.
#[test]
fn s03_the_open_release_is_the_lowest_named_above_the_tag() {
    let named = [v("26.12.3"), v("26.12.1"), v("26.12.2")];
    assert_eq!(open_release(&named, Some(&v("26.12.1"))), Some(v("26.12.2")));
}

/// S04: Named [26.12.1, 26.12.2], latest tag 26.12.2: none is open.
#[test]
fn s04_no_release_is_open_when_every_named_one_is_tagged() {
    assert_eq!(open_release(&[v("26.12.1"), v("26.12.2")], Some(&v("26.12.2"))), None);
    // One tag earlier, the same names leave 26.12.2 open: the tag is what decides.
    assert_eq!(open_release(&[v("26.12.1"), v("26.12.2")], Some(&v("26.12.1"))), Some(v("26.12.2")));
}

/// S15: For any named versions and tag, the smallest version above the tag, or None.
#[test]
fn s15_open_release_is_the_smallest_above_the_tag_for_any_input() {
    let all: Vec<Version> = (0..3).flat_map(|m| (0..3).map(move |p| Version { major: 26, minor: 11 + m, patch: p })).collect();
    let mut checked = 0;
    for mask in 0u32..(1 << all.len()) {
        let named: Vec<Version> = all.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0).map(|(_, x)| *x).collect();
        for tag in std::iter::once(None).chain(all.iter().map(Some)) {
            let want = named.iter().filter(|x| tag.is_none_or(|t| *x > t)).min().copied();
            assert_eq!(open_release(&named, tag), want, "named {named:?}, tag {tag:?}");
            checked += 1;
        }
    }
    assert_eq!(checked, 512 * 10);
}

fn adr(id: &str, release: Option<&str>, done: bool) -> ScopedAdr {
    ScopedAdr {
        id: id.into(),
        title: format!("{id} title"),
        release: release.map(v),
        done,
        missing: if done { vec![] } else { vec!["its spec has pending scenarios".into()] },
        next: if done { String::new() } else { format!("hexa spec verify {id}") },
        deferred_from: vec![],
    }
}

/// S17: Every ADR naming V is in exactly one of done or open; no other ADR is
/// in either; an ADR deferred from V is listed as deferred.
#[test]
fn s17_a_release_holds_exactly_the_adrs_that_name_it() {
    let r = v("26.12.2");
    let mut later = adr("ADR-5", Some("26.12.3"), false);
    later.deferred_from = vec![r];
    let adrs = vec![
        adr("ADR-1", Some("26.12.2"), true),
        adr("ADR-2", Some("26.12.2"), false),
        adr("ADR-3", Some("26.12.3"), true),
        adr("ADR-4", None, false),
        later,
    ];
    let s = scope(&r, &adrs, &[]);
    assert_eq!(s.release, r);
    assert_eq!(s.done, vec!["ADR-1".to_string()]);
    assert_eq!(s.open.iter().map(|o| o.adr.as_str()).collect::<Vec<_>>(), ["ADR-2"]);
    assert_eq!(s.open[0].command, "hexa spec verify ADR-2", "the open item names the command that closes it");
    assert_eq!(s.deferred, vec!["ADR-5".to_string()]);
    // Every combination of release and done over three ADRs.
    let rel = [None, Some("26.12.2"), Some("26.12.3")];
    for a in rel {
        for b in rel {
            for done in [false, true] {
                let adrs = vec![adr("A", a, done), adr("B", b, !done)];
                let s = scope(&r, &adrs, &[]);
                for x in &adrs {
                    let named = x.release == Some(r);
                    let in_done = s.done.contains(&x.id);
                    let in_open = s.open.iter().any(|o| o.adr == x.id);
                    assert_eq!(in_done as u8 + in_open as u8, named as u8, "{x:?} in {s:?}");
                }
            }
        }
    }
}

/// S24: A workplan's open phases count against exactly the release its ADR
/// names, and against none when its ADR names none or it names no ADR.
#[test]
fn s24_a_workplan_counts_against_its_adrs_release_only() {
    let r = v("26.12.2");
    let adrs = vec![adr("ADR-1", Some("26.12.2"), true), adr("ADR-2", Some("26.12.3"), true), adr("ADR-3", None, true)];
    let plan = |id: &str, a: Option<&str>| WorkplanFacts { id: id.into(), adr: a.map(str::to_string), open_phases: vec!["P2".into()] };
    let plans = vec![plan("wp-1", Some("ADR-1")), plan("wp-2", Some("ADR-2")), plan("wp-3", Some("ADR-3")), plan("wp-4", None)];
    let s = scope(&r, &adrs, &plans);
    assert!(s.done.is_empty(), "ADR-1 is held open by its workplan: {s:?}");
    let o = s.open.iter().find(|o| o.adr == "ADR-1").unwrap_or_else(|| panic!("{s:?}"));
    assert!(o.missing.iter().any(|m| m.contains("P2") && m.contains("wp-1")), "names the phase: {o:?}");
    assert!(o.command.contains("hexa plan reconcile"), "{o:?}");
    assert_eq!(s.open.len(), 1, "no other workplan counts against 26.12.2: {s:?}");
    let s3 = scope(&v("26.12.3"), &adrs, &plans);
    assert_eq!(s3.open.iter().map(|o| o.adr.as_str()).collect::<Vec<_>>(), ["ADR-2"]);
    let mut un = unscheduled_plans(&adrs, &plans);
    un.sort();
    assert_eq!(un, ["wp-3", "wp-4"]);
}
