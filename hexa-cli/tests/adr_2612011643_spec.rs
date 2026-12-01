#![allow(unused, clippy::all)]
mod part_1 {
    #![allow(dead_code, unused_imports, clippy::all)]

    //! Batch 1 of ADR-2612011643's scenarios (S01 to S10).
    //!
    //! These tests drive the `hexa` binary in scratch git repositories. The crate's
    //! public signatures were not given for this batch, so every test goes through
    //! the CLI. Where the ADR does not fix a layout or a flag, the guess is held in
    //! one constant or helper below so it can be adjusted in one place:
    //!
    //! * ADR files live in `docs/adrs/ADR-<id>-<slug>.md` (`ADR_DIR`).
    //! * Spec files live in `.hexa/specs/ADR-<id>.json` (`SPEC_DIR`).
    //! * Session memory is `.hexa/memory.jsonl` in a checkout (ADR §2).
    //! * Output is JSON when stdout is not a terminal (ADR §8).
    //! * The drafter's model output is replaced by a fixture file named in
    //!   `HEXA_DRAFT_FIXTURE`, so a test needs no model.

    use serde_json::{json, Value};
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    const ADR_ID: &str = "ADR-2612011700";
    const ADR_DIR: &str = "docs/adrs";
    const SPEC_DIR: &str = ".hexa/specs";
    const MEMORY: &str = ".hexa/memory.jsonl";

    // ---------------------------------------------------------------- helpers

    /// A scratch repository: a main checkout on `main`, plus a home directory.
    struct Repo {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        main: PathBuf,
        home: PathBuf,
    }

    fn git(dir: &Path, args: &[&str]) -> Output {
        let out = Command::new("git")
            .current_dir(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "test lead")
            .env("GIT_AUTHOR_EMAIL", "lead@example.invalid")
            .env("GIT_COMMITTER_NAME", "test lead")
            .env("GIT_COMMITTER_EMAIL", "lead@example.invalid")
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    impl Repo {
        fn new() -> Repo {
            let tmp = tempfile::tempdir().expect("tempdir");
            let root = tmp.path().canonicalize().unwrap();
            let main = root.join("main");
            let home = root.join("home");
            fs::create_dir_all(&main).unwrap();
            fs::create_dir_all(&home).unwrap();
            git(&main, &["init", "-q", "-b", "main"]);
            git(&main, &["config", "user.name", "test lead"]);
            git(&main, &["config", "user.email", "lead@example.invalid"]);
            git(&main, &["config", "hexa.person", "Test Person"]);
            fs::create_dir_all(main.join(".hexa")).unwrap();
            fs::write(main.join("README.md"), "scratch\n").unwrap();
            Repo {
                _tmp: tmp,
                root,
                main,
                home,
            }
        }

        fn commit_all(&self, msg: &str) {
            git(&self.main, &["add", "-A"]);
            git(&self.main, &["commit", "-q", "-m", msg]);
        }

        fn write_adr(&self, decisions: &[&str]) {
            let mut body = String::new();
            for (i, d) in decisions.iter().enumerate() {
                body.push_str(&format!("{}. {}\n\n", i + 1, d));
            }
            let text = format!(
                "# {ADR_ID}: Scratch decision\n\n\
             **Status:** Accepted\n\
             > 2026-12-01 Accepted: by the test\n\
             **Date:** 2026-12-01\n\
             **Drivers:** a test.\n\n\
             ## Context\n\nA scratch ADR for tests.\n\n\
             ## Decision\n\n{body}\
             ## Consequences\n\nNone.\n"
            );
            let dir = self.main.join(ADR_DIR);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(format!("{ADR_ID}-scratch-decision.md")), text).unwrap();
        }

        fn spec_path(&self) -> PathBuf {
            self.main.join(SPEC_DIR).join(format!("{ADR_ID}.json"))
        }

        fn write_spec(&self, scenarios: Value, accepted: bool) {
            let mut spec = json!({
                "adr": ADR_ID,
                "status": if accepted { "accepted" } else { "draft" },
                "scenarios": scenarios,
            });
            if accepted {
                spec["accepted"] = json!({
                    "by": "Test Person",
                    "at": "2026-12-01T10:00:00Z",
                    "recorded_by": "test lead",
                    "via": "terminal"
                });
            }
            let p = self.spec_path();
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, serde_json::to_string_pretty(&spec).unwrap()).unwrap();
        }

        fn add_worktree(&self, name: &str, branch: &str) -> PathBuf {
            let w = self.root.join(name);
            git(
                &self.main,
                &["worktree", "add", "-q", "-b", branch, w.to_str().unwrap()],
            );
            w.canonicalize().unwrap()
        }

        fn hexa(&self, dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_hexa"));
            cmd.current_dir(dir)
                .args(args)
                .env("HOME", &self.home)
                .env("XDG_CONFIG_HOME", self.home.join(".config"))
                .env("NO_COLOR", "1")
                .env_remove("CLAUDE_CODE_SESSION_ID")
                .env_remove("HEXA_SESSION_ID")
                .env_remove("HEXA_PERSON")
                .stdin(std::process::Stdio::null());
            for (k, v) in envs {
                cmd.env(k, v);
            }
            cmd.output().expect("hexa runs")
        }
    }

    fn text(out: &Output) -> String {
        format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }

    /// The JSON a command printed: stdout first, else stderr, else the last
    /// line of either that parses.
    fn json_of(out: &Output) -> Value {
        for s in [&out.stdout, &out.stderr] {
            let s = String::from_utf8_lossy(s);
            if let Ok(v) = serde_json::from_str::<Value>(s.trim()) {
                return v;
            }
            for line in s.lines().rev() {
                if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                    if v.is_object() {
                        return v;
                    }
                }
            }
        }
        panic!("no JSON in output:\n{}", text(out));
    }

    fn find_key<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
        match v {
            Value::Object(m) => {
                if let Some(x) = m.get(key) {
                    return Some(x);
                }
                m.values().find_map(|x| find_key(x, key))
            }
            Value::Array(a) => a.iter().find_map(|x| find_key(x, key)),
            _ => None,
        }
    }

    /// Decision numbers named in a value: "§2", "2", 2, or objects whose
    /// `decision`/`id`/`section`/`number` names one.
    fn decision_ids(v: &Value) -> BTreeSet<u32> {
        let re = regex::Regex::new(r"^\s*§?\s*(\d+)\s*$").unwrap();
        let mut set = BTreeSet::new();
        match v {
            Value::String(s) => {
                if let Some(c) = re.captures(s) {
                    set.insert(c[1].parse().unwrap());
                }
            }
            Value::Number(n) => {
                if let Some(n) = n.as_u64() {
                    set.insert(n as u32);
                }
            }
            Value::Array(a) => {
                for x in a {
                    set.extend(decision_ids(x));
                }
            }
            Value::Object(m) => {
                for k in ["decision", "id", "section", "number"] {
                    if let Some(x) = m.get(k) {
                        set.extend(decision_ids(x));
                        break;
                    }
                }
            }
            _ => {}
        }
        set
    }

    fn ids_under(v: &Value, key: &str) -> BTreeSet<u32> {
        find_key(v, key).map(decision_ids).unwrap_or_default()
    }

    fn scenario(id: &str, decision: &str, kind: &str, when: &str) -> Value {
        json!({
            "id": id,
            "decision": [decision],
            "kind": kind,
            "description": format!("{id} scenario"),
            "given": "a scratch project",
            "when": when,
            "then": "the command answers"
        })
    }

    fn scenario_ids(spec: &Value) -> Vec<String> {
        spec["scenarios"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s["id"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn read_json(p: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(p).expect("file readable")).expect("file is JSON")
    }

    // ------------------------------------------------------------------ tests

    /// S01: Tagged decisions are listed as prose and need no scenarios
    #[test]
    fn s01_tagged_decisions_are_prose_and_need_no_scenarios() {
        let repo = Repo::new();
        repo.write_adr(&[
            "**Lists ready tasks.** `hexa plan ready` lists the ready tasks.",
            "**Measure the results (process).** A person reruns the baseline.",
            "**Later ADRs compare grammars (constraint).** A rule on later decisions.",
        ]);
        repo.write_spec(
            json!([
                scenario("S01", "§1", "example", "`hexa plan ready` runs"),
                scenario(
                    "S02",
                    "§1",
                    "negative",
                    "`hexa plan ready` runs on an empty plan"
                ),
            ]),
            false,
        );
        repo.commit_all("adr and draft");

        let out = repo.hexa(&repo.main, &["spec", "check", ADR_ID], &[]);
        assert!(
            out.status.success(),
            "spec check should pass:\n{}",
            text(&out)
        );
        let v = json_of(&out);
        let prose = ids_under(&v, "prose");
        assert!(
            prose.contains(&2) && prose.contains(&3),
            "§2 and §3 listed as prose: {v}"
        );
        let uncovered = ids_under(&v, "uncovered");
        assert!(!uncovered.contains(&2), "§2 not uncovered: {v}");
        assert!(!uncovered.contains(&3), "§3 not uncovered: {v}");
    }

    /// S02: An untagged decision without coverage is still uncovered
    #[test]
    fn s02_untagged_decision_without_coverage_is_uncovered() {
        let repo = Repo::new();
        repo.write_adr(&[
            "**Lists ready tasks.** `hexa plan ready` lists the ready tasks.",
            "**Adds a task.** `hexa plan add` adds one task.",
        ]);
        repo.write_spec(
            json!([
                scenario("S01", "§1", "example", "`hexa plan ready` runs"),
                scenario(
                    "S02",
                    "§1",
                    "negative",
                    "`hexa plan ready` runs on an empty plan"
                ),
            ]),
            false,
        );
        repo.commit_all("adr and draft");

        let out = repo.hexa(&repo.main, &["spec", "check", ADR_ID], &[]);
        assert!(
            !out.status.success(),
            "spec check should fail:\n{}",
            text(&out)
        );
        let v = json_of(&out);
        let uncovered = ids_under(&v, "uncovered");
        assert!(uncovered.contains(&2), "§2 reported uncovered: {v}");
        assert!(!uncovered.contains(&1), "§1 is covered: {v}");
        let all = text(&out).to_lowercase();
        assert!(
            all.contains("example") && all.contains("negative"),
            "the report says §2 needs an example and a negative:\n{all}"
        );
    }

    /// S03: spec drop removes a scenario from an unaccepted draft and records why
    #[test]
    fn s03_spec_drop_removes_scenario_and_records_reason() {
        let repo = Repo::new();
        repo.write_adr(&["**Lists ready tasks.** `hexa plan ready` lists the ready tasks."]);
        repo.write_spec(
            json!([
                scenario("S01", "§1", "example", "`hexa plan ready` runs"),
                scenario(
                    "S02",
                    "§1",
                    "negative",
                    "`hexa plan ready` runs on an empty plan"
                ),
                scenario("S05", "§1", "example", "the team reviews the results"),
            ]),
            false,
        );
        repo.commit_all("adr and draft");

        let out = repo.hexa(
            &repo.main,
            &["spec", "drop", ADR_ID, "S05", "--reason", "names no verb"],
            &[],
        );
        assert!(
            out.status.success(),
            "spec drop should succeed:\n{}",
            text(&out)
        );

        let mut spec = read_json(&repo.spec_path());
        let ids = scenario_ids(&spec);
        assert!(!ids.contains(&"S05".to_string()), "S05 removed: {ids:?}");
        assert!(ids.contains(&"S01".to_string()) && ids.contains(&"S02".to_string()));
        spec.as_object_mut().unwrap().remove("scenarios");
        let rest = spec.to_string();
        assert!(
            rest.contains("S05") && rest.contains("names no verb"),
            "spec records S05 dropped with its reason: {rest}"
        );
    }

    /// S04: spec drop refuses on an accepted spec
    #[test]
    fn s04_spec_drop_refuses_on_accepted_spec() {
        let repo = Repo::new();
        repo.write_adr(&["**Lists ready tasks.** `hexa plan ready` lists the ready tasks."]);
        repo.write_spec(
            json!([
                scenario("S01", "§1", "example", "`hexa plan ready` runs"),
                scenario(
                    "S02",
                    "§1",
                    "negative",
                    "`hexa plan ready` runs on an empty plan"
                ),
                scenario("S05", "§1", "example", "the team reviews the results"),
            ]),
            true,
        );
        repo.commit_all("adr and accepted spec");
        let before = fs::read(repo.spec_path()).unwrap();

        let out = repo.hexa(
            &repo.main,
            &["spec", "drop", ADR_ID, "S05", "--reason", "x"],
            &[],
        );
        assert!(
            !out.status.success(),
            "spec drop should refuse:\n{}",
            text(&out)
        );
        let v = json_of(&out);
        let code = find_key(&v, "code").and_then(Value::as_str).unwrap_or("");
        assert!(!code.is_empty(), "refusal carries a code: {v}");
        let hint = find_key(&v, "hint").and_then(Value::as_str).unwrap_or("");
        assert!(
            hint.contains("ADR"),
            "hint says the accepted spec changes only through the ADR: {v}"
        );
        let after = fs::read(repo.spec_path()).unwrap();
        assert_eq!(before, after, "the accepted spec is unchanged");
    }

    /// S05: Drafter warns on a scenario whose when names nothing the ADR names
    #[test]
    fn s05_drafter_warns_on_scenario_naming_nothing() {
        let repo = Repo::new();
        repo.write_adr(&["**Lists ready tasks.** `hexa plan ready` lists the ready tasks."]);
        repo.commit_all("adr");
        let fixture = repo.root.join("draft-fixture.json");
        fs::write(
            &fixture,
            json!([
                scenario("S01", "§1", "example", "`hexa plan ready` runs"),
                scenario("S02", "§1", "negative", "the team reviews the results"),
            ])
            .to_string(),
        )
        .unwrap();

        let out = repo.hexa(
            &repo.main,
            &["spec", "draft", ADR_ID],
            &[("HEXA_DRAFT_FIXTURE", fixture.to_str().unwrap())],
        );
        let all = text(&out);
        let lower = all.to_lowercase();
        assert!(lower.contains("warn"), "draft emits a warning:\n{all}");
        let warning_line = all
            .lines()
            .find(|l| l.contains("S02") || l.contains("the team reviews the results"))
            .unwrap_or("");
        assert!(
            !warning_line.is_empty(),
            "the warning identifies the scenario whose when names nothing:\n{all}"
        );
        assert!(
            !all.lines().any(|l| l.to_lowercase().contains("warn")
                && l.contains("S01")
                && !l.contains("S02")),
            "the scenario naming `hexa plan ready` is not warned on:\n{all}"
        );
    }

    /// S06: Drafter does not give the author tagged decisions
    #[test]
    fn s06_drafter_omits_tagged_decisions() {
        let repo = Repo::new();
        repo.write_adr(&[
            "**Lists ready tasks.** `hexa plan ready` lists the ready tasks.",
            "**Measure the results (process).** A person reruns the baseline.",
        ]);
        repo.commit_all("adr");
        let fixture = repo.root.join("draft-fixture.json");
        fs::write(
            &fixture,
            json!([
                scenario("S01", "§1", "example", "`hexa plan ready` runs"),
                scenario(
                    "S02",
                    "§1",
                    "negative",
                    "`hexa plan ready` runs on an empty plan"
                ),
            ])
            .to_string(),
        )
        .unwrap();

        let out = repo.hexa(
            &repo.main,
            &["spec", "draft", ADR_ID, "--dry-run"],
            &[("HEXA_DRAFT_FIXTURE", fixture.to_str().unwrap())],
        );
        assert!(
            out.status.success(),
            "draft --dry-run succeeds:\n{}",
            text(&out)
        );
        let v = json_of(&out);
        let given = ids_under(&v, "decisions");
        assert!(given.contains(&1), "§1 is given to the author: {v}");
        assert!(
            !given.contains(&2),
            "§2 (process) is not given to the author: {v}"
        );
        if let Some(Value::Array(scs)) = find_key(&v, "scenarios") {
            for s in scs {
                let cited = s.get("decision").map(decision_ids).unwrap_or_default();
                assert!(!cited.contains(&2), "no drafted scenario cites §2: {s}");
            }
        }
    }

    /// S07: Coverage is required exactly for untagged decisions
    #[test]
    fn s07_coverage_required_exactly_for_untagged_decisions() {
        let tags = ["", " (process)", " (constraint)"];
        for a in 0..3 {
            for b in 0..3 {
                for c in 0..3 {
                    let mix = [a, b, c];
                    let repo = Repo::new();
                    let leads: Vec<String> = mix
                        .iter()
                        .enumerate()
                        .map(|(i, t)| {
                            format!(
                                "**Decision number {}{}.** `hexa plan ready` is named here.",
                                i + 1,
                                tags[*t]
                            )
                        })
                        .collect();
                    let refs: Vec<&str> = leads.iter().map(String::as_str).collect();
                    repo.write_adr(&refs);
                    // §1: example and negative; §2: example only; §3: nothing.
                    repo.write_spec(
                        json!([
                            scenario("S01", "§1", "example", "`hexa plan ready` runs"),
                            scenario("S02", "§1", "negative", "`hexa plan ready` runs empty"),
                            scenario("S03", "§2", "example", "`hexa plan ready` runs again"),
                        ]),
                        false,
                    );
                    repo.commit_all("adr and draft");

                    let out = repo.hexa(&repo.main, &["spec", "check", ADR_ID], &[]);
                    let v = json_of(&out);
                    let uncovered = ids_under(&v, "uncovered");
                    let prose = ids_under(&v, "prose");
                    let expected_uncovered: BTreeSet<u32> = (1..=3u32)
                        .filter(|d| mix[(*d - 1) as usize] == 0 && *d != 1)
                        .collect();
                    let expected_prose: BTreeSet<u32> =
                        (1..=3u32).filter(|d| mix[(*d - 1) as usize] != 0).collect();
                    assert_eq!(
                        uncovered, expected_uncovered,
                        "uncovered for mix {mix:?}: {v}"
                    );
                    assert_eq!(prose, expected_prose, "prose for mix {mix:?}: {v}");
                    assert_eq!(
                        out.status.success(),
                        expected_uncovered.is_empty(),
                        "check passes exactly when nothing is uncovered, mix {mix:?}:\n{}",
                        text(&out)
                    );
                }
            }
        }
    }

    /// S08: Memory stored from the main checkout goes to the session's worktree
    #[test]
    fn s08_memory_from_main_checkout_goes_to_session_worktree() {
        let repo = Repo::new();
        repo.write_adr(&["**Lists ready tasks.** `hexa plan ready` lists the ready tasks."]);
        fs::write(repo.main.join(MEMORY), "").unwrap();
        repo.commit_all("adr and memory");
        let w = repo.add_worktree("wt-s08", "work-s08");
        let session = [("HEXA_SESSION_ID", "session-a-s08")];

        let out = repo.hexa(&w, &["loop", "adr", ADR_ID], &session);
        assert!(out.status.success(), "loop adr in W:\n{}", text(&out));

        let main_before = fs::read(repo.main.join(MEMORY)).unwrap();
        let lesson = "lesson-s08: record loops in the work checkout";
        let out = repo.hexa(&repo.main, &["memory", "store", "lesson:s08", lesson], &session);
        assert!(out.status.success(), "memory store:\n{}", text(&out));

        let w_mem = fs::read_to_string(w.join(MEMORY)).unwrap_or_default();
        assert!(
            w_mem.contains("lesson-s08"),
            "lesson appended to W's memory: {w_mem:?}"
        );
        let main_after = fs::read(repo.main.join(MEMORY)).unwrap();
        assert_eq!(main_before, main_after, "main checkout's memory unchanged");
        let all = text(&out);
        let w_name = w.file_name().unwrap().to_str().unwrap();
        assert!(
            all.contains(w_name),
            "output says it wrote to W ({w_name}):\n{all}"
        );
    }

    /// S09: Loop index is shared through the git common dir
    #[test]
    fn s09_loop_index_shared_through_git_common_dir() {
        let repo = Repo::new();
        repo.write_adr(&["**Lists ready tasks.** `hexa plan ready` lists the ready tasks."]);
        repo.commit_all("adr");
        let w = repo.add_worktree("wt-s09", "work-s09");

        let out = repo.hexa(
            &w,
            &["loop", "adr", ADR_ID],
            &[("HEXA_SESSION_ID", "session-a-s09")],
        );
        assert!(out.status.success(), "loop adr in W:\n{}", text(&out));

        let out = repo.hexa(
            &repo.main,
            &["status"],
            &[("HEXA_SESSION_ID", "session-b-s09")],
        );
        assert!(out.status.success(), "status:\n{}", text(&out));
        let v = json_of(&out);
        let loops = find_key(&v, "loop")
            .cloned()
            .unwrap_or(Value::Null)
            .to_string();
        assert!(
            loops.contains("session-a-s09"),
            "session A's loop is visible: {v}"
        );
        assert!(
            loops.contains("wt-s09"),
            "session A's loop shows worktree W: {v}"
        );
    }

    /// S10: No loop on the default branch: memory writes but warns
    #[test]
    fn s10_no_loop_on_default_branch_memory_writes_and_warns() {
        let repo = Repo::new();
        fs::write(repo.main.join(MEMORY), "").unwrap();
        repo.commit_all("memory");

        let lesson = "lesson-s10: no loop here";
        let out = repo.hexa(
            &repo.main,
            &["memory", "store", "lesson:s10", lesson],
            &[("HEXA_SESSION_ID", "session-s10")],
        );
        assert!(out.status.success(), "memory store:\n{}", text(&out));
        let mem = fs::read_to_string(repo.main.join(MEMORY)).unwrap_or_default();
        assert!(
            mem.contains("lesson-s10"),
            "lesson written to the main checkout: {mem:?}"
        );
        let all = text(&out).to_lowercase();
        assert!(
            all.contains("no branch"),
            "output warns the lesson is on no branch:\n{all}"
        );
    }
}

mod part_2 {
    #![allow(dead_code, clippy::all)]

    use serde_json::Value;
    use std::fs;
    use std::io::{Read, Write};
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};
    use std::time::{Duration, Instant};

    const ADR_A: &str = "ADR-2612011701";
    const ADR_B: &str = "ADR-2612011702";
    const ADR_C: &str = "ADR-2612011703";

    struct Repo {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        main: PathBuf,
        home: PathBuf,
    }

    fn adr_text(id: &str, status: &str) -> String {
        format!(
            "# {id}: scratch decision for tests\n\n\
         **Status:** {status}\n\
         **Date:** 2026-12-01\n\
         **Drivers:** test fixture\n\
         **Supersedes:** none\n\n\
         ## Context\n\nA scratch ADR used by the test suite.\n\n\
         ## Decision\n\n\
         1. **`hexa scratch run` prints ok.** Running `hexa scratch run` prints `ok`.\n\n\
         ## Consequences\n\n- None.\n\n\
         ## Gate\n\n`cargo test`\n"
        )
    }

    fn base_git(repo: &Repo, dir: &Path) -> Command {
        let mut c = Command::new("git");
        c.current_dir(dir)
            .env("HOME", &repo.home)
            .env("GIT_CONFIG_GLOBAL", repo.home.join(".gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdin(Stdio::null());
        c
    }

    fn git(repo: &Repo, dir: &Path, args: &[&str]) -> String {
        let out = base_git(repo, dir).args(args).output().expect("run git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn base_hexa(repo: &Repo, dir: &Path) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
        c.current_dir(dir)
            .env_remove("HEXA_PERSON")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("HEXA_SESSION_ID")
            .env("HOME", &repo.home)
            .env("XDG_CONFIG_HOME", repo.home.join(".config"))
            .env("XDG_DATA_HOME", repo.home.join(".local/share"))
            .env("GIT_CONFIG_GLOBAL", repo.home.join(".gitconfig"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null());
        c
    }

    fn hexa(repo: &Repo, dir: &Path, session: Option<&str>, args: &[&str]) -> Output {
        let mut c = base_hexa(repo, dir);
        if let Some(s) = session {
            c.env("HEXA_SESSION_ID", s);
        }
        c.args(args).output().expect("run hexa")
    }

    fn new_repo() -> Repo {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().to_path_buf();
        let main = root.join("main");
        let home = root.join("home");
        fs::create_dir_all(&main).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join(".gitconfig"), "").unwrap();
        let repo = Repo {
            _tmp: tmp,
            root,
            main: main.clone(),
            home,
        };
        git(&repo, &main, &["init", "-q", "-b", "main"]);
        git(&repo, &main, &["config", "user.name", "datum lead"]);
        git(
            &repo,
            &main,
            &["config", "user.email", "lead@example.invalid"],
        );
        let adr_dir = main.join("docs").join("adrs");
        fs::create_dir_all(&adr_dir).unwrap();
        for id in [ADR_A, ADR_B, ADR_C] {
            fs::write(
                adr_dir.join(format!("{id}-scratch.md")),
                adr_text(id, "Accepted"),
            )
            .unwrap();
        }
        fs::write(main.join("README.md"), "scratch\n").unwrap();
        git(&repo, &main, &["add", "-A"]);
        git(&repo, &main, &["commit", "-q", "-m", "init"]);
        let _ = hexa(&repo, &main, None, &["init"]);
        git(&repo, &main, &["add", "-A"]);
        git(
            &repo,
            &main,
            &["commit", "-q", "--allow-empty", "-m", "hexa init"],
        );
        repo
    }

    fn worktree(repo: &Repo, name: &str) -> PathBuf {
        let path = repo.root.join(name);
        git(
            repo,
            &repo.main,
            &["worktree", "add", "-q", path.to_str().unwrap(), "-b", name],
        );
        path
    }

    fn parse_json(text: &str) -> Option<Value> {
        let t = text.trim();
        if t.is_empty() {
            return None;
        }
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            return Some(v);
        }
        for line in t.lines().rev() {
            if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                if v.is_object() {
                    return Some(v);
                }
            }
        }
        None
    }

    fn json_out(out: &Output) -> Value {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let parsed = parse_json(&stdout);
        assert!(
            parsed.is_some(),
            "expected JSON on stdout (status {:?})\nstdout: {}\nstderr: {}",
            out.status.code(),
            stdout,
            String::from_utf8_lossy(&out.stderr)
        );
        parsed.unwrap_or(Value::Null)
    }

    fn find_key<'a>(v: &'a Value, key: &str, acc: &mut Vec<&'a Value>) {
        match v {
            Value::Object(m) => {
                for (k, val) in m {
                    if k == key {
                        acc.push(val);
                    }
                    find_key(val, key, acc);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| find_key(x, key, acc)),
            _ => {}
        }
    }

    fn values_of<'a>(v: &'a Value, key: &str) -> Vec<&'a Value> {
        let mut acc = Vec::new();
        find_key(v, key, &mut acc);
        acc
    }

    fn has_string(vals: &[&Value], want: &str) -> bool {
        vals.iter().any(|v| v.as_str() == Some(want))
    }

    fn loop_start(repo: &Repo, dir: &Path, session: &str, adr: &str) {
        let out = hexa(repo, dir, Some(session), &["loop", "adr", adr]);
        assert!(
            out.status.success(),
            "hexa loop adr {adr} failed in {}: {}\n{}",
            dir.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn status(repo: &Repo, dir: &Path, session: &str) -> Value {
        let out = hexa(repo, dir, Some(session), &["status"]);
        assert!(
            out.status.success(),
            "hexa status failed: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        json_out(&out)
    }

    fn loops(st: &Value) -> Vec<Value> {
        let l = st.get("loop");
        assert!(
            matches!(l, Some(Value::Array(_)) | Some(Value::Object(_))),
            "status has no `loop` list: {:?}\nfull: {st}",
            l
        );
        match l {
            Some(Value::Array(a)) => a.clone(),
            Some(Value::Object(m)) => {
                for k in ["loops", "all", "items"] {
                    if let Some(Value::Array(a)) = m.get(k) {
                        return a.clone();
                    }
                }
                vec![Value::Object(m.clone())]
            }
            _ => Vec::new(),
        }
    }

    fn next_text(st: &Value) -> String {
        let n = st.get("next");
        assert!(n.is_some(), "status has no `next`: {st}");
        n.map(|v| v.to_string()).unwrap_or_default()
    }

    fn has_key_like(v: &Value, needle: &str) -> bool {
        v.as_object()
            .map(|m| m.keys().any(|k| k.to_lowercase().contains(needle)))
            .unwrap_or(false)
    }

    fn collect_texts(v: &Value, acc: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                acc.push(v.to_string());
                m.values().for_each(|x| collect_texts(x, acc));
            }
            Value::Array(a) => a.iter().for_each(|x| collect_texts(x, acc)),
            Value::String(s) => acc.push(s.clone()),
            _ => {}
        }
    }

    fn mentions_age(text: &str) -> bool {
        let t = text.to_lowercase();
        t.contains("age") || t.contains("ago")
    }

    /// Every object or string offering `loop resume` for a session in `others`
    /// must carry that session's worktree and age.
    fn assert_other_offers_labelled(st: &Value, others: &[(&str, &str)]) {
        let mut texts = Vec::new();
        collect_texts(st, &mut texts);
        for (sess, wt) in others {
            let offers: Vec<&String> = texts
                .iter()
                .filter(|t| t.contains("loop resume") && t.contains(sess))
                .collect();
            for offer in &offers {
                let labelled = texts.iter().any(|t| {
                    t.contains("loop resume")
                        && t.contains(sess)
                        && t.contains(wt)
                        && mentions_age(t)
                });
                assert!(
                    labelled,
                    "offer of {sess}'s loop is not labelled with worktree {wt} and age: {offer}"
                );
            }
        }
    }

    fn memory_has(dir: &Path, lesson: &str) -> bool {
        fs::read_to_string(dir.join(".hexa").join("memory.jsonl"))
            .map(|s| s.contains(lesson))
            .unwrap_or(false)
    }

    fn memory_store(repo: &Repo, dir: &Path, session: &str, lesson: &str) {
        let out = hexa(repo, dir, Some(session), &["memory", "store", "lesson:s12", lesson]);
        assert!(
            out.status.success(),
            "hexa memory store failed: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn spec_path(repo: &Repo, adr: &str) -> PathBuf {
        repo.main
            .join(".hexa")
            .join("specs")
            .join(format!("{adr}.json"))
    }

    fn write_draft_spec(repo: &Repo, adr: &str) -> PathBuf {
        let path = spec_path(repo, adr);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let spec = serde_json::json!({
            "adr": adr,
            "status": "draft",
            "scenarios": [
                {
                    "id": "S1", "decision": ["§1"], "kind": "example",
                    "description": "scratch run prints ok",
                    "given": "a project", "when": "`hexa scratch run` runs", "then": "it prints ok"
                },
                {
                    "id": "S2", "decision": ["§1"], "kind": "negative",
                    "description": "scratch run prints nothing else",
                    "given": "a project", "when": "`hexa scratch run` runs", "then": "it prints nothing but ok"
                }
            ]
        });
        fs::write(&path, serde_json::to_string_pretty(&spec).unwrap()).unwrap();
        // `spec accept` binds tests only in a project that can build one (ADR-2611161600 §2).
        let cargo = repo.main.join("Cargo.toml");
        if !cargo.exists() {
            fs::write(&cargo, "[package]\nname = \"scratch\"\nversion = \"0.0.0\"\nedition = \"2021\"\n").unwrap();
        }
        git(repo, &repo.main, &["add", "-A"]);
        git(repo, &repo.main, &["commit", "-q", "-m", "draft spec"]);
        path
    }

    fn json_files_under(dir: &Path, acc: &mut Vec<Value>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.file_name().map(|n| n == ".git").unwrap_or(false) {
                continue;
            }
            if p.is_dir() {
                json_files_under(&p, acc);
                continue;
            }
            let Ok(text) = fs::read_to_string(&p) else {
                continue;
            };
            match p.extension().and_then(|x| x.to_str()) {
                Some("json") => {
                    if let Ok(v) = serde_json::from_str::<Value>(&text) {
                        acc.push(v);
                    }
                }
                Some("jsonl") => {
                    for l in text.lines() {
                        if let Ok(v) = serde_json::from_str::<Value>(l) {
                            acc.push(v);
                        }
                    }
                }
                Some("yaml") | Some("yml") => {
                    if let Ok(y) = serde_yaml::from_str::<serde_yaml::Value>(&text) {
                        if let Ok(v) = serde_json::to_value(y) {
                            acc.push(v);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn all_records(repo: &Repo, out: &Output) -> Value {
        let mut acc = Vec::new();
        if let Some(v) = parse_json(&String::from_utf8_lossy(&out.stdout)) {
            acc.push(v);
        }
        json_files_under(&repo.main, &mut acc);
        Value::Array(acc)
    }

    fn error_json(out: &Output) -> Value {
        let parsed = parse_json(&String::from_utf8_lossy(&out.stdout))
            .or_else(|| parse_json(&String::from_utf8_lossy(&out.stderr)));
        assert!(
            parsed.is_some(),
            "expected a JSON error\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        parsed.unwrap_or(Value::Null)
    }

    /// Run hexa with stdin attached to a pseudo-terminal, killing it after a timeout.
    fn hexa_with_tty_stdin(repo: &Repo, dir: &Path, args: &[&str]) -> Output {
        let mut master: libc::c_int = -1;
        let mut slave: libc::c_int = -1;
        let termp: *mut libc::termios = std::ptr::null_mut();
        let winp: *mut libc::winsize = std::ptr::null_mut();
        let rc =
            unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), termp, winp) };
        assert_eq!(rc, 0, "openpty failed");
        let master_fd = unsafe { OwnedFd::from_raw_fd(master) };
        let slave_fd = unsafe { OwnedFd::from_raw_fd(slave) };
        let mut master_file = fs::File::from(master_fd);
        let _ = master_file.write_all(b"y\n");

        let mut c = base_hexa(repo, dir);
        c.args(args)
            .stdin(Stdio::from(slave_fd))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().expect("spawn hexa");
        let start = Instant::now();
        loop {
            if child.try_wait().expect("wait").is_some() {
                break;
            }
            if start.elapsed() > Duration::from_secs(60) {
                let _ = child.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        if let Some(mut s) = child.stdout.take() {
            let _ = s.read_to_end(&mut stdout);
        }
        if let Some(mut s) = child.stderr.take() {
            let _ = s.read_to_end(&mut stderr);
        }
        let status = child.wait().expect("wait");
        drop(master_file);
        Output {
            status,
            stdout,
            stderr,
        }
    }

    /// S11: A pre-existing worktree loop file is not lost
    #[test]
    fn s11_pre_existing_worktree_loop_file_is_not_lost() {
        // Produce a realistic per-checkout loop file in a separate scratch repository.
        let scratch = new_repo();
        loop_start(&scratch, &scratch.main, "sess-legacy-1111", ADR_A);
        let legacy = scratch.main.join(".hexa").join("loop.json");
        let read = fs::read_to_string(&legacy);
        assert!(
            read.is_ok(),
            "scratch loop file {} missing: {:?}",
            legacy.display(),
            read.as_ref().err()
        );
        let legacy_text = read.unwrap_or_default();

        // Place it only in worktree W of the real repository, as a loop recorded before this change.
        let repo = new_repo();
        let w = worktree(&repo, "wt-legacy");
        let text = legacy_text.replace(scratch.main.to_str().unwrap(), w.to_str().unwrap());
        fs::create_dir_all(w.join(".hexa")).unwrap();
        fs::write(w.join(".hexa").join("loop.json"), text).unwrap();

        let st = status(&repo, &repo.main, "sess-observer-2222");
        let ls = loops(&st);
        assert!(
            ls.iter().any(|l| {
                let t = l.to_string();
                t.contains(ADR_A) && t.contains("sess-legacy-1111")
            }),
            "legacy worktree loop not listed on first read: {st}"
        );

        // Once copied into the repository index, it survives the per-checkout file going away.
        fs::remove_file(w.join(".hexa").join("loop.json")).unwrap();
        let st2 = status(&repo, &repo.main, "sess-observer-2222");
        assert!(
            loops(&st2).iter().any(
                |l| l.to_string().contains(ADR_A) && l.to_string().contains("sess-legacy-1111")
            ),
            "legacy loop was not copied into the repository index: {st2}"
        );
    }

    /// S12: Session writes land in the session's work checkout
    #[test]
    fn s12_session_writes_land_in_work_checkout() {
        let repo = new_repo();
        let w = worktree(&repo, "wt-work");
        let w2 = worktree(&repo, "wt-other");

        // Session with a loop in W: loop state is in W, not in main.
        loop_start(&repo, &w, "sess-looped-1111", ADR_A);
        assert!(
            !repo.main.join(".hexa").join("loop.json").exists(),
            "loop for a worktree session was written to the main checkout"
        );

        // Memory from the main checkout for that session goes to W.
        memory_store(
            &repo,
            &repo.main,
            "sess-looped-1111",
            "lesson-for-worktree-aaa",
        );
        assert!(
            memory_has(&w, "lesson-for-worktree-aaa"),
            "memory not written to W"
        );
        assert!(
            !memory_has(&repo.main, "lesson-for-worktree-aaa"),
            "memory leaked to main"
        );
        assert!(
            !memory_has(&w2, "lesson-for-worktree-aaa"),
            "memory leaked to another worktree"
        );

        // Memory from another worktree for that session also goes to W.
        memory_store(&repo, &w2, "sess-looped-1111", "lesson-from-w2-bbb");
        assert!(
            memory_has(&w, "lesson-from-w2-bbb"),
            "memory from W2 not written to W"
        );
        assert!(!memory_has(&w2, "lesson-from-w2-bbb"));
        assert!(!memory_has(&repo.main, "lesson-from-w2-bbb"));

        // Session without a loop: writes go to the checkout the command ran in.
        memory_store(&repo, &w2, "sess-noloop-2222", "lesson-noloop-w2-ccc");
        assert!(memory_has(&w2, "lesson-noloop-w2-ccc"));
        assert!(!memory_has(&repo.main, "lesson-noloop-w2-ccc"));
        assert!(!memory_has(&w, "lesson-noloop-w2-ccc"));

        memory_store(
            &repo,
            &repo.main,
            "sess-noloop-3333",
            "lesson-noloop-main-ddd",
        );
        assert!(memory_has(&repo.main, "lesson-noloop-main-ddd"));
        assert!(!memory_has(&w, "lesson-noloop-main-ddd"));
        assert!(!memory_has(&w2, "lesson-noloop-main-ddd"));
    }

    /// S13: Status lists every loop with its details
    #[test]
    fn s13_status_lists_every_loop_with_details() {
        let repo = new_repo();
        let w1 = worktree(&repo, "wt-one");
        let w2 = worktree(&repo, "wt-two");
        loop_start(&repo, &w1, "sess-one-1111", ADR_A);
        loop_start(&repo, &w2, "sess-two-2222", ADR_B);

        let st = status(&repo, &repo.main, "sess-one-1111");
        let ls = loops(&st);
        for (sess, wt, adr) in [
            ("sess-one-1111", "wt-one", ADR_A),
            ("sess-two-2222", "wt-two", ADR_B),
        ] {
            let found = ls.iter().find(|l| l.to_string().contains(sess));
            assert!(found.is_some(), "loop of {sess} not listed: {st}");
            let Some(entry) = found else { continue };
            let t = entry.to_string();
            assert!(t.contains(wt), "{sess} entry lacks worktree {wt}: {t}");
            assert!(t.contains(adr), "{sess} entry lacks ADR {adr}: {t}");
            for key in [
                "session",
                "worktree",
                "adr",
                "stage",
                "gate",
                "checklist",
                "age",
                "alive",
            ] {
                assert!(has_key_like(entry, key), "{sess} entry lacks `{key}`: {t}");
            }
        }
    }

    /// S14: next is this session's step, wherever its worktree is
    #[test]
    fn s14_next_is_this_sessions_step_from_main_checkout() {
        let repo = new_repo();
        let w = worktree(&repo, "wt-mine");
        loop_start(&repo, &w, "sess-mine-1111", ADR_A);

        let st = status(&repo, &repo.main, "sess-mine-1111");
        let next = next_text(&st);
        assert!(
            next.contains(ADR_A),
            "`next` is not this session's loop step: {next}"
        );
        assert!(
            !next.to_lowercase().contains("nothing recorded"),
            "`next` says nothing recorded: {next}"
        );
        assert!(
            !next.contains("loop resume"),
            "`next` offers a resume instead of the step: {next}"
        );
    }

    /// S15: Another session's loop is not offered when this session has one
    #[test]
    fn s15_other_session_loop_not_offered_when_this_has_one() {
        let repo = new_repo();
        let w1 = worktree(&repo, "wt-current");
        let w2 = worktree(&repo, "wt-stale");
        loop_start(&repo, &w2, "sess-stale-2222", ADR_B);
        loop_start(&repo, &w1, "sess-current-1111", ADR_A);

        let st = status(&repo, &repo.main, "sess-current-1111");
        let next = next_text(&st);
        assert!(
            !(next.contains("loop resume")
                && (next.contains("sess-stale-2222") || next.contains(ADR_B))),
            "`next` proposes resuming the other session's loop: {next}"
        );
        assert!(
            !next.contains("sess-stale-2222"),
            "`next` refers to the other session: {next}"
        );
        assert!(
            !next.contains(ADR_B),
            "`next` refers to the other session's ADR: {next}"
        );
    }

    /// S16: With no loop of its own, a previous loop is offered with a label
    #[test]
    fn s16_previous_loop_offered_with_label() {
        let repo = new_repo();
        let w = worktree(&repo, "wt-prev");
        loop_start(&repo, &w, "sess-prev-2222", ADR_B);

        let st = status(&repo, &repo.main, "sess-new-1111");
        let mut texts = Vec::new();
        collect_texts(&st, &mut texts);
        assert!(
            texts.iter().any(|t| t.contains("loop resume")),
            "status does not offer `hexa loop resume`: {st}"
        );
        assert!(
            texts.iter().any(|t| t.contains("loop resume")
                && t.contains("sess-prev-2222")
                && t.contains("wt-prev")
                && mentions_age(t)),
            "resume offer is not labelled with session, worktree and age: {st}"
        );
    }

    /// S17: Status never presents another session's work as this one's
    #[test]
    fn s17_status_never_presents_other_work_as_own() {
        let repo = new_repo();
        let wa = worktree(&repo, "wt-alpha");
        let wb = worktree(&repo, "wt-beta");
        let wc = worktree(&repo, "wt-gamma");
        loop_start(&repo, &wa, "sess-alpha-1111", ADR_A);
        loop_start(&repo, &wb, "sess-beta-2222", ADR_B);
        loop_start(&repo, &wc, "sess-gamma-3333", ADR_C);

        let all = [
            ("sess-alpha-1111", "wt-alpha", ADR_A),
            ("sess-beta-2222", "wt-beta", ADR_B),
            ("sess-gamma-3333", "wt-gamma", ADR_C),
        ];

        // Each session with a loop, from every checkout.
        for (sess, _wt, adr) in all.iter() {
            for dir in [&repo.main, &wa, &wb, &wc] {
                let st = status(&repo, dir, sess);
                let next = next_text(&st);
                assert!(
                    next.contains(adr),
                    "{sess} from {}: `next` is not its loop: {next}",
                    dir.display()
                );
                for (other, _, other_adr) in all.iter().filter(|o| o.0 != *sess) {
                    assert!(
                        !next.contains(other),
                        "{sess}: `next` refers to {other}: {next}"
                    );
                    assert!(
                        !next.contains(other_adr),
                        "{sess}: `next` refers to {other_adr}: {next}"
                    );
                }
                let others: Vec<(&str, &str)> = all
                    .iter()
                    .filter(|o| o.0 != *sess)
                    .map(|o| (o.0, o.1))
                    .collect();
                assert_other_offers_labelled(&st, &others);
            }
        }

        // A session with no loop: any other loop offered is labelled.
        for dir in [&repo.main, &wa] {
            let st = status(&repo, dir, "sess-none-9999");
            let others: Vec<(&str, &str)> = all.iter().map(|o| (o.0, o.1)).collect();
            assert_other_offers_labelled(&st, &others);
            let next = next_text(&st);
            for (other, wt, _) in all.iter() {
                if next.contains(other) {
                    assert!(
                        next.contains(wt) && mentions_age(&next),
                        "`next` mentions {other} without its worktree and age: {next}"
                    );
                }
            }
        }
    }

    /// S18: Acceptance records the person from HEXA_PERSON
    #[test]
    fn s18_spec_accept_records_hexa_person() {
        let repo = new_repo();
        write_draft_spec(&repo, ADR_A);
        let out = base_hexa(&repo, &repo.main)
            .env("HEXA_PERSON", "Ana")
            .env("CLAUDE_CODE_SESSION_ID", "cc-session-1234")
            .args(["spec", "accept", ADR_A])
            .output()
            .expect("run hexa");
        assert!(
            out.status.success(),
            "spec accept failed: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let rec = all_records(&repo, &out);
        assert!(
            has_string(&values_of(&rec, "by"), "Ana"),
            "no `by: Ana` recorded: {rec}"
        );
        assert!(
            has_string(&values_of(&rec, "recorded_by"), "datum lead"),
            "no `recorded_by: datum lead` recorded: {rec}"
        );
        assert!(
            has_string(&values_of(&rec, "via"), "claude-code"),
            "no `via: claude-code` recorded: {rec}"
        );
    }

    /// S19: git config hexa.person is the fallback
    #[test]
    fn s19_adr_accept_falls_back_to_git_config_person() {
        let repo = new_repo();
        let adr_file = repo
            .main
            .join("docs")
            .join("adrs")
            .join(format!("{ADR_A}-scratch.md"));
        fs::write(&adr_file, adr_text(ADR_A, "Proposed")).unwrap();
        git(&repo, &repo.main, &["config", "hexa.person", "Ben"]);
        git(&repo, &repo.main, &["add", "-A"]);
        git(&repo, &repo.main, &["commit", "-q", "-m", "propose"]);

        let out = hexa_with_tty_stdin(
            &repo,
            &repo.main,
            &["adr", "accept", ADR_A, "--rationale", "accepted in the S19 fixture"],
        );
        assert!(
            out.status.success(),
            "adr accept failed: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let rec = all_records(&repo, &out);
        let structured = has_string(&values_of(&rec, "by"), "Ben")
            && has_string(&values_of(&rec, "via"), "terminal");
        let md = fs::read_to_string(&adr_file).unwrap_or_default();
        let textual = md.contains("Ben") && md.contains("terminal");
        assert!(
            structured || textual,
            "acceptance does not record by Ben via terminal\nrecords: {rec}\nadr: {md}"
        );
    }

    /// S20: Acceptance refused when no person is known
    #[test]
    fn s20_spec_accept_refused_without_person() {
        let repo = new_repo();
        let spec = write_draft_spec(&repo, ADR_A);
        let before = fs::read_to_string(&spec).unwrap();

        let out = hexa(&repo, &repo.main, None, &["spec", "accept", ADR_A]);
        assert!(
            !out.status.success(),
            "spec accept succeeded without a person"
        );
        let err = error_json(&out);
        assert!(
            has_string(&values_of(&err, "code"), "person_unknown"),
            "wrong code: {err}"
        );
        assert!(
            values_of(&err, "hint").iter().any(|h| h
                .as_str()
                .map(|s| s.contains("HEXA_PERSON") && s.contains("git config hexa.person"))
                .unwrap_or(false)),
            "hint does not name HEXA_PERSON and git config hexa.person: {err}"
        );
        assert!(
            has_string(&values_of(&err, "field"), "by"),
            "field is not `by`: {err}"
        );
        assert!(
            values_of(&err, "retryable")
                .iter()
                .any(|v| v.as_bool() == Some(false)),
            "retryable is not false: {err}"
        );

        // No acceptance recorded anywhere.
        let after = fs::read_to_string(&spec).unwrap_or_default();
        assert_eq!(before, after, "spec file changed on refusal");
        let mut files = Vec::new();
        json_files_under(&repo.main, &mut files);
        let files = Value::Array(files);
        assert!(
            values_of(&files, "recorded_by").is_empty(),
            "an acceptance was recorded: {files}"
        );
        assert!(
            values_of(&files, "accepted").iter().all(|v| v.is_null()),
            "an acceptance was recorded: {files}"
        );
    }
}

mod part_3 {
    #![allow(dead_code, unused_imports, clippy::all)]

    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    use serde_json::Value;
    use tempfile::TempDir;

    const ADR_ID: &str = "ADR-2612011700";
    const PERSON: &str = "Pat Person";
    const CHECKOUT_USER: &str = "Checkout User";

    struct Repo {
        dir: TempDir,
        remote: TempDir,
        home: TempDir,
    }

    impl Repo {
        fn path(&self) -> &Path {
            self.dir.path()
        }
    }

    fn empty_global_config(home: &Path) -> PathBuf {
        let p = home.join("gitconfig-empty");
        if !p.exists() {
            fs::write(&p, "").unwrap();
        }
        p
    }

    fn git(dir: &Path, home: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("HOME", home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", empty_global_config(home))
            .stdin(Stdio::null())
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn repo() -> Repo {
        let dir = tempfile::tempdir().unwrap();
        let remote = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        git(remote.path(), h, &["init", "--bare", "-q"]);
        git(dir.path(), h, &["init", "-q", "-b", "main"]);
        git(dir.path(), h, &["config", "user.name", CHECKOUT_USER]);
        git(
            dir.path(),
            h,
            &["config", "user.email", "checkout@example.invalid"],
        );
        git(dir.path(), h, &["config", "commit.gpgsign", "false"]);
        fs::write(dir.path().join("README.md"), "scratch\n").unwrap();
        fs::create_dir_all(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/a.rs"), "// a\n").unwrap();
        fs::write(dir.path().join("src/b.rs"), "// b\n").unwrap();
        fs::write(dir.path().join("src/c.rs"), "// c\n").unwrap();
        git(dir.path(), h, &["add", "-A"]);
        git(dir.path(), h, &["commit", "-q", "-m", "init"]);
        git(
            dir.path(),
            h,
            &["remote", "add", "origin", remote.path().to_str().unwrap()],
        );
        git(dir.path(), h, &["push", "-q", "-u", "origin", "main"]);
        let r = Repo { dir, remote, home };
        // Initialise hexa if the verb exists; ignore failure.
        let _ = hexa(&r, &["init"], &[]);
        r
    }

    fn hexa(r: &Repo, args: &[&str], envs: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hexa"));
        cmd.args(args)
            .current_dir(r.path())
            .env_remove("HEXA_PERSON")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("HEXA_SESSION_ID")
            .env("HOME", r.home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", empty_global_config(r.home.path()))
            .env("NO_COLOR", "1")
            .stdin(Stdio::null());
        for (k, v) in envs {
            cmd.env(k, v);
        }
        cmd.output().expect("hexa runs")
    }

    fn text(o: &Output) -> String {
        format!(
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    }

    fn head(r: &Repo) -> String {
        git(r.path(), r.home.path(), &["rev-parse", "HEAD"])
    }

    fn commit_file(r: &Repo, name: &str, body: &str) -> String {
        let p = r.path().join(name);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, body).unwrap();
        git(r.path(), r.home.path(), &["add", "-A"]);
        git(r.path(), r.home.path(), &["commit", "-q", "-m", name]);
        head(r)
    }

    fn push(r: &Repo) {
        git(r.path(), r.home.path(), &["push", "-q", "origin", "main"]);
    }

    // ---------- ADR / spec seeding ----------

    fn adr_text(status: &str) -> String {
        format!(
        "# {ADR_ID}: scratch decision\n\n**Status:** {status}\n**Date:** 2026-12-01\n\n## Context\n\nScratch.\n\n## Decision\n\n1. **`hexa scratch` prints ok.** It prints ok.\n\n## Consequences\n\nNone.\n"
    )
    }

    fn seed_adr(r: &Repo, status: &str) -> PathBuf {
        let p = r
            .path()
            .join("docs/adrs")
            .join(format!("{ADR_ID}-scratch.md"));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, adr_text(status)).unwrap();
        p
    }

    fn spec_value(accepted: Option<Value>) -> Value {
        let mut v = serde_json::json!({
            "adr": ADR_ID,
            "status": if accepted.is_some() { "accepted" } else { "draft" },
            "scenarios": [
                {
                    "id": "S1",
                    "decision": ["§1"],
                    "kind": "example",
                    "description": "scratch prints ok",
                    "given": "a project",
                    "when": "`hexa scratch` runs",
                    "then": "it prints ok"
                },
                {
                    "id": "S2",
                    "decision": ["§1"],
                    "kind": "negative",
                    "description": "scratch refuses junk",
                    "given": "a project",
                    "when": "`hexa scratch junk` runs",
                    "then": "it is refused"
                }
            ]
        });
        if let Some(a) = accepted {
            v["accepted"] = a;
        }
        v
    }

    fn seed_spec(r: &Repo, accepted: Option<Value>) -> PathBuf {
        let p = r.path().join(".hexa/specs").join(format!("{ADR_ID}.json"));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(
            &p,
            serde_json::to_string_pretty(&spec_value(accepted)).unwrap(),
        )
        .unwrap();
        // `spec accept` refuses an untracked spec and a project that cannot build a test
        // (ADR-2611161600 §1, §2): the fixture is a committed Rust project.
        let cargo = r.path().join("Cargo.toml");
        if !cargo.exists() {
            fs::write(&cargo, "[package]\nname = \"scratch\"\nversion = \"0.0.0\"\nedition = \"2021\"\n").unwrap();
        }
        git(r.path(), r.home.path(), &["add", "-A"]);
        git(r.path(), r.home.path(), &["commit", "-q", "-m", "seed spec"]);
        p
    }

    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.file_name().map(|n| n == ".git").unwrap_or(false) {
                    continue;
                }
                if p.is_dir() {
                    walk(&p, out);
                } else {
                    out.push(p);
                }
            }
        }
    }

    fn find_obj_with_key(v: &Value, key: &str) -> Option<Value> {
        match v {
            Value::Object(m) => {
                if m.contains_key(key) {
                    return Some(v.clone());
                }
                m.values().find_map(|x| find_obj_with_key(x, key))
            }
            Value::Array(a) => a.iter().find_map(|x| find_obj_with_key(x, key)),
            _ => None,
        }
    }

    /// Find the acceptance record (an object carrying `recorded_by`) in the command
    /// output or anywhere in the working tree.
    fn find_acceptance(r: &Repo, out: &Output) -> Option<Value> {
        let mut candidates: Vec<Value> = Vec::new();
        if let Ok(v) = serde_json::from_slice::<Value>(&out.stdout) {
            candidates.push(v);
        }
        let mut files = Vec::new();
        walk(r.path(), &mut files);
        for f in files {
            let Ok(s) = fs::read_to_string(&f) else {
                continue;
            };
            if !s.contains("recorded_by") {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(&s) {
                candidates.push(v);
            } else if let Ok(v) = serde_yaml::from_str::<Value>(&s) {
                candidates.push(v);
            } else {
                for line in s.lines() {
                    if let Ok(v) = serde_json::from_str::<Value>(line) {
                        candidates.push(v);
                    }
                }
            }
        }
        candidates
            .iter()
            .rev()
            .find_map(|c| find_obj_with_key(c, "recorded_by"))
    }

    fn assert_record(rec: &Value, by: &str, via: &str) {
        assert_eq!(
            rec.get("by").and_then(Value::as_str),
            Some(by),
            "record: {rec}"
        );
        let rb = rec.get("recorded_by").and_then(Value::as_str).unwrap_or("");
        assert_eq!(rb, CHECKOUT_USER, "recorded_by: {rec}");
        let v = rec.get("via").and_then(Value::as_str).unwrap_or("");
        assert!(
            ["claude-code", "terminal", "other"].contains(&v),
            "via must be a known channel: {rec}"
        );
        assert_eq!(v, via, "record: {rec}");
    }

    // ---------- ledger helpers ----------

    fn register(r: &Repo, task: &str, files: &str, gate: Option<&str>) -> Output {
        let mut args = vec!["agent", "register", "--task", task, "--files", files];
        if let Some(g) = gate {
            args.push("--gate");
            args.push(g);
        }
        let o = hexa(r, &args, &[("HEXA_SESSION_ID", "sess-test")]);
        assert!(o.status.success(), "register failed: {}", text(&o));
        o
    }

    fn report(r: &Repo, task: &str, outcome: &str, commit: Option<&str>) -> Output {
        let mut args = vec!["agent", "report", "--task", task, "--outcome", outcome];
        if let Some(c) = commit {
            args.push("--commit");
            args.push(c);
        }
        hexa(r, &args, &[("HEXA_SESSION_ID", "sess-test")])
    }

    fn status_json(r: &Repo) -> (Option<Value>, String) {
        let o = hexa(r, &["status"], &[("HEXA_SESSION_ID", "sess-test")]);
        assert!(o.status.success(), "status failed: {}", text(&o));
        (serde_json::from_slice::<Value>(&o.stdout).ok(), text(&o))
    }

    fn smallest_obj_naming(v: &Value, task: &str) -> Option<Value> {
        match v {
            Value::Object(m) => {
                for x in m.values() {
                    if let Some(found) = smallest_obj_naming(x, task) {
                        return Some(found);
                    }
                }
                if m.values().any(|x| x.as_str() == Some(task)) {
                    return Some(v.clone());
                }
                None
            }
            Value::Array(a) => a.iter().find_map(|x| smallest_obj_naming(x, task)),
            _ => None,
        }
    }

    /// The status entry for a task, serialised to a lowercase string.
    fn task_entry(r: &Repo, task: &str) -> String {
        let (json, raw) = status_json(r);
        if let Some(j) = json {
            if let Some(e) = smallest_obj_naming(&j, task) {
                return e.to_string().to_lowercase();
            }
            panic!("task {task} not listed by status: {j}");
        }
        let line = raw
            .lines()
            .find(|l| l.contains(task))
            .unwrap_or_else(|| panic!("task {task} not listed by status: {raw}"));
        line.to_lowercase()
    }

    fn write_script(r: &Repo, name: &str, body: &str) -> PathBuf {
        let p = r.path().join(name);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&p, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        p
    }

    /// `test.remote` lives in `.hexa/project.json` as a template with `{commit}` and `{cmd}`
    /// (ADR-2611191120 §3): the runner script gets the commit and the batch script.
    fn set_test_remote(r: &Repo, runner: &str) {
        let p = r.path().join(".hexa/project.json");
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut v: Value = fs::read_to_string(&p)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        if !v.is_object() {
            v = serde_json::json!({});
        }
        let template = format!("'{runner}' {{commit}} {{cmd}}");
        let obj = v.as_object_mut().unwrap();
        let test = obj.entry("test").or_insert_with(|| serde_json::json!({}));
        if !test.is_object() {
            *test = serde_json::json!({});
        }
        test.as_object_mut()
            .unwrap()
            .insert("remote".to_string(), Value::String(template));
        fs::write(&p, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    }

    // ---------- tests ----------

    /// S21: verify flags an acceptance without by
    #[test]
    fn s21_verify_flags_acceptance_without_by() {
        let r = repo();
        seed_adr(&r, "Accepted");
        seed_spec(
            &r,
            Some(serde_json::json!({
                "at": "2026-12-01T00:00:00Z",
                "recorded_by": CHECKOUT_USER,
                "via": "terminal"
            })),
        );
        let o = hexa(&r, &["spec", "verify", ADR_ID], &[]);
        let t = text(&o);
        assert!(
            t.contains("acceptance-unattributed"),
            "verify must report acceptance-unattributed: {t}"
        );
    }

    /// S22: Every recorded acceptance names a person and a channel
    #[test]
    fn s22_every_acceptance_names_person_and_channel() {
        // spec accept with HEXA_PERSON set, via claude-code; HEXA_PERSON wins over git config.
        {
            let r = repo();
            seed_adr(&r, "Accepted");
            seed_spec(&r, None);
            git(
                r.path(),
                r.home.path(),
                &["config", "hexa.person", "Config Person"],
            );
            let o = hexa(
                &r,
                &["spec", "accept", ADR_ID],
                &[("HEXA_PERSON", PERSON), ("CLAUDE_CODE_SESSION_ID", "cc-1")],
            );
            assert!(o.status.success(), "accept failed: {}", text(&o));
            let rec = find_acceptance(&r, &o).expect("acceptance record with recorded_by");
            assert_record(&rec, PERSON, "claude-code");
        }
        // spec accept with only git config hexa.person, stdin not a TTY, no session id: other.
        {
            let r = repo();
            seed_adr(&r, "Accepted");
            seed_spec(&r, None);
            git(
                r.path(),
                r.home.path(),
                &["config", "hexa.person", "Config Person"],
            );
            let o = hexa(&r, &["spec", "accept", ADR_ID], &[]);
            assert!(o.status.success(), "accept failed: {}", text(&o));
            let rec = find_acceptance(&r, &o).expect("acceptance record with recorded_by");
            assert_record(&rec, "Config Person", "other");
        }
        // adr accept with HEXA_SESSION_ID: claude-code.
        {
            let r = repo();
            let adr = seed_adr(&r, "Proposed");
            let o = hexa(
                &r,
                &["adr", "accept", ADR_ID, "--rationale", "accepted in the S22 fixture"],
                &[("HEXA_PERSON", PERSON), ("HEXA_SESSION_ID", "hs-1")],
            );
            assert!(o.status.success(), "adr accept failed: {}", text(&o));
            match find_acceptance(&r, &o) {
                Some(rec) => assert_record(&rec, PERSON, "claude-code"),
                None => {
                    let body = fs::read_to_string(&adr).unwrap();
                    assert!(body.contains(PERSON), "ADR must record the person: {body}");
                    assert!(
                        body.contains(CHECKOUT_USER),
                        "ADR must record recorded_by: {body}"
                    );
                    assert!(body.contains("claude-code"), "ADR must record via: {body}");
                }
            }
        }
        // Neither set: refused, and nothing is recorded.
        {
            let r = repo();
            seed_adr(&r, "Accepted");
            seed_spec(&r, None);
            let o = hexa(&r, &["spec", "accept", ADR_ID], &[]);
            assert!(
                !o.status.success(),
                "accept must be refused without a person"
            );
            assert!(text(&o).contains("person_unknown"), "{}", text(&o));
            let rec = find_acceptance(&r, &o);
            assert!(
                rec.map(|v| v.get("by").and_then(Value::as_str).unwrap_or("").is_empty())
                    .unwrap_or(true),
                "no acceptance with a by may be recorded"
            );
        }
    }

    /// S23: A gateless task closes as done (uncounted)
    #[test]
    fn s23_gateless_task_closes_done_uncounted() {
        let r = repo();
        register(&r, "T-docs", "docs/notes.md", None);
        let sha = commit_file(&r, "docs/notes.md", "notes\n");
        push(&r);
        let o = report(&r, "T-docs", "done", Some(&sha));
        assert!(o.status.success(), "report done failed: {}", text(&o));
        let e = task_entry(&r, "T-docs");
        assert!(e.contains("done (uncounted)"), "entry: {e}");
    }

    /// S24: done is refused for a task that has a gate
    #[test]
    fn s24_done_refused_for_gated_task() {
        let r = repo();
        register(&r, "T-gated", "src/a.rs", Some("true"));
        let sha = commit_file(&r, "src/a.rs", "// a2\n");
        push(&r);
        let o = report(&r, "T-gated", "done", Some(&sha));
        assert!(
            !o.status.success(),
            "done must be refused for a gated task: {}",
            text(&o)
        );
        let e = task_entry(&r, "T-gated");
        assert!(!e.contains("done"), "task must not be closed: {e}");
        assert!(!e.contains("passed"), "task must not be closed: {e}");
    }

    /// S25: done refuses a commit not on the remote
    #[test]
    fn s25_done_refuses_unpushed_commit() {
        let r = repo();
        register(&r, "T-docs", "docs/notes.md", None);
        let sha = commit_file(&r, "docs/notes.md", "notes\n");
        // not pushed
        let o = report(&r, "T-docs", "done", Some(&sha));
        assert!(
            !o.status.success(),
            "done must be refused for an unpushed commit"
        );
        let e = task_entry(&r, "T-docs");
        assert!(!e.contains("done"), "no outcome may be recorded: {e}");
    }

    /// S26: A one-script gate exiting 0 passes as one test
    #[test]
    fn s26_one_script_gate_counts_as_one_passed_test() {
        let r = repo();
        let marker = r.path().join("gate-ran");
        write_script(
            &r,
            "scripts/gate-one.sh",
            &format!("#!/bin/sh\ntouch '{}'\nexit 0\n", marker.display()),
        );
        let sha = commit_file(&r, "src/a.rs", "// a2\n");
        push(&r);
        register(&r, "T-one", "src/a.rs", Some("scripts/gate-one.sh"));
        let o = report(&r, "T-one", "passed", Some(&sha));
        assert!(o.status.success(), "report passed failed: {}", text(&o));
        assert!(marker.exists(), "gate must be rerun locally");
        let e = task_entry(&r, "T-one");
        assert!(e.contains("passed"), "entry: {e}");
        let compact = e.replace(' ', "");
        assert!(
            compact.contains("\"passed\":1")
                || compact.contains("1passed")
                || compact.contains("tests_passed\":1"),
            "one passed test must be counted: {e}"
        );
    }

    /// S27: With test.remote, passed is read from the remote run
    #[test]
    fn s27_passed_read_from_remote_run() {
        let r = repo();
        let local_marker = r.path().join("local-ran");
        let remote_marker = r.path().join("remote-ran");
        write_script(
            &r,
            "scripts/gate-local.sh",
            &format!(
                "#!/bin/sh\ntouch '{}'\necho 'test result: ok. 1 passed; 0 failed'\nexit 0\n",
                local_marker.display()
            ),
        );
        // The stand-in for the gate as the remote machine runs it: it reports its own counts and
        // never touches the local marker.
        write_script(
            &r,
            "scripts/gate-remote.sh",
            "#!/bin/sh\necho 'test result: ok. 7 passed; 0 failed'\nexit 0\n",
        );
        // A remote runner: it records what it was sent, then runs the batch script it was given
        // (which prints the checkout's HEAD and each command's markers, ADR-2611191120 §5), with
        // the gate swapped for the remote stand-in.
        let remote = write_script(
            &r,
            "remote-runner.sh",
            &format!(
                "#!/bin/sh\necho \"$@\" > '{}'\nscript=$(printf '%s' \"$2\" | sed 's#scripts/gate-local.sh#scripts/gate-remote.sh#g')\nexec sh -c \"$script\"\n",
                remote_marker.display()
            ),
        );
        set_test_remote(&r, remote.to_str().unwrap());
        let sha = commit_file(&r, "src/a.rs", "// a2\n");
        push(&r);
        register(&r, "T-rem", "src/a.rs", Some("scripts/gate-local.sh"));
        let o = report(&r, "T-rem", "passed", Some(&sha));
        assert!(o.status.success(), "report passed failed: {}", text(&o));
        assert!(
            remote_marker.exists(),
            "gate must be sent through test.remote"
        );
        let args = fs::read_to_string(&remote_marker).unwrap_or_default();
        let env_hint = text(&o);
        assert!(
            args.contains(&sha) || args.contains(&sha[..7]) || env_hint.contains(&sha[..7]),
            "remote run must be for the commit: {args}"
        );
        assert!(!local_marker.exists(), "gate must not run locally");
        let e = task_entry(&r, "T-rem");
        assert!(
            e.contains('7'),
            "counts must be those of the remote run: {e}"
        );
    }

    /// S28: Remote failure never falls back to a local run
    #[test]
    fn s28_remote_failure_never_falls_back_locally() {
        // Remote run cannot be obtained.
        {
            let r = repo();
            let local_marker = r.path().join("local-ran");
            write_script(
                &r,
                "scripts/gate-local.sh",
                &format!("#!/bin/sh\ntouch '{}'\nexit 0\n", local_marker.display()),
            );
            let remote = write_script(
                &r,
                "remote-runner.sh",
                "#!/bin/sh\necho unreachable >&2\nexit 2\n",
            );
            set_test_remote(&r, remote.to_str().unwrap());
            let sha = commit_file(&r, "src/a.rs", "// a2\n");
            push(&r);
            register(&r, "T-rem", "src/a.rs", Some("scripts/gate-local.sh"));
            let o = report(&r, "T-rem", "passed", Some(&sha));
            assert!(!o.status.success(), "must not record passed: {}", text(&o));
            assert!(!local_marker.exists(), "must not run the gate locally");
            let e = task_entry(&r, "T-rem");
            assert!(!e.contains("passed"), "entry: {e}");
        }
        // Commit not pushed.
        {
            let r = repo();
            let local_marker = r.path().join("local-ran");
            let remote_marker = r.path().join("remote-ran");
            write_script(
                &r,
                "scripts/gate-local.sh",
                &format!("#!/bin/sh\ntouch '{}'\nexit 0\n", local_marker.display()),
            );
            let remote = write_script(
                &r,
                "remote-runner.sh",
                &format!(
                    "#!/bin/sh\ntouch '{}'\necho 'test result: ok. 3 passed; 0 failed'\nexit 0\n",
                    remote_marker.display()
                ),
            );
            set_test_remote(&r, remote.to_str().unwrap());
            register(&r, "T-rem", "src/a.rs", Some("scripts/gate-local.sh"));
            let sha = commit_file(&r, "src/a.rs", "// a2\n");
            let o = report(&r, "T-rem", "passed", Some(&sha));
            assert!(!o.status.success(), "must not record passed: {}", text(&o));
            assert!(!local_marker.exists(), "must not run the gate locally");
            let e = task_entry(&r, "T-rem");
            assert!(!e.contains("passed"), "entry: {e}");
        }
    }

    /// S29: Released task is listed as released
    #[test]
    fn s29_released_task_listed_as_released() {
        let r = repo();
        register(&r, "T-rel", "src/a.rs", Some("true"));
        let o = hexa(
            &r,
            &["agent", "release", "--task", "T-rel"],
            &[("HEXA_SESSION_ID", "sess-test")],
        );
        assert!(o.status.success(), "release failed: {}", text(&o));
        let e = task_entry(&r, "T-rel");
        assert!(e.contains("released"), "entry: {e}");
        assert!(!e.contains("abandoned"), "entry: {e}");
    }

    /// S30: Outcome labels follow how the task ended
    #[test]
    fn s30_outcome_labels_follow_how_task_ended() {
        let r = repo();
        write_script(&r, "scripts/gate-ok.sh", "#!/bin/sh\nexit 0\n");
        commit_file(&r, "scripts/.keep", "");
        push(&r);

        register(&r, "T-released", "src/a.rs", Some("scripts/gate-ok.sh"));
        register(&r, "T-gateless", "docs/n.md", None);
        register(&r, "T-gated", "src/b.rs", Some("scripts/gate-ok.sh"));

        let o = hexa(
            &r,
            &["agent", "release", "--task", "T-released"],
            &[("HEXA_SESSION_ID", "sess-test")],
        );
        assert!(o.status.success(), "release failed: {}", text(&o));

        let sha = commit_file(&r, "docs/n.md", "n\n");
        push(&r);
        let o = report(&r, "T-gateless", "done", Some(&sha));
        assert!(o.status.success(), "done failed: {}", text(&o));

        let sha2 = commit_file(&r, "src/b.rs", "// b2\n");
        push(&r);
        let o = report(&r, "T-gated", "passed", Some(&sha2));
        assert!(o.status.success(), "passed failed: {}", text(&o));
        let o = report(&r, "T-gated", "done", Some(&sha2));
        assert!(!o.status.success(), "done must be refused on a gated task");

        let rel = task_entry(&r, "T-released");
        assert!(
            rel.contains("released") && !rel.contains("abandoned"),
            "{rel}"
        );
        assert!(!rel.contains("done (uncounted)"), "{rel}");

        let gl = task_entry(&r, "T-gateless");
        assert!(gl.contains("done (uncounted)"), "{gl}");
        assert!(
            !gl.contains("released") && !gl.contains("abandoned"),
            "{gl}"
        );

        let gd = task_entry(&r, "T-gated");
        assert!(gd.contains("passed"), "{gd}");
        assert!(!gd.contains("done (uncounted)"), "{gd}");
        assert!(
            !gd.contains("released") && !gd.contains("abandoned"),
            "{gd}"
        );
    }
}

mod part_4 {
    #![allow(dead_code, unused_imports, clippy::all)]

    use serde_json::Value;
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    const BIN: &str = env!("CARGO_BIN_EXE_hexa");

    const ADR_ACCEPTED: &str = "ADR-2612010001";
    const ADR_SEALED: &str = "ADR-2612010002";
    const ADR_PROPOSED: &str = "ADR-2612010003";
    const ADR_SPEC_PENDING: &str = "ADR-2612010004";

    const PLAN_REL: &str = ".hexa/plans/work.json";

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn hexa(dir: &Path, args: &[&str]) -> Output {
        // A home of its own, beside the repository and outside it: `agent register` writes its run
        // record under $HOME/.hexa, and a confined runner's real home is not writable.
        let home = dir.with_extension("home");
        std::fs::create_dir_all(&home).expect("test home");
        Command::new(BIN)
            .args(args)
            .current_dir(dir)
            .env("HOME", &home)
            .env("HEXA_PERSON", "Test Person")
            .env("HEXA_SESSION_ID", "part4-test-session")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env("NO_COLOR", "1")
            .output()
            .expect("hexa runs")
    }

    fn adr_text(id: &str, status: &str) -> String {
        format!(
            "# {id}: A test decision\n\n\
         **Status:** {status}\n\
         **Date:** 2026-12-01\n\n\
         ## Context\n\nTest context.\n\n\
         ## Decision\n\n\
         1. **`hexa thing` does a thing.** It does it.\n\n\
         ## Consequences\n\n- None.\n"
        )
    }

    fn write(dir: &Path, rel: &str, content: &str) {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }

    fn task(id: &str, adr: &str, files: &[&str], deps: &[&str], status: &str) -> Value {
        serde_json::json!({
            "id": id,
            "name": format!("task {id}"),
            "adr": adr,
            "files": files,
            "deps": deps,
            "gate": format!("scripts/gate-{}.sh", id.to_lowercase()),
            "status": status,
        })
    }

    fn plan_with(tasks: Vec<Value>) -> Value {
        serde_json::json!({
            "name": "work",
            "phases": [
                { "id": "P1", "name": "Phase 1", "tasks": tasks }
            ]
        })
    }

    struct Repo {
        _tmp: tempfile::TempDir,
        root: PathBuf,
    }

    impl Repo {
        fn plan_path(&self) -> PathBuf {
            self.root.join(PLAN_REL)
        }
        fn plan_arg(&self) -> String {
            PLAN_REL.to_string()
        }
        fn plan_bytes(&self) -> Vec<u8> {
            fs::read(self.plan_path()).expect("plan file exists")
        }
        fn plan_json(&self) -> Value {
            serde_json::from_slice(&self.plan_bytes()).expect("plan is JSON")
        }
        fn run(&self, args: &[&str]) -> Output {
            hexa(&self.root, args)
        }
    }

    fn setup(plan: Value) -> Repo {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        git(&root, &["init", "-q", "-b", "main"]);
        git(&root, &["config", "user.name", "Checkout User"]);
        git(&root, &["config", "user.email", "checkout@example.invalid"]);
        git(&root, &["config", "hexa.person", "Test Person"]);
        git(&root, &["config", "commit.gpgsign", "false"]);

        write(
            &root,
            &format!("docs/adrs/{ADR_ACCEPTED}.md"),
            &adr_text(ADR_ACCEPTED, "Accepted"),
        );
        write(
            &root,
            &format!("docs/adrs/{ADR_SEALED}.md"),
            &adr_text(ADR_SEALED, "Accepted"),
        );
        write(
            &root,
            &format!("docs/adrs/{ADR_PROPOSED}.md"),
            &adr_text(ADR_PROPOSED, "Proposed"),
        );
        write(
            &root,
            &format!("docs/adrs/{ADR_SPEC_PENDING}.md"),
            &adr_text(ADR_SPEC_PENDING, "Accepted"),
        );

        // A sealed (accepted) spec listing src/sealed.rs.
        let sealed_spec = serde_json::json!({
            "adr": ADR_SEALED,
            "status": "accepted",
            "accepted": { "by": "Test Person", "at": "2026-12-01T00:00:00Z" },
            "sealed": true,
            "files": ["src/sealed.rs"],
            "tests": [{ "path": "src/sealed.rs" }],
            "scenarios": []
        });
        write(
            &root,
            &format!(".hexa/specs/{ADR_SEALED}.json"),
            &serde_json::to_string_pretty(&sealed_spec).unwrap(),
        );

        // An unaccepted spec for an accepted ADR.
        let pending_spec = serde_json::json!({
            "adr": ADR_SPEC_PENDING,
            "status": "draft",
            "scenarios": []
        });
        write(
            &root,
            &format!(".hexa/specs/{ADR_SPEC_PENDING}.json"),
            &serde_json::to_string_pretty(&pending_spec).unwrap(),
        );

        for f in [
            "src/a.rs",
            "src/b.rs",
            "src/c.rs",
            "src/d.rs",
            "src/e.rs",
            "src/f.rs",
            "src/t1.rs",
            "src/sealed.rs",
        ] {
            write(&root, f, "// file\n");
        }
        write(&root, "scripts/gate-a.sh", "#!/bin/sh\nexit 0\n");

        write(
            &root,
            PLAN_REL,
            &serde_json::to_string_pretty(&plan).unwrap(),
        );

        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-q", "-m", "fixture"]);

        Repo { _tmp: tmp, root }
    }

    fn base_plan() -> Value {
        plan_with(vec![task("T1", ADR_ACCEPTED, &["src/t1.rs"], &[], "done")])
    }

    fn parse_json_text(text: &str) -> Option<Value> {
        let t = text.trim();
        if t.is_empty() {
            return None;
        }
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            return Some(v);
        }
        for line in t.lines().rev() {
            if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                if v.is_object() {
                    return Some(v);
                }
            }
        }
        if let (Some(s), Some(e)) = (t.find('{'), t.rfind('}')) {
            if s < e {
                if let Ok(v) = serde_json::from_str::<Value>(&t[s..=e]) {
                    return Some(v);
                }
            }
        }
        None
    }

    fn output_json(out: &Output) -> Value {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        parse_json_text(&stdout)
            .or_else(|| parse_json_text(&stderr))
            .unwrap_or_else(|| panic!("no JSON in output\nstdout: {stdout}\nstderr: {stderr}"))
    }

    fn find_error_obj(v: &Value) -> Option<Value> {
        match v {
            Value::Object(m) => {
                if m.contains_key("code") && m.contains_key("hint") {
                    return Some(v.clone());
                }
                for (_, child) in m {
                    if let Some(e) = find_error_obj(child) {
                        return Some(e);
                    }
                }
                None
            }
            Value::Array(a) => a.iter().find_map(find_error_obj),
            _ => None,
        }
    }

    /// Asserts a structured refusal and returns the error object.
    fn assert_refusal(out: &Output) -> Value {
        assert!(
            !out.status.success(),
            "expected refusal, got success\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let json = output_json(out);
        let err = find_error_obj(&json).unwrap_or_else(|| panic!("no structured error in {json}"));
        for key in ["code", "hint", "field", "retryable"] {
            assert!(err.get(key).is_some(), "error lacks `{key}`: {err}");
        }
        assert!(
            err["code"].as_str().map(|s| !s.is_empty()).unwrap_or(false),
            "code must be a non-empty string: {err}"
        );
        assert!(
            err["hint"].as_str().map(|s| !s.is_empty()).unwrap_or(false),
            "hint must be a non-empty string: {err}"
        );
        assert!(
            err["retryable"].is_boolean(),
            "retryable must be a bool: {err}"
        );
        err
    }

    /// Finds a task by id in the plan, returning (task, phase id if nested).
    fn find_task(plan: &Value, id: &str) -> Option<(Value, Option<String>)> {
        if let Some(phases) = plan.get("phases").and_then(|p| p.as_array()) {
            for ph in phases {
                let pid = ph.get("id").and_then(|x| x.as_str()).map(String::from);
                if let Some(tasks) = ph.get("tasks").and_then(|t| t.as_array()) {
                    for t in tasks {
                        if t.get("id").and_then(|x| x.as_str()) == Some(id) {
                            return Some((t.clone(), pid));
                        }
                    }
                }
            }
        }
        if let Some(tasks) = plan.get("tasks").and_then(|t| t.as_array()) {
            for t in tasks {
                if t.get("id").and_then(|x| x.as_str()) == Some(id) {
                    let pid = t.get("phase").and_then(|x| x.as_str()).map(String::from);
                    return Some((t.clone(), pid));
                }
            }
        }
        None
    }

    fn str_list(v: &Value) -> Vec<String> {
        match v {
            Value::Array(a) => a
                .iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect(),
            Value::String(s) => s
                .split(|c| c == ',' || c == ' ')
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect(),
            _ => vec![],
        }
    }

    fn add_args<'a>(
        plan: &'a str,
        adr: &'a str,
        task: &'a str,
        files: &'a str,
        gate: &'a str,
    ) -> Vec<&'a str> {
        vec![
            "plan", "add", plan, "--adr", adr, "--phase", "P1", "--task", task, "--name", "x",
            "--files", files, "--deps", "T1", "--gate", gate,
        ]
    }

    fn item_id(v: &Value) -> Option<String> {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Object(m) => m
                .get("id")
                .or_else(|| m.get("task"))
                .and_then(|x| x.as_str())
                .map(String::from),
            _ => None,
        }
    }

    fn ready_ids(json: &Value) -> Vec<String> {
        json.get("ready")
            .and_then(|r| r.as_array())
            .map(|a| a.iter().filter_map(item_id).collect())
            .unwrap_or_default()
    }

    fn held_entry(json: &Value, id: &str) -> Option<String> {
        let held = json.get("held")?;
        match held {
            Value::Array(a) => a
                .iter()
                .find(|x| item_id(x).as_deref() == Some(id))
                .map(|x| x.to_string()),
            Value::Object(m) => m.get(id).map(|x| x.to_string()),
            _ => None,
        }
    }

    fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let p = entry.path();
                let rel = p.strip_prefix(base).unwrap().to_path_buf();
                let rel_s = rel.to_string_lossy().to_string();
                if rel_s == ".git/index"
                    || rel_s.starts_with(".git/logs")
                    || rel_s.starts_with(".git/objects")
                {
                    continue;
                }
                if p.is_dir() {
                    walk(base, &p, out);
                } else if p.is_file() {
                    out.insert(rel, fs::read(&p).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(root, root, &mut out);
        out
    }

    fn register(repo: &Repo, task: &str, files: &str) -> Output {
        repo.run(&[
            "agent", "register", "--plan", PLAN_REL, "--task", task, "--files", files,
        ])
    }

    /// S31: plan add adds a task from an accepted ADR
    #[test]
    fn s31_plan_add_adds_task_from_accepted_adr() {
        let repo = setup(base_plan());
        let plan = repo.plan_arg();
        let out = repo.run(&add_args(
            &plan,
            ADR_ACCEPTED,
            "T2",
            "src/a.rs",
            "scripts/gate-a.sh",
        ));
        assert!(
            out.status.success(),
            "plan add failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let json = repo.plan_json();
        let (t2, phase) = find_task(&json, "T2").expect("T2 is in the plan");
        assert_eq!(phase.as_deref(), Some("P1"), "T2 is under P1: {t2}");
        assert_eq!(t2["adr"].as_str(), Some(ADR_ACCEPTED), "adr: {t2}");
        assert_eq!(t2["name"].as_str(), Some("x"), "name: {t2}");
        assert_eq!(
            str_list(&t2["files"]),
            vec!["src/a.rs".to_string()],
            "files: {t2}"
        );
        assert_eq!(str_list(&t2["deps"]), vec!["T1".to_string()], "deps: {t2}");
        assert_eq!(t2["gate"].as_str(), Some("scripts/gate-a.sh"), "gate: {t2}");
        assert!(find_task(&json, "T1").is_some(), "T1 is kept");
    }

    /// S32: dry-run reports without writing
    #[test]
    fn s32_plan_add_dry_run_reports_without_writing() {
        let repo = setup(base_plan());
        let before = repo.plan_bytes();
        let plan = repo.plan_arg();
        let mut args = add_args(&plan, ADR_ACCEPTED, "T2", "src/a.rs", "scripts/gate-a.sh");
        args.push("--dry-run");
        let out = repo.run(&args);
        assert!(
            out.status.success(),
            "dry-run failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let json = output_json(&out);
        let text = json.to_string();
        assert!(text.contains("T2"), "dry-run reports the task: {text}");
        assert!(
            text.contains("src/a.rs"),
            "dry-run reports the files: {text}"
        );
        assert_eq!(repo.plan_bytes(), before, "plan file is unchanged");
    }

    /// S33: plan add refuses an unaccepted ADR
    #[test]
    fn s33_plan_add_refuses_unaccepted_adr() {
        let repo = setup(base_plan());
        let before = repo.plan_bytes();
        let plan = repo.plan_arg();
        let out = repo.run(&add_args(
            &plan,
            ADR_PROPOSED,
            "T2",
            "src/a.rs",
            "scripts/gate-a.sh",
        ));
        let err = assert_refusal(&out);
        assert!(
            err["field"].as_str().unwrap_or("").contains("adr"),
            "field names the adr: {err}"
        );
        assert_eq!(repo.plan_bytes(), before, "plan unchanged");
    }

    /// S34: plan add refuses an empty gate without --uncounted
    #[test]
    fn s34_plan_add_refuses_empty_gate() {
        let repo = setup(base_plan());
        let before = repo.plan_bytes();
        let plan = repo.plan_arg();
        let out = repo.run(&add_args(&plan, ADR_ACCEPTED, "T2", "src/a.rs", ""));
        let err = assert_refusal(&out);
        assert!(
            err["field"].as_str().unwrap_or("").contains("gate"),
            "field names the gate: {err}"
        );
        assert_eq!(repo.plan_bytes(), before, "plan unchanged");
    }

    /// S35: plan add refuses a file listed by a sealed spec
    #[test]
    fn s35_plan_add_refuses_sealed_spec_file() {
        let repo = setup(base_plan());
        let before = repo.plan_bytes();
        let plan = repo.plan_arg();
        let out = repo.run(&add_args(
            &plan,
            ADR_ACCEPTED,
            "T2",
            "src/sealed.rs",
            "scripts/gate-a.sh",
        ));
        let err = assert_refusal(&out);
        assert!(
            err["field"].as_str().unwrap_or("").contains("file"),
            "field names the files: {err}"
        );
        assert_eq!(repo.plan_bytes(), before, "plan unchanged");
    }

    /// S36: Every refusal leaves the plan unchanged and is structured
    #[test]
    fn s36_every_refusal_structured_and_plan_byte_identical() {
        let cases: Vec<(&str, Vec<&str>)> = vec![
            (
                "unknown adr",
                vec![
                    "--adr",
                    "ADR-2601010000",
                    "--task",
                    "T2",
                    "--files",
                    "src/a.rs",
                    "--deps",
                    "T1",
                    "--gate",
                    "scripts/gate-a.sh",
                ],
            ),
            (
                "unaccepted adr",
                vec![
                    "--adr",
                    ADR_PROPOSED,
                    "--task",
                    "T2",
                    "--files",
                    "src/a.rs",
                    "--deps",
                    "T1",
                    "--gate",
                    "scripts/gate-a.sh",
                ],
            ),
            (
                "duplicate task id",
                vec![
                    "--adr",
                    ADR_ACCEPTED,
                    "--task",
                    "T1",
                    "--files",
                    "src/a.rs",
                    "--gate",
                    "scripts/gate-a.sh",
                ],
            ),
            (
                "missing dep",
                vec![
                    "--adr",
                    ADR_ACCEPTED,
                    "--task",
                    "T2",
                    "--files",
                    "src/a.rs",
                    "--deps",
                    "T99",
                    "--gate",
                    "scripts/gate-a.sh",
                ],
            ),
            (
                "file outside project",
                vec![
                    "--adr",
                    ADR_ACCEPTED,
                    "--task",
                    "T2",
                    "--files",
                    "../outside.rs",
                    "--deps",
                    "T1",
                    "--gate",
                    "scripts/gate-a.sh",
                ],
            ),
            (
                "empty gate",
                vec![
                    "--adr",
                    ADR_ACCEPTED,
                    "--task",
                    "T2",
                    "--files",
                    "src/a.rs",
                    "--deps",
                    "T1",
                    "--gate",
                    "",
                ],
            ),
            (
                "sealed spec file",
                vec![
                    "--adr",
                    ADR_ACCEPTED,
                    "--task",
                    "T2",
                    "--files",
                    "src/sealed.rs",
                    "--deps",
                    "T1",
                    "--gate",
                    "scripts/gate-a.sh",
                ],
            ),
        ];
        for (label, rest) in cases {
            let repo = setup(base_plan());
            let before = repo.plan_bytes();
            let plan = repo.plan_arg();
            let mut args = vec!["plan", "add", plan.as_str(), "--phase", "P1", "--name", "x"];
            args.extend(rest);
            let out = repo.run(&args);
            let _ = std::panic::catch_unwind(|| ()).ok();
            assert!(!out.status.success(), "case `{label}` must be refused");
            let json = output_json(&out);
            let err = find_error_obj(&json)
                .unwrap_or_else(|| panic!("case `{label}`: no structured error in {json}"));
            for key in ["code", "hint", "field", "retryable"] {
                assert!(
                    err.get(key).is_some(),
                    "case `{label}`: error lacks `{key}`: {err}"
                );
            }
            assert!(
                err["retryable"].is_boolean(),
                "case `{label}`: retryable bool: {err}"
            );
            assert_eq!(
                repo.plan_bytes(),
                before,
                "case `{label}`: plan byte-identical"
            );
        }
    }

    fn ready_plan() -> Value {
        plan_with(vec![
            task("T1", ADR_ACCEPTED, &["src/t1.rs"], &[], "done"),
            task("T2", ADR_ACCEPTED, &["src/a.rs"], &["T1"], "todo"),
            task("T3", ADR_ACCEPTED, &["src/b.rs"], &["T2"], "todo"),
            task("T4", ADR_ACCEPTED, &["src/d.rs"], &[], "todo"),
            task("R", ADR_ACCEPTED, &["src/d.rs"], &[], "todo"),
        ])
    }

    /// S37: plan ready lists ready tasks and reasons for held ones
    #[test]
    fn s37_plan_ready_lists_ready_and_held_reasons() {
        let repo = setup(ready_plan());
        let reg = register(&repo, "R", "src/d.rs");
        assert!(
            reg.status.success(),
            "register R failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&reg.stdout),
            String::from_utf8_lossy(&reg.stderr)
        );
        let plan = repo.plan_arg();
        let out = repo.run(&["plan", "ready", &plan, "--json"]);
        assert!(
            out.status.success(),
            "plan ready failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let json = output_json(&out);
        let ready = ready_ids(&json);
        assert!(ready.contains(&"T2".to_string()), "T2 ready: {json}");
        assert!(!ready.contains(&"T3".to_string()), "T3 not ready: {json}");
        assert!(!ready.contains(&"T4".to_string()), "T4 not ready: {json}");
        let t3 = held_entry(&json, "T3").unwrap_or_else(|| panic!("T3 held: {json}"));
        assert!(t3.contains("deps"), "T3 held with deps: {t3}");
        let t4 = held_entry(&json, "T4").unwrap_or_else(|| panic!("T4 held: {json}"));
        assert!(t4.contains("leased-by"), "T4 held with leased-by: {t4}");
        assert!(t4.contains('R'), "T4 held by R: {t4}");
    }

    /// S38: Tasks of an unaccepted ADR or spec are held back
    #[test]
    fn s38_unaccepted_adr_or_spec_held_back() {
        let plan_json = plan_with(vec![
            task("T1", ADR_ACCEPTED, &["src/t1.rs"], &[], "done"),
            task("T5", ADR_PROPOSED, &["src/e.rs"], &["T1"], "todo"),
            task("T6", ADR_SPEC_PENDING, &["src/f.rs"], &["T1"], "todo"),
        ]);
        let repo = setup(plan_json);
        let plan = repo.plan_arg();
        let out = repo.run(&["plan", "ready", &plan]);
        assert!(
            out.status.success(),
            "plan ready failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let json = output_json(&out);
        let ready = ready_ids(&json);
        assert!(!ready.contains(&"T5".to_string()), "T5 not ready: {json}");
        assert!(!ready.contains(&"T6".to_string()), "T6 not ready: {json}");
        let t5 = held_entry(&json, "T5").unwrap_or_else(|| panic!("T5 held: {json}"));
        assert!(t5.contains("adr-not-accepted"), "T5 reason: {t5}");
        let t6 = held_entry(&json, "T6").unwrap_or_else(|| panic!("T6 held: {json}"));
        assert!(t6.contains("spec-not-accepted"), "T6 reason: {t6}");
    }

    /// S39: plan ready changes nothing
    #[test]
    fn s39_plan_ready_changes_nothing() {
        let repo = setup(ready_plan());
        let reg = register(&repo, "R", "src/d.rs");
        assert!(
            reg.status.success(),
            "register R failed: {}",
            String::from_utf8_lossy(&reg.stderr)
        );
        let before = snapshot(&repo.root);
        let plan = repo.plan_arg();
        let out = repo.run(&["plan", "ready", &plan]);
        assert!(
            out.status.success(),
            "plan ready failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let json = output_json(&out);
        assert!(
            json.get("ready").is_some(),
            "plan ready reports a ready list: {json}"
        );
        let after = snapshot(&repo.root);
        let changed: Vec<_> = before
            .keys()
            .chain(after.keys())
            .filter(|k| before.get(*k) != after.get(*k))
            .cloned()
            .collect();
        assert!(changed.is_empty(), "plan ready changed files: {changed:?}");

        // Running it again lists the same ready set: no task was claimed.
        let again = output_json(&repo.run(&["plan", "ready", &plan]));
        assert_eq!(ready_ids(&json), ready_ids(&again), "no task claimed");
    }

    /// S40: Registering a ready task removes it from the pool
    #[test]
    fn s40_registering_ready_task_removes_it_from_pool() {
        let repo = setup(ready_plan());
        let plan = repo.plan_arg();
        let first = repo.run(&["plan", "ready", &plan, "--json"]);
        assert!(
            first.status.success(),
            "plan ready failed: {}",
            String::from_utf8_lossy(&first.stderr)
        );
        let first_json = output_json(&first);
        assert!(
            ready_ids(&first_json).contains(&"T2".to_string()),
            "T2 is ready first: {first_json}"
        );

        let reg = register(&repo, "T2", "src/a.rs");
        assert!(
            reg.status.success(),
            "register T2 failed\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&reg.stdout),
            String::from_utf8_lossy(&reg.stderr)
        );

        let second = repo.run(&["plan", "ready", &plan, "--json"]);
        assert!(
            second.status.success(),
            "plan ready failed: {}",
            String::from_utf8_lossy(&second.stderr)
        );
        let second_json = output_json(&second);
        assert!(
            !ready_ids(&second_json).contains(&"T2".to_string()),
            "T2 no longer ready: {second_json}"
        );
    }
}

mod part_5 {
    #![allow(dead_code, unused_imports, clippy::all)]

    use serde_json::Value;
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    const ADR_ID: &str = "ADR-2612010001";
    const PLAN_REL: &str = "docs/plans/work.json";

    fn hexa(dir: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(args)
            .current_dir(dir)
            .env("HEXA_PERSON", "Test Person")
            .env("NO_COLOR", "1")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .env_remove("HEXA_SESSION_ID")
            .output()
            .expect("failed to run hexa binary")
    }

    fn git(dir: &Path, args: &[&str]) {
        let st = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git");
        assert!(
            st.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&st.stderr)
        );
    }

    fn parse_json_text(text: &str) -> Option<Value> {
        let t = text.trim();
        if t.is_empty() {
            return None;
        }
        if let Ok(v) = serde_json::from_str::<Value>(t) {
            return Some(v);
        }
        let mut found = None;
        for line in t.lines() {
            if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                if v.is_object() || v.is_array() {
                    found = Some(v);
                }
            }
        }
        found
    }

    fn json_of(out: &Output) -> Option<Value> {
        parse_json_text(&String::from_utf8_lossy(&out.stdout))
            .or_else(|| parse_json_text(&String::from_utf8_lossy(&out.stderr)))
    }

    fn find_structured_error(v: &Value) -> Option<&Value> {
        match v {
            Value::Object(m) => {
                if m.contains_key("code")
                    && m.contains_key("hint")
                    && m.contains_key("field")
                    && m.contains_key("retryable")
                {
                    return Some(v);
                }
                m.values().find_map(find_structured_error)
            }
            Value::Array(a) => a.iter().find_map(find_structured_error),
            _ => None,
        }
    }

    fn assert_structured_error(out: &Output, ctx: &str) {
        let v = json_of(out);
        assert!(
            v.is_some(),
            "{}: error output is not JSON.\nstdout: {}\nstderr: {}",
            ctx,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let v = v.unwrap();
        let e = find_structured_error(&v);
        assert!(
            e.is_some(),
            "{}: JSON error lacks code/hint/field/retryable: {}",
            ctx,
            v
        );
        let e = e.unwrap();
        assert!(
            e["code"].is_string(),
            "{}: code must be a string: {}",
            ctx,
            e
        );
        assert!(
            e["retryable"].is_boolean(),
            "{}: retryable must be a bool: {}",
            ctx,
            e
        );
    }

    fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(root: &Path, dir: &Path, acc: &mut BTreeMap<PathBuf, Vec<u8>>) {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    let name = e.file_name();
                    if name == ".git" {
                        continue;
                    }
                    if p.is_dir() {
                        walk(root, &p, acc);
                    } else if let Ok(bytes) = std::fs::read(&p) {
                        acc.insert(p.strip_prefix(root).unwrap().to_path_buf(), bytes);
                    }
                }
            }
        }
        let mut acc = BTreeMap::new();
        walk(root, root, &mut acc);
        acc
    }

    fn write(root: &Path, rel: &str, body: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    /// Builds a git project with an accepted ADR and an empty plan.
    fn project() -> tempfile::TempDir {
        let td = tempfile::tempdir().unwrap();
        let d = td.path();
        git(d, &["init", "-q"]);
        git(d, &["config", "user.name", "checkout user"]);
        git(d, &["config", "user.email", "checkout@example.invalid"]);
        git(d, &["config", "hexa.person", "Test Person"]);
        let _ = hexa(d, &["init"]);
        for f in ["a", "b", "c", "d"] {
            write(d, &format!("src/{}.rs", f), "// file\n");
        }
        write(
        d,
        &format!("docs/adrs/{}-test-plan.md", ADR_ID),
        &format!(
            "# {}: test plan ADR\n\n**Status:** Accepted\n> 2026-12-01 Accepted: test\n**Date:** 2026-12-01\n\n## Context\n\nTest.\n\n## Decision\n\n1. **`hexa plan ready` lists ready tasks.** Text.\n\n## Consequences\n\nNone.\n",
            ADR_ID
        ),
    );
        let _ = hexa(d, &["plan", "create", PLAN_REL]);
        if !d.join(PLAN_REL).exists() {
            write(
                d,
                PLAN_REL,
                r#"{"name":"work","phases":[{"id":"p1","tasks":[]},{"id":"p2","tasks":[]}]}"#,
            );
        }
        git(d, &["add", "-A"]);
        git(d, &["commit", "-q", "-m", "init"]);
        td
    }

    fn plan_add(
        d: &Path,
        phase: &str,
        task: &str,
        file: &str,
        deps: Option<&str>,
        extra: &[&str],
    ) -> Output {
        let mut args = vec![
            "plan",
            "add",
            PLAN_REL,
            "--adr",
            ADR_ID,
            "--phase",
            phase,
            "--task",
            task,
            "--name",
            task,
            "--files",
            file,
            "--gate",
            "cargo test",
        ];
        if let Some(dp) = deps {
            args.push("--deps");
            args.push(dp);
        }
        args.extend_from_slice(extra);
        hexa(d, &args)
    }

    fn task_id(v: &Value) -> Option<String> {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Object(m) => ["task", "id", "task_id"]
                .iter()
                .find_map(|k| m.get(*k).and_then(|x| x.as_str()).map(String::from)),
            _ => None,
        }
    }

    fn reasons_of(v: &Value) -> Vec<String> {
        let mut out = Vec::new();
        if let Value::Object(m) = v {
            for k in ["reason", "reasons", "held_by", "why"] {
                match m.get(k) {
                    Some(Value::String(s)) => out.push(s.clone()),
                    Some(Value::Array(a)) => {
                        out.extend(a.iter().filter_map(|x| x.as_str().map(String::from)))
                    }
                    _ => {}
                }
            }
        }
        out
    }

    /// Returns (ready ids in order, held (id, reasons)).
    fn ready_and_held(v: &Value) -> (Vec<String>, Vec<(String, Vec<String>)>) {
        let ready: Vec<String> = v
            .get("ready")
            .and_then(|r| r.as_array())
            .map(|a| a.iter().filter_map(task_id).collect())
            .unwrap_or_default();
        let mut held = Vec::new();
        for k in ["held", "held_back", "blocked", "not_ready", "waiting"] {
            if let Some(a) = v.get(k).and_then(|x| x.as_array()) {
                for t in a {
                    if let Some(id) = task_id(t) {
                        held.push((id, reasons_of(t)));
                    }
                }
            }
        }
        (ready, held)
    }

    /// S41: Ready set is exactly the defined set, in plan order
    #[test]
    fn s41_ready_set_is_exactly_the_defined_set_in_plan_order() {
        let td = project();
        let d = td.path();
        for (phase, task, file, deps) in [
            ("p1", "t1", "src/a.rs", None),
            ("p1", "t2", "src/b.rs", Some("t1")),
            ("p2", "t3", "src/c.rs", None),
            ("p2", "t4", "src/d.rs", None),
        ] {
            let out = plan_add(d, phase, task, file, deps, &[]);
            assert!(
                out.status.success(),
                "plan add {} failed: {}{}",
                task,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }

        let out = hexa(d, &["plan", "ready", PLAN_REL, "--json"]);
        assert!(
            out.status.success(),
            "plan ready failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v = json_of(&out);
        assert!(v.is_some(), "plan ready must output JSON");
        let v = v.unwrap();
        let (ready, held) = ready_and_held(&v);
        assert_eq!(
            ready,
            vec!["t1", "t3", "t4"],
            "ready set/order wrong: {}",
            v
        );
        let t2 = held.iter().find(|(id, _)| id == "t2");
        assert!(t2.is_some(), "t2 must be held: {}", v);
        let t2 = t2.unwrap();
        assert!(
            t2.1.iter().any(|r| r == "deps"),
            "t2 must be held for deps: {}",
            v
        );
        assert!(!ready.contains(&"t2".to_string()));

        let reason_re =
            regex::Regex::new(r"^(deps|leased-by \S+|adr-not-accepted|spec-not-accepted)$")
                .unwrap();
        for (id, rs) in &held {
            assert!(!rs.is_empty(), "held task {} carries no reason: {}", id, v);
            for r in rs {
                assert!(
                    reason_re.is_match(r),
                    "held task {} has invalid reason {:?}",
                    id,
                    r
                );
            }
        }

        let reg = hexa(
            d,
            &[
                "agent",
                "register",
                "--plan",
                PLAN_REL,
                "--task",
                "t3",
                "--files",
                "src/c.rs,src/d.rs",
            ],
        );
        if reg.status.success() {
            let out = hexa(d, &["plan", "ready", PLAN_REL, "--json"]);
            assert!(out.status.success());
            let v = json_of(&out);
            assert!(v.is_some(), "plan ready must output JSON");
            let v = v.unwrap();
            let (ready, held) = ready_and_held(&v);
            assert_eq!(ready, vec!["t1"], "after claim only t1 is ready: {}", v);
            let t4 = held.iter().find(|(id, _)| id == "t4");
            assert!(t4.is_some(), "t4 must be held: {}", v);
            let t4 = t4.unwrap();
            assert!(
                t4.1.iter().any(|r| r == "leased-by t3"),
                "t4 must be leased-by t3: {}",
                v
            );
            for (id, rs) in &held {
                for r in rs {
                    assert!(
                        reason_re.is_match(r),
                        "held task {} has invalid reason {:?}",
                        id,
                        r
                    );
                }
            }
        }
    }

    /// S42: New verbs emit JSON when not on a terminal and have describe entries
    #[test]
    fn s42_new_verbs_emit_json_and_have_describe_entries() {
        let td = project();
        let d = td.path();
        let add = plan_add(d, "p1", "t1", "src/a.rs", None, &[]);
        assert!(
            add.status.success(),
            "plan add failed: {}",
            String::from_utf8_lossy(&add.stderr)
        );

        let out = hexa(d, &["plan", "ready", PLAN_REL]);
        assert!(
            out.status.success(),
            "plan ready failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        let parsed = serde_json::from_str::<Value>(stdout.trim());
        assert!(
            parsed.is_ok(),
            "plan ready output on a pipe is not JSON: {}",
            stdout
        );

        let desc = hexa(d, &["describe"]);
        assert!(
            desc.status.success(),
            "describe failed: {}",
            String::from_utf8_lossy(&desc.stderr)
        );
        let dv = json_of(&desc);
        assert!(dv.is_some(), "describe must output JSON on a pipe");
        let text = dv.unwrap().to_string();
        for verb in ["plan add", "plan ready", "spec drop"] {
            assert!(text.contains(verb), "describe lacks entry for `{}`", verb);
        }
        assert!(
            text.contains("agent report"),
            "describe lacks `agent report`"
        );
        let re = regex::Regex::new(r"passed\|failed\|killed\|done|\bdone\b").unwrap();
        assert!(
            re.is_match(&text),
            "describe lacks `agent report --outcome done`"
        );
    }

    /// S43: A new-verb error without structured fields is not acceptable
    #[test]
    fn s43_spec_drop_unknown_scenario_returns_structured_json_error() {
        let td = project();
        let d = td.path();
        let out = hexa(
            d,
            &[
                "spec",
                "drop",
                ADR_ID,
                "S999",
                "--reason",
                "no such scenario",
            ],
        );
        assert!(
            !out.status.success(),
            "spec drop on unknown scenario must fail"
        );
        assert_structured_error(&out, "spec drop unknown scenario");
    }

    /// S44: Every new write verb supports dry-run and structured errors
    #[test]
    fn s44_new_write_verbs_support_dry_run_and_structured_errors() {
        let td = project();
        let d = td.path();
        let base = plan_add(d, "p1", "t1", "src/a.rs", None, &[]);
        assert!(
            base.status.success(),
            "plan add failed: {}",
            String::from_utf8_lossy(&base.stderr)
        );

        let before = snapshot(d);
        let out = plan_add(d, "p1", "t2", "src/b.rs", Some("t1"), &["--dry-run"]);
        assert!(
            out.status.success(),
            "dry-run plan add failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            before,
            snapshot(d),
            "plan add --dry-run wrote to the project"
        );

        let failing: Vec<Vec<&str>> = vec![
            vec![
                "plan",
                "add",
                PLAN_REL,
                "--adr",
                ADR_ID,
                "--phase",
                "p1",
                "--task",
                "t1",
                "--name",
                "dup",
                "--files",
                "src/b.rs",
                "--gate",
                "cargo test",
                "--dry-run",
            ],
            vec![
                "plan",
                "add",
                PLAN_REL,
                "--adr",
                ADR_ID,
                "--phase",
                "p1",
                "--task",
                "t9",
                "--name",
                "x",
                "--files",
                "src/b.rs",
                "--deps",
                "nope",
                "--gate",
                "cargo test",
                "--dry-run",
            ],
            vec![
                "plan",
                "add",
                PLAN_REL,
                "--adr",
                "ADR-1101010101",
                "--phase",
                "p1",
                "--task",
                "t8",
                "--name",
                "x",
                "--files",
                "src/b.rs",
                "--gate",
                "cargo test",
                "--dry-run",
            ],
            vec![
                "plan",
                "add",
                PLAN_REL,
                "--adr",
                ADR_ID,
                "--phase",
                "p1",
                "--task",
                "t7",
                "--name",
                "x",
                "--files",
                "../outside.rs",
                "--gate",
                "cargo test",
                "--dry-run",
            ],
            vec![
                "plan",
                "add",
                PLAN_REL,
                "--adr",
                ADR_ID,
                "--phase",
                "p1",
                "--task",
                "t6",
                "--name",
                "x",
                "--files",
                "src/b.rs",
                "--gate",
                "",
                "--dry-run",
            ],
        ];
        for args in &failing {
            let before = snapshot(d);
            let out = hexa(d, args);
            assert!(!out.status.success(), "expected refusal for {:?}", args);
            assert_structured_error(&out, &format!("{:?}", args));
            assert_eq!(
                before,
                snapshot(d),
                "failing dry-run {:?} wrote to the project",
                args
            );
        }

        let before = snapshot(d);
        let out = hexa(
            d,
            &[
                "spec",
                "drop",
                ADR_ID,
                "S1",
                "--reason",
                "untestable",
                "--dry-run",
            ],
        );
        assert_eq!(
            before,
            snapshot(d),
            "spec drop --dry-run wrote to the project"
        );
        if !out.status.success() {
            assert_structured_error(&out, "spec drop --dry-run");
        }
    }
}
