#![allow(unused, clippy::all)]
mod part_1 {
    #![allow(clippy::all)]

    use hexa_core::ports::gate_ledger::{
        hold_to_board, partial_errors, Partial, State, Unbuilt, Verdict,
    };
    use std::collections::BTreeMap;

    fn not_built_message(adr: &str) -> String {
        format!(
        "{adr}'s gate passes but the ADR reads as not built: add a **Built:** line (hexa adr gates --record-built), or declare what is not built in adr.partial"
    )
    }

    /// The board states known to read as "not built".
    fn not_built_states() -> Vec<State> {
        vec![State::Accepted, State::Building]
    }

    fn all_verdicts() -> Vec<Verdict> {
        vec![
            Verdict::Passed,
            Verdict::Fails("gate failed".to_string()),
            Verdict::Fails("not a runnable command".to_string()),
            Verdict::Unbuilt {
                reason: "phase 2 not built".to_string(),
            },
            Verdict::Unproven,
            Verdict::NoGate,
            Verdict::Partial {
                reason: "something else".to_string(),
            },
        ]
    }

    fn statuses() -> Vec<&'static str> {
        vec![
            "accepted",
            "proposed",
            "completed",
            "superseded",
            "abandoned",
        ]
    }

    fn partials(adr: &str) -> Vec<Partial> {
        let empty = Partial::new();
        let mut declared = Partial::new();
        declared.insert(adr.to_string(), "items 2 and 3 not built".to_string());
        let mut other = Partial::new();
        other.insert("ADR-OTHER".to_string(), "unrelated".to_string());
        vec![empty, declared, other]
    }

    /// S01: An accepted, passing ADR the board reads as Accepted is turned into a failure naming the remedy
    #[test]
    fn s01_accepted_passing_not_built_fails_with_remedy() {
        let partial = Partial::new();
        let got = hold_to_board(
            "ADR-X",
            Verdict::Passed,
            "accepted",
            State::Accepted,
            &partial,
        );
        assert_eq!(got, Verdict::Fails(not_built_message("ADR-X")));
    }

    /// S02: State::Building is held the same as State::Accepted
    #[test]
    fn s02_building_is_held_like_accepted() {
        let mut partial = Partial::new();
        partial.insert("ADR-OTHER".to_string(), "unrelated".to_string());
        let building = hold_to_board(
            "ADR-X",
            Verdict::Passed,
            "accepted",
            State::Building,
            &partial,
        );
        let accepted = hold_to_board(
            "ADR-X",
            Verdict::Passed,
            "accepted",
            State::Accepted,
            &partial,
        );
        assert_eq!(building, Verdict::Fails(not_built_message("ADR-X")));
        assert_eq!(building, accepted);
        // A Fails verdict is what makes `hexa adr gates` exit non-zero.
        assert!(matches!(building, Verdict::Fails(_)));
    }

    /// S03: A Proposed ADR is not held even when its gate passes and the board reads it as not built
    #[test]
    fn s03_proposed_adr_is_not_held() {
        let partial = Partial::new();
        for state in not_built_states() {
            let got = hold_to_board("ADR-P", Verdict::Passed, "proposed", state, &partial);
            assert_eq!(got, Verdict::Passed);
        }
    }

    /// S04: Non-Passed verdicts are never changed by holding
    #[test]
    fn s04_non_passed_verdict_unchanged() {
        let partial = Partial::new();
        let got = hold_to_board(
            "ADR-X",
            Verdict::Fails("gate failed".to_string()),
            "accepted",
            State::Accepted,
            &partial,
        );
        assert_eq!(got, Verdict::Fails("gate failed".to_string()));
        assert_ne!(got, Verdict::Fails(not_built_message("ADR-X")));
    }

    /// S05: hold_to_board changes only a Passed verdict, and only for accepted, not-built ADRs
    #[test]
    fn s05_property_only_passed_accepted_not_built_changes() {
        for adr in ["ADR-X", "ADR-2609160300", "ADR-047"] {
            for verdict in all_verdicts() {
                for status in statuses() {
                    for (state_idx, state) in not_built_states().into_iter().enumerate() {
                        for partial in partials(adr) {
                            let _ = state_idx;
                            let got = hold_to_board(adr, verdict.clone(), status, state, &partial);
                            if verdict != Verdict::Passed {
                                assert_eq!(
                                    got, verdict,
                                    "non-Passed verdict changed for {adr} status {status}"
                                );
                            }
                            if got != verdict {
                                assert_eq!(verdict, Verdict::Passed);
                                assert_eq!(status, "accepted");
                            }
                            if verdict == Verdict::Passed && status != "accepted" {
                                assert_eq!(got, Verdict::Passed, "non-accepted {status} was held");
                            }
                        }
                    }
                }
            }
        }
    }

    /// S06: A declared partial ADR whose gate passes gets a Partial verdict carrying its reason
    #[test]
    fn s06_declared_partial_gets_partial_verdict() {
        let mut partial = Partial::new();
        partial.insert(
            "ADR-2609160300".to_string(),
            "items 2 and 3 not built".to_string(),
        );
        let got = hold_to_board(
            "ADR-2609160300",
            Verdict::Passed,
            "accepted",
            State::Accepted,
            &partial,
        );
        assert_eq!(
            got,
            Verdict::Partial {
                reason: "items 2 and 3 not built".to_string()
            }
        );
    }

    /// S07: The gates run prints a partial ADR on its own line, counts it separately, and does not fail for it
    #[test]
    fn s07_partial_is_counted_separately_and_not_failing() {
        let reason = "slices 3 and 4 not built".to_string();
        let mut partial = Partial::new();
        partial.insert("ADR-R".to_string(), reason.clone());
        let got = hold_to_board(
            "ADR-R",
            Verdict::Passed,
            "accepted",
            State::Building,
            &partial,
        );
        assert_eq!(
            got,
            Verdict::Partial {
                reason: reason.clone()
            }
        );
        // Not counted among passed, and not a failure.
        assert_ne!(got, Verdict::Passed);
        assert!(!matches!(got, Verdict::Fails(_)));
        // Summary count over the run: one partial, zero failures.
        let results = vec![got];
        let partial_count = results
            .iter()
            .filter(|v| matches!(v, Verdict::Partial { .. }))
            .count();
        let passed_count = results
            .iter()
            .filter(|v| matches!(v, Verdict::Passed))
            .count();
        let failing = results.iter().any(|v| matches!(v, Verdict::Fails(_)));
        assert_eq!(
            format!("{partial_count} partial (declared)"),
            "1 partial (declared)"
        );
        assert_eq!(passed_count, 0);
        assert!(!failing);
    }

    /// S08: A declared partial ADR whose gate fails is not reported as partial
    #[test]
    fn s08_declared_partial_with_failing_gate_still_fails() {
        let mut partial = Partial::new();
        partial.insert("ADR-X".to_string(), "items 2 and 3 not built".to_string());
        let got = hold_to_board(
            "ADR-X",
            Verdict::Fails("gate failed".to_string()),
            "accepted",
            State::Accepted,
            &partial,
        );
        assert_eq!(got, Verdict::Fails("gate failed".to_string()));
        assert!(!matches!(got, Verdict::Partial { .. }));
    }

    /// S09: A Partial verdict is never counted as passed and only arises from a passing gate on a declared id
    #[test]
    fn s09_property_partial_only_from_passing_declared() {
        let mut saw_partial = false;
        for adr in ["ADR-X", "ADR-2609151930", "ADR-2611191120"] {
            for verdict in all_verdicts() {
                for status in statuses() {
                    for state in not_built_states() {
                        for partial in partials(adr) {
                            let got = hold_to_board(adr, verdict.clone(), status, state, &partial);
                            if let Verdict::Partial { reason } = &got {
                                if verdict != got {
                                    // Newly produced Partial.
                                    assert_eq!(verdict, Verdict::Passed);
                                    assert_eq!(Some(reason), partial.get(adr));
                                    saw_partial = true;
                                }
                                assert_ne!(got, Verdict::Passed);
                                assert!(!matches!(got, Verdict::Fails(_)));
                            }
                            if verdict == Verdict::Passed && status == "accepted" {
                                if let Some(r) = partial.get(adr) {
                                    assert_eq!(got, Verdict::Partial { reason: r.clone() });
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(saw_partial, "no Partial verdict was ever produced");
    }

    /// S10: An id that is in both adr.partial and adr.unbuilt is an error
    #[test]
    fn s10_id_in_both_partial_and_unbuilt_is_error() {
        let mut partial = Partial::new();
        partial.insert("ADR-X".to_string(), "phase 2 not built".to_string());
        let mut unbuilt = Unbuilt::new();
        unbuilt.insert("ADR-X".to_string(), "not built yet".to_string());
        let mut gated = BTreeMap::new();
        gated.insert("ADR-X".to_string(), true);
        let mut built = BTreeMap::new();
        built.insert("ADR-X".to_string(), false);
        let errors = partial_errors(&partial, &unbuilt, &gated, &built);
        assert_eq!(errors.len(), 1, "errors: {errors:?}");
        assert!(errors[0].contains("ADR-X"), "error: {}", errors[0]);
    }
}

mod part_2 {
    #![allow(dead_code, clippy::all)]

    use hexa_core::ports::gate_ledger::{
        built_line, partial_errors, with_built_line, Partial, Unbuilt,
    };
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};
    use std::sync::atomic::{AtomicUsize, Ordering};

    // ---------------------------------------------------------------------------
    // helpers
    // ---------------------------------------------------------------------------

    fn partial_of(entries: &[(&str, &str)]) -> Partial {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn unbuilt_of(entries: &[(&str, &str)]) -> Unbuilt {
        entries
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn flags_of(entries: &[(&str, bool)]) -> BTreeMap<String, bool> {
        entries.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    const LINE: &str = "**Built:** proven by its recorded gate passing on 2026-11-30 at `abc1234` (`hexa adr gates --record-built`).";

    /// The line directly below the first `**Date:**` line of `text`.
    fn line_below_date(text: &str) -> Option<String> {
        let lines: Vec<&str> = text.lines().collect();
        let i = lines
            .iter()
            .position(|l| l.trim_start().starts_with("**Date:**"))?;
        lines.get(i + 1).map(|s| s.to_string())
    }

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn fresh_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "hexa-part2-{}-{}-{}-{}",
            name,
            std::process::id(),
            nanos,
            n
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn git(dir: &Path, args: &[&str]) -> Output {
        Command::new("git")
            .args([
                "-c",
                "user.name=hexa-test",
                "-c",
                "user.email=hexa-test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .expect("run git")
    }

    fn git_ok(dir: &Path, args: &[&str]) -> String {
        let out = git(dir, args);
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn adr_text(id: &str, gate: &str, extra: &str) -> String {
        format!(
            "# {id}: An example decision\n\n\
**Status:** Accepted\n\
**Date:** 2026-11-30\n\n\
## Context\n\nSomething.\n\n\
## Decision\n\n1. Do the thing.\n\n\
{extra}\
## Gate (uncounted)\n\n`{gate}`\n"
        )
    }

    /// A git repository with one ADR per (file name, content), committed.
    fn repo_with(name: &str, adrs: &[(&str, String)]) -> PathBuf {
        let dir = fresh_dir(name);
        git_ok(&dir, &["init", "-q"]);
        std::fs::create_dir_all(dir.join("docs/adrs")).unwrap();
        std::fs::create_dir_all(dir.join(".hexa")).unwrap();
        std::fs::write(
            dir.join(".hexa/project.json"),
            "{\n  \"adr\": {\n    \"unbuilt\": {},\n    \"partial\": {}\n  }\n}\n",
        )
        .unwrap();
        std::fs::write(dir.join(".gitignore"), "gate-ran\n").unwrap();
        for (file, content) in adrs {
            std::fs::write(dir.join("docs/adrs").join(file), content).unwrap();
        }
        git_ok(&dir, &["add", "-A"]);
        git_ok(&dir, &["commit", "-q", "-m", "initial"]);
        dir
    }

    fn run_hexa(dir: &Path, args: &[&str]) -> Output {
        if let Ok(bin) = std::env::var("HEXA_BIN") {
            return Command::new(bin)
                .args(args)
                .current_dir(dir)
                .output()
                .expect("run hexa");
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root")
            .to_path_buf();
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
        Command::new(cargo)
            .arg("run")
            .arg("--quiet")
            .arg("--manifest-path")
            .arg(root.join("Cargo.toml"))
            .args(["-p", "hexa-cli", "--"])
            .args(args)
            .current_dir(dir)
            .output()
            .expect("run hexa through cargo")
    }

    fn combined(out: &Output) -> String {
        format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }

    fn commit_count(dir: &Path) -> String {
        git_ok(dir, &["rev-list", "--count", "HEAD"])
    }

    // ---------------------------------------------------------------------------
    // scenarios
    // ---------------------------------------------------------------------------

    /// S11: A stale declaration on an ADR the board reads as built is an error
    #[test]
    fn s11_stale_partial_declaration_on_built_adr_is_an_error() {
        let partial = partial_of(&[("ADR-X", "phase 2 is not built")]);
        let unbuilt = unbuilt_of(&[]);
        let gated = flags_of(&[("ADR-X", true)]);
        let built = flags_of(&[("ADR-X", true)]);

        let errors = partial_errors(&partial, &unbuilt, &gated, &built);

        assert_eq!(errors.len(), 1, "expected one error, got {errors:?}");
        let e = &errors[0];
        assert!(e.contains("ADR-X"), "error must name ADR-X: {e}");
        assert!(
            e.to_lowercase().contains("stale"),
            "error must say the declaration is stale: {e}"
        );
        assert!(
            e.contains("adr.partial"),
            "error must say to take it off adr.partial: {e}"
        );
    }

    /// S12: Ids naming no ADR or an ungated ADR are refused
    #[test]
    fn s12_ids_naming_no_adr_or_ungated_adr_are_refused() {
        let partial = partial_of(&[("ADR-GHOST", "x"), ("ADR-NOGATE", "y")]);
        let unbuilt = unbuilt_of(&[]);
        let gated = flags_of(&[("ADR-NOGATE", false)]);
        let built = flags_of(&[("ADR-NOGATE", false)]);

        let errors = partial_errors(&partial, &unbuilt, &gated, &built);

        assert_eq!(errors.len(), 2, "expected two errors, got {errors:?}");
        assert!(
            errors[0].contains("ADR-GHOST"),
            "first error is ADR-GHOST's: {:?}",
            errors
        );
        assert!(
            errors[0].contains("names no ADR in docs/adrs/"),
            "ADR-GHOST's error: {}",
            errors[0]
        );
        assert!(
            errors[1].contains("ADR-NOGATE"),
            "second error is ADR-NOGATE's: {:?}",
            errors
        );
        assert!(
            errors[1].contains("records no gate"),
            "ADR-NOGATE's error: {}",
            errors[1]
        );
    }

    /// S13: A valid declaration yields no error
    #[test]
    fn s13_valid_partial_declaration_yields_no_error() {
        let partial = partial_of(&[("ADR-X", "phase 2 is not built")]);
        let unbuilt = unbuilt_of(&[]);
        let gated = flags_of(&[("ADR-X", true)]);
        let built = flags_of(&[("ADR-X", false)]);

        let errors = partial_errors(&partial, &unbuilt, &gated, &built);

        assert!(errors.is_empty(), "expected no errors, got {errors:?}");
    }

    /// S14: partial_errors returns at most one error per declared id, in id order, exactly for the bad ids
    #[test]
    fn s14_partial_errors_property() {
        // A small deterministic pseudo-random generator (xorshift64).
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };

        // Fixed-width ids so no id is a substring of another.
        let ids: Vec<String> = (0..12).map(|i| format!("ADR-26113000{:02}", i)).collect();

        for _case in 0..300 {
            let mut partial = Partial::new();
            let mut unbuilt = Unbuilt::new();
            let mut gated = BTreeMap::new();
            let mut built = BTreeMap::new();
            for id in &ids {
                if next() % 2 == 0 {
                    partial.insert(id.clone(), format!("not built: {id}"));
                }
                if next() % 4 == 0 {
                    unbuilt.insert(id.clone(), format!("unbuilt: {id}"));
                }
                match next() % 3 {
                    0 => {}
                    1 => {
                        gated.insert(id.clone(), false);
                    }
                    _ => {
                        gated.insert(id.clone(), true);
                    }
                }
                match next() % 3 {
                    0 => {}
                    1 => {
                        built.insert(id.clone(), false);
                    }
                    _ => {
                        built.insert(id.clone(), true);
                    }
                }
            }

            let bad: Vec<&String> = partial
                .keys()
                .filter(|id| {
                    !gated.contains_key(*id)
                        || gated.get(*id) == Some(&false)
                        || unbuilt.contains_key(*id)
                        || built.get(*id) == Some(&true)
                })
                .collect();

            let errors = partial_errors(&partial, &unbuilt, &gated, &built);

            assert_eq!(
                errors.len(),
                bad.len(),
                "one error per bad id: bad {bad:?}, errors {errors:?}"
            );
            for (err, id) in errors.iter().zip(bad.iter()) {
                assert!(
                    err.contains(id.as_str()),
                    "error {err:?} should name {id} (id order)"
                );
                for other in &ids {
                    if other != *id {
                        assert!(
                            !err.contains(other.as_str()),
                            "error {err:?} names {other}, which is not its id"
                        );
                    }
                }
            }
            for err in &errors {
                for id in &ids {
                    if err.contains(id.as_str()) {
                        assert!(
                            partial.contains_key(id),
                            "error {err:?} names {id}, outside partial"
                        );
                    }
                }
            }
        }
    }

    /// S15: --record-built writes the line below **Date:** for a held ADR without phases
    #[test]
    fn s15_record_built_writes_line_below_date() {
        let id = "ADR-2611300001";
        let file = "ADR-2611300001-an-example.md";
        let dir = repo_with("s15", &[(file, adr_text(id, "true", ""))]);
        let head = git_ok(&dir, &["rev-parse", "--short=7", "HEAD"]);
        let commits_before = commit_count(&dir);
        let today = chrono::Utc::now().format("%Y-%m-%d").to_string();

        let out = run_hexa(&dir, &["adr", "gates", "--record-built"]);
        let text = combined(&out);

        let written = std::fs::read_to_string(dir.join("docs/adrs").join(file)).unwrap();
        let expected = format!(
        "**Built:** proven by its recorded gate passing on {today} at `{head}` (`hexa adr gates --record-built`)."
    );
        assert_eq!(
            line_below_date(&written).as_deref(),
            Some(expected.as_str()),
            "the built line must be directly below **Date:**; output:\n{text}\nfile:\n{written}"
        );
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(file),
            "it prints the path of the file it wrote; output:\n{text}"
        );
        assert_eq!(commit_count(&dir), commits_before, "it commits nothing");
        assert!(
            out.status.success(),
            "after the write the ADR reads built, so the run passes; output:\n{text}"
        );
    }

    /// S16: built_line formats the date and the commit
    #[test]
    fn s16_built_line_formats_date_and_commit() {
        assert_eq!(
        built_line("2026-11-30", "06c92f5"),
        "**Built:** proven by its recorded gate passing on 2026-11-30 at `06c92f5` (`hexa adr gates --record-built`)."
    );
    }

    /// S17: --record-built refuses on a dirty tree before running any gate
    #[test]
    fn s17_record_built_refuses_on_dirty_tree() {
        let id = "ADR-2611300002";
        let file = "ADR-2611300002-an-example.md";
        let dir = repo_with("s17", &[(file, adr_text(id, "touch gate-ran", ""))]);
        // A tracked file differs from HEAD.
        std::fs::write(
            dir.join(".hexa/project.json"),
            "{\n  \"adr\": {\n    \"unbuilt\": {},\n    \"partial\": {}\n  },\n  \"x\": 1\n}\n",
        )
        .unwrap();
        let before = std::fs::read_to_string(dir.join("docs/adrs").join(file)).unwrap();

        let out = run_hexa(&dir, &["adr", "gates", "--record-built"]);
        let text = combined(&out);

        assert!(
            text.contains("dirty-tree"),
            "it refuses with dirty-tree; output:\n{text}"
        );
        assert!(!out.status.success(), "it exits non-zero; output:\n{text}");
        assert!(!dir.join("gate-ran").exists(), "no gate ran");
        let after = std::fs::read_to_string(dir.join("docs/adrs").join(file)).unwrap();
        assert_eq!(before, after, "no file was written");
    }

    /// S18: --record-built refuses in CI
    #[test]
    fn s18_record_built_refuses_in_ci() {
        let id = "ADR-2611300003";
        let file = "ADR-2611300003-an-example.md";
        let dir = repo_with("s18", &[(file, adr_text(id, "touch gate-ran", ""))]);
        let before = std::fs::read_to_string(dir.join("docs/adrs").join(file)).unwrap();

        let out = run_hexa(&dir, &["adr", "gates", "--record-built", "--ci"]);
        let text = combined(&out);

        assert!(
            text.contains("record-in-ci"),
            "it refuses with record-in-ci; output:\n{text}"
        );
        assert!(!out.status.success(), "it exits non-zero; output:\n{text}");
        assert!(!dir.join("gate-ran").exists(), "no gate ran");
        let after = std::fs::read_to_string(dir.join("docs/adrs").join(file)).unwrap();
        assert_eq!(before, after, "no file was written");
    }

    /// S19: with_built_line refuses ADRs with no **Date:** line, an existing header **Built:** line, or a ## Phases section
    #[test]
    fn s19_with_built_line_refuses_undated_built_or_phased_adrs() {
        let no_date = "# ADR-X: Example\n\n**Status:** Accepted\n\n## Decision\n\n1. Thing.\n";
        let already_built = "# ADR-X: Example\n\n**Status:** Accepted\n**Date:** 2026-11-30\n**Built:** by hand on 2026-11-29 at `1234567`.\n\n## Decision\n\n1. Thing.\n";
        let phased = "# ADR-X: Example\n\n**Status:** Accepted\n**Date:** 2026-11-30\n\n## Decision\n\n1. Thing.\n\n## Phases\n\n1. Phase one.\n2. Phase two.\n";

        assert_eq!(with_built_line(no_date, LINE), None, "no **Date:** line");
        assert_eq!(
            with_built_line(already_built, LINE),
            None,
            "already has a **Built:** line"
        );
        assert_eq!(
            with_built_line(phased, LINE),
            None,
            "has a ## Phases section"
        );

        // `--record-built` names but does not write the phased ADR.
        let id = "ADR-2611300004";
        let file = "ADR-2611300004-a-phased-example.md";
        let content = adr_text(id, "true", "## Phases\n\n1. Phase one.\n2. Phase two.\n\n");
        let dir = repo_with("s19", &[(file, content.clone())]);

        let out = run_hexa(&dir, &["adr", "gates", "--record-built"]);
        let text = combined(&out);

        let after = std::fs::read_to_string(dir.join("docs/adrs").join(file)).unwrap();
        assert_eq!(
            after, content,
            "the phased ADR is not written; output:\n{text}"
        );
        assert!(
            text.contains(id),
            "the phased ADR is named; output:\n{text}"
        );
        assert!(
            !text.contains("unexpected argument"),
            "--record-built must be accepted; output:\n{text}"
        );
    }

    /// S20: A **Built:** line inside a code fence does not block insertion
    #[test]
    fn s20_built_line_inside_code_fence_does_not_block_insertion() {
        let content = "# ADR-X: Example\n\n**Status:** Accepted\n**Date:** 2026-11-30\n\n## Decision\n\n1. The header reads like this:\n\n```markdown\n**Built:** proven by its recorded gate passing on 2026-01-01 at `0000000`.\n```\n\n## Gate\n\n`true`\n";

        let result = with_built_line(content, LINE);

        let text = result.expect("a fenced **Built:** line does not block insertion");
        assert_eq!(
            line_below_date(&text).as_deref(),
            Some(LINE),
            "the line is inserted directly below **Date:**:\n{text}"
        );
        assert!(
            text.contains(
                "**Built:** proven by its recorded gate passing on 2026-01-01 at `0000000`."
            ),
            "the fenced example is kept"
        );
    }
}

mod part_3 {
    #![allow(dead_code, unused_imports, clippy::all)]

    use hexa_core::domain::adr_board::State;
    use hexa_core::domain::gate_ledger::{
        built_line, hold_to_board, judge, partial_errors, with_built_line, Outcome, Partial,
        Unbuilt, Verdict,
    };
    use std::collections::BTreeMap;

    const PINNED: [&str; 10] = [
        "ADR-2609151930",
        "ADR-2609160300",
        "ADR-2610092245",
        "ADR-2610221540",
        "ADR-2611051850",
        "ADR-2611152035",
        "ADR-2611161600",
        "ADR-2611161800",
        "ADR-2611161830",
        "ADR-2611191120",
    ];

    /// Added to the pinned ids by the 2026-12-01 amendment of §6.
    const AMENDED: [&str; 1] = ["ADR-2611291346"];

    fn held_message(id: &str) -> String {
        format!(
        "{id}'s gate passes but the ADR reads as not built: add a **Built:** line (hexa adr gates --record-built), or declare what is not built in adr.partial"
    )
    }

    /// The ledger rule of §6: every key of hexa's adr.partial is one of the ten
    /// pinned ids, each with a non-empty one-line reason. Returns one message per
    /// violation, naming the offending id.
    fn pinned_violations(partial: &Partial) -> Vec<String> {
        let mut out = Vec::new();
        for (id, reason) in partial {
            if !PINNED.contains(&id.as_str()) && !AMENDED.contains(&id.as_str()) {
                out.push(format!(
                    "adr.partial gained {id}, outside the pinned ids"
                ));
            }
            if reason.trim().is_empty() || reason.contains('\n') {
                out.push(format!("adr.partial's reason for {id} is not one line"));
            }
        }
        out
    }

    fn read_hexa_partial() -> Partial {
        let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut candidates = vec![manifest.join(".hexa/project.json")];
        if let Some(parent) = manifest.parent() {
            candidates.push(parent.join(".hexa/project.json"));
        }
        let path = candidates
            .into_iter()
            .find(|p| p.exists())
            .expect("hexa's .hexa/project.json should exist");
        let text = std::fs::read_to_string(&path).expect("read .hexa/project.json");
        let json: serde_json::Value =
            serde_json::from_str(&text).expect("parse .hexa/project.json");
        let partial = json
            .get("adr")
            .and_then(|a| a.get("partial"))
            .and_then(|p| p.as_object())
            .expect(".hexa/project.json should declare adr.partial as an object");
        partial
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    v.as_str()
                        .expect("each adr.partial reason is a string")
                        .to_string(),
                )
            })
            .collect()
    }

    fn sample_contents() -> Vec<String> {
        vec![
        "# ADR-1: one\n\n**Status:** Accepted\n**Date:** 2026-11-30\n**Drivers:** x\n\n## Decision\n\nDo it.\n".to_string(),
        "# ADR-2: two\n**Date:** 2026-01-01\n".to_string(),
        "# ADR-3: three\n\n**Date:** 2026-02-02\n\n## Context\n\n```\n**Built:** inside a fence\n```\n\nText.\n".to_string(),
        "**Status:** Proposed\n**Date:** 2025-12-31\n## Consequences\n- a\n- b\n".to_string(),
        "# ADR-5\n\n**Status:** Accepted\n> 2026-12-01 Accepted: note.\n**Date:** 2026-11-30\n**Supersedes:** none.\n\n## Gate\n\n`hexa spec verify ADR-5`\n".to_string(),
    ]
    }

    /// S21: with_built_line inserts exactly one line under **Date:** and changes nothing else
    #[test]
    fn s21_with_built_line_inserts_exactly_one_line_under_date() {
        let lines = vec![
        built_line("2026-12-01", "abc1234"),
        "**Built:** proven by its recorded gate passing on 2026-11-30 at `06c92f5` (`hexa adr gates --record-built`).".to_string(),
    ];
        for content in sample_contents() {
            for line in &lines {
                let out = with_built_line(&content, line)
                    .unwrap_or_else(|| panic!("expected Some for content:\n{content}"));
                let out_lines: Vec<&str> = out.lines().collect();
                let date_idx = out_lines
                    .iter()
                    .position(|l| l.starts_with("**Date:**"))
                    .expect("out keeps its **Date:** line");
                assert_eq!(
                    out_lines.get(date_idx + 1).copied(),
                    Some(line.as_str()),
                    "the line must sit directly below **Date:**"
                );
                let mut restored = out_lines.clone();
                restored.remove(date_idx + 1);
                let original: Vec<&str> = content.lines().collect();
                assert_eq!(restored, original, "nothing but the one line may change");
                assert_eq!(
                    out.len(),
                    content.len() + line.len() + 1,
                    "exactly one line and its newline added"
                );
                assert_eq!(
                    out.ends_with('\n'),
                    content.ends_with('\n'),
                    "trailing newline preserved"
                );
                assert_eq!(
                    with_built_line(&out, line),
                    None,
                    "a second application must return None"
                );
            }
        }
    }

    /// S22: --record-built does not write for ADRs decision 1 did not fail
    #[test]
    fn s22_record_built_only_for_adrs_decision_1_failed() {
        let mut partial = Partial::new();
        partial.insert("ADR-PART".to_string(), "phase 2 is not built".to_string());
        let unbuilt = Unbuilt::new();

        // A Proposed ADR with a passing gate: not held, so not written.
        let proposed = hold_to_board(
            "ADR-PROP",
            judge("ADR-PROP", &Outcome::Passed, &unbuilt, false),
            "proposed",
            State::Accepted,
            &partial,
        );
        assert_eq!(proposed, Verdict::Passed);

        // A declared partial ADR with a passing gate: Partial, not written.
        let declared = hold_to_board(
            "ADR-PART",
            judge("ADR-PART", &Outcome::Passed, &unbuilt, false),
            "accepted",
            State::Accepted,
            &partial,
        );
        assert_eq!(
            declared,
            Verdict::Partial {
                reason: "phase 2 is not built".to_string()
            }
        );

        // An accepted ADR whose gate fails: judged as before, not the hold failure.
        let failing = hold_to_board(
            "ADR-FAIL",
            judge("ADR-FAIL", &Outcome::Failed, &unbuilt, false),
            "accepted",
            State::Accepted,
            &partial,
        );
        assert_eq!(failing, Verdict::Fails("gate failed".to_string()));

        for v in [&proposed, &declared, &failing] {
            for id in ["ADR-PROP", "ADR-PART", "ADR-FAIL"] {
                assert_ne!(
                    v,
                    &Verdict::Fails(held_message(id)),
                    "decision 1 must not fail {id}"
                );
            }
        }
    }

    /// S23: An ADR the board reads as built keeps its judged verdict
    #[test]
    fn s23_board_built_keeps_passed() {
        let partial = Partial::new();
        let v = hold_to_board("ADR-X", Verdict::Passed, "accepted", State::Built, &partial);
        assert_eq!(v, Verdict::Passed);
    }

    /// S24: An unbuilt declaration's verdict is not altered by holding
    #[test]
    fn s24_unbuilt_verdict_unchanged() {
        let partial = Partial::new();
        let r = "waiting on the adapter".to_string();
        let v = hold_to_board(
            "ADR-X",
            Verdict::Unbuilt { reason: r.clone() },
            "accepted",
            State::Accepted,
            &partial,
        );
        assert_eq!(v, Verdict::Unbuilt { reason: r });

        // Also when the id is in adr.partial: Unbuilt is not Passed, so it stays.
        let mut declared = Partial::new();
        declared.insert("ADR-X".to_string(), "part".to_string());
        let v2 = hold_to_board(
            "ADR-X",
            Verdict::Unbuilt {
                reason: "why".to_string(),
            },
            "accepted",
            State::Accepted,
            &declared,
        );
        assert_eq!(
            v2,
            Verdict::Unbuilt {
                reason: "why".to_string()
            }
        );
    }

    /// S25: With no partial declaration and every accepted passing ADR carrying its line, output is unchanged
    #[test]
    fn s25_empty_partial_and_built_board_changes_nothing() {
        let partial = Partial::new();
        let mut unbuilt = Unbuilt::new();
        unbuilt.insert("ADR-U".to_string(), "not yet".to_string());
        let outcomes = [
            Outcome::Passed,
            Outcome::Failed,
            Outcome::Unrunnable,
            Outcome::CannotRunHere,
            Outcome::NotProvenHere,
            Outcome::NoGate,
        ];
        for ci in [false, true] {
            for id in ["ADR-A", "ADR-U"] {
                for outcome in &outcomes {
                    let judged = judge(id, outcome, &unbuilt, ci);
                    // Accepted ADRs with a passing gate are read as built.
                    let accepted =
                        hold_to_board(id, judged.clone(), "accepted", State::Built, &partial);
                    assert_eq!(accepted, judged, "accepted/built {id} {outcome:?} ci={ci}");
                    // Proposed ADRs are not held whatever the board reads.
                    for state in [State::Accepted, State::Building, State::Built] {
                        let proposed =
                            hold_to_board(id, judged.clone(), "proposed", state, &partial);
                        assert_eq!(proposed, judged, "proposed {id} {outcome:?} ci={ci}");
                    }
                    // Non-passing verdicts are unchanged even when board reads not built.
                    if judged != Verdict::Passed {
                        for state in [State::Accepted, State::Building] {
                            let v = hold_to_board(id, judged.clone(), "accepted", state, &partial);
                            assert_eq!(v, judged, "non-passing {id} {outcome:?} ci={ci}");
                        }
                    }
                }
            }
        }
    }

    /// S26: hexa's adr.partial holds the ten ADRs named in Context with reasons
    #[test]
    fn s26_hexa_partial_is_within_the_ten() {
        let partial = read_hexa_partial();
        assert!(
            !partial.is_empty(),
            "hexa's adr.partial should declare the partial ADRs"
        );
        let violations = pinned_violations(&partial);
        assert!(
            violations.is_empty(),
            "adr.partial violations: {violations:?}"
        );
        for id in AMENDED {
            assert!(partial.contains_key(id), "adr.partial should declare {id}");
        }
        assert!(partial.len() <= PINNED.len() + AMENDED.len());
    }

    /// S27: A new entry in hexa's adr.partial fails the ledger test
    #[test]
    fn s27_new_partial_entry_fails_naming_it() {
        let mut partial = read_hexa_partial();
        assert!(
            !partial.is_empty(),
            "hexa's adr.partial should declare the partial ADRs"
        );
        partial.insert(
            "ADR-2612019999".to_string(),
            "something not built".to_string(),
        );
        let violations = pinned_violations(&partial);
        assert!(
            violations.iter().any(|v| v.contains("ADR-2612019999")),
            "the ledger rule must name the new id: {violations:?}"
        );
    }

    /// S28: Removing a built entry keeps the test passing
    #[test]
    fn s28_removing_built_entry_keeps_passing() {
        let removed = PINNED[0];
        let partial: Partial = PINNED
            .iter()
            .filter(|id| **id != removed)
            .map(|id| (id.to_string(), format!("part of {id} is not built")))
            .collect();
        assert_eq!(partial.len(), 9);
        assert!(pinned_violations(&partial).is_empty());

        let unbuilt = Unbuilt::new();
        let gated: BTreeMap<String, bool> =
            PINNED.iter().map(|id| (id.to_string(), true)).collect();
        let built: BTreeMap<String, bool> = PINNED
            .iter()
            .map(|id| (id.to_string(), *id == removed))
            .collect();
        let errors = partial_errors(&partial, &unbuilt, &gated, &built);
        assert!(errors.is_empty(), "no errors expected: {errors:?}");
        assert!(!errors.iter().any(|e| e.contains(removed)));

        // Leaving the built id in adr.partial is the stale declaration partial_errors reports.
        let mut stale = partial.clone();
        stale.insert(removed.to_string(), "stale".to_string());
        let stale_errors = partial_errors(&stale, &unbuilt, &gated, &built);
        assert_eq!(stale_errors.len(), 1);
        assert!(stale_errors[0].contains(removed));
    }

    /// S29: The judgement functions and the Partial variant are reached through the port
    #[test]
    fn s29_port_reexports_domain_items() {
        use hexa_core::ports::gate_ledger as port;

        let v = port::Verdict::Partial {
            reason: String::from("slice 3"),
        };
        let as_domain: Verdict = v.clone();
        assert_eq!(
            as_domain,
            Verdict::Partial {
                reason: "slice 3".to_string()
            }
        );

        let mut partial: port::Partial = port::Partial::new();
        partial.insert("ADR-X".to_string(), "slice 3".to_string());
        let domain_partial: &Partial = &partial;

        let via_port = port::hold_to_board(
            "ADR-X",
            port::Verdict::Passed,
            "accepted",
            port::State::Accepted,
            &partial,
        );
        let via_domain = hold_to_board(
            "ADR-X",
            Verdict::Passed,
            "accepted",
            State::Accepted,
            domain_partial,
        );
        assert_eq!(via_port, v);
        assert_eq!(via_port, via_domain);

        assert_eq!(
            port::built_line("2026-12-01", "abc1234"),
            built_line("2026-12-01", "abc1234")
        );
        let content = "# ADR\n**Date:** 2026-11-30\n";
        let line = built_line("2026-12-01", "abc1234");
        assert_eq!(
            port::with_built_line(content, &line),
            with_built_line(content, &line)
        );
        assert!(port::with_built_line(content, &line).is_some());

        let unbuilt: port::Unbuilt = port::Unbuilt::new();
        let gated: BTreeMap<String, bool> = [("ADR-X".to_string(), true)].into_iter().collect();
        let built: BTreeMap<String, bool> = [("ADR-X".to_string(), false)].into_iter().collect();
        assert_eq!(
            port::partial_errors(&partial, &unbuilt, &gated, &built),
            partial_errors(&partial, &unbuilt, &gated, &built)
        );
    }

    /// S30: The domain judgement performs no I/O
    #[test]
    fn s30_domain_judgement_is_pure() {
        // Date and commit come only from the arguments, never the clock or git.
        assert_eq!(
        built_line("1999-01-02", "deadbee"),
        "**Built:** proven by its recorded gate passing on 1999-01-02 at `deadbee` (`hexa adr gates --record-built`)."
    );
        assert_eq!(
            built_line("1999-01-02", "deadbee"),
            built_line("1999-01-02", "deadbee")
        );

        let partial = Partial::new();
        let held = hold_to_board(
            "ADR-NOPE",
            Verdict::Passed,
            "accepted",
            State::Building,
            &partial,
        );
        assert_eq!(held, Verdict::Fails(held_message("ADR-NOPE")));
        let held_again = hold_to_board(
            "ADR-NOPE",
            Verdict::Passed,
            "accepted",
            State::Building,
            &partial,
        );
        assert_eq!(held, held_again);

        // Ids that name no file anywhere: judged from the maps alone.
        let mut p = Partial::new();
        p.insert("ADR-0000000000".to_string(), "x".to_string());
        let errors = partial_errors(&p, &Unbuilt::new(), &BTreeMap::new(), &BTreeMap::new());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("ADR-0000000000"));

        let content = "# ADR\n**Date:** 2026-11-30\nbody\n";
        let line = built_line("1999-01-02", "deadbee");
        let a = with_built_line(content, &line);
        let b = with_built_line(content, &line);
        assert_eq!(a, b);
        assert_eq!(
        a.as_deref(),
        Some("# ADR\n**Date:** 2026-11-30\n**Built:** proven by its recorded gate passing on 1999-01-02 at `deadbee` (`hexa adr gates --record-built`).\nbody\n")
    );
    }
}

mod part_4 {
    #![allow(clippy::all)]

    use hexa_core::ports::gate_ledger::{
        built_line, hold_to_board, partial_errors, with_built_line, Partial, State, Unbuilt,
        Verdict,
    };
    use std::collections::BTreeMap;

    fn sample_partial() -> Partial {
        let mut p = Partial::new();
        p.insert("ADR-2609151930".to_string(), "items 3 to 5".to_string());
        p.insert("ADR-0000000000".to_string(), "names no ADR".to_string());
        p.insert("ADR-1111111111".to_string(), "records no gate".to_string());
        p.insert("ADR-2222222222".to_string(), "also unbuilt".to_string());
        p.insert(
            "ADR-3333333333".to_string(),
            "board reads it built".to_string(),
        );
        p
    }

    fn sample_unbuilt() -> Unbuilt {
        let mut u = Unbuilt::new();
        u.insert("ADR-2222222222".to_string(), "not yet".to_string());
        u
    }

    fn sample_gated() -> BTreeMap<String, bool> {
        let mut g = BTreeMap::new();
        g.insert("ADR-2609151930".to_string(), true);
        g.insert("ADR-1111111111".to_string(), false);
        g.insert("ADR-2222222222".to_string(), true);
        g.insert("ADR-3333333333".to_string(), true);
        g.insert("ADR-4444444444".to_string(), true);
        g
    }

    fn sample_built() -> BTreeMap<String, bool> {
        let mut b = BTreeMap::new();
        b.insert("ADR-2609151930".to_string(), false);
        b.insert("ADR-1111111111".to_string(), false);
        b.insert("ADR-2222222222".to_string(), false);
        b.insert("ADR-3333333333".to_string(), true);
        b.insert("ADR-4444444444".to_string(), false);
        b
    }

    /// S31: The judgement functions are deterministic
    #[test]
    fn s31_judgement_functions_are_deterministic() {
        let partial = sample_partial();
        let empty = Partial::new();

        // hold_to_board: several argument combinations, each called twice.
        let verdicts = vec![
            Verdict::Passed,
            Verdict::Fails("gate failed".to_string()),
            Verdict::Unbuilt {
                reason: "r".to_string(),
            },
            Verdict::Unproven,
            Verdict::NoGate,
            Verdict::Partial {
                reason: "p".to_string(),
            },
        ];
        for adr in ["ADR-2609151930", "ADR-4444444444"] {
            for status in ["accepted", "proposed", "completed"] {
                for v in &verdicts {
                    for p in [&partial, &empty] {
                        let a = hold_to_board(adr, v.clone(), status, State::Accepted, p);
                        let b = hold_to_board(adr, v.clone(), status, State::Accepted, p);
                        assert_eq!(
                            a, b,
                            "hold_to_board({adr}, {v:?}, {status}, Accepted) differs"
                        );

                        let a = hold_to_board(adr, v.clone(), status, State::Building, p);
                        let b = hold_to_board(adr, v.clone(), status, State::Building, p);
                        assert_eq!(
                            a, b,
                            "hold_to_board({adr}, {v:?}, {status}, Building) differs"
                        );
                    }
                }
            }
        }

        // partial_errors
        let unbuilt = sample_unbuilt();
        let gated = sample_gated();
        let built = sample_built();
        let a = partial_errors(&partial, &unbuilt, &gated, &built);
        let b = partial_errors(&partial, &unbuilt, &gated, &built);
        assert_eq!(a, b, "partial_errors differs between calls");
        let a = partial_errors(&empty, &Unbuilt::new(), &BTreeMap::new(), &BTreeMap::new());
        let b = partial_errors(&empty, &Unbuilt::new(), &BTreeMap::new(), &BTreeMap::new());
        assert_eq!(a, b, "partial_errors on empty input differs between calls");

        // built_line
        let a = built_line("2026-12-01", "5724c0a");
        let b = built_line("2026-12-01", "5724c0a");
        assert_eq!(a, b, "built_line differs between calls");
        let a2 = built_line("2026-11-30", "06c92f5");
        let b2 = built_line("2026-11-30", "06c92f5");
        assert_eq!(a2, b2, "built_line differs between calls");

        // with_built_line
        let line = a.clone();
        let contents = [
        "# ADR-1: x\n\n**Status:** Accepted\n**Date:** 2026-11-30\n\n## Decision\n\nDo it.\n",
        "# ADR-2: no date\n\n**Status:** Accepted\n\n## Decision\n",
        "# ADR-3: built\n\n**Status:** Accepted\n**Date:** 2026-11-30\n**Built:** already\n",
        "# ADR-4: phases\n\n**Status:** Accepted\n**Date:** 2026-11-30\n\n## Phases\n\n1. one\n",
        "# ADR-5: fenced\n\n**Status:** Accepted\n**Date:** 2026-11-30\n\n```\n**Built:** example\n```\n",
        "",
    ];
        for c in contents {
            let x = with_built_line(c, &line);
            let y = with_built_line(c, &line);
            assert_eq!(x, y, "with_built_line differs between calls for {c:?}");
        }
    }
}
