//! ADR-2611291345: repeated evals compared against a measured noise floor.
//! The scenarios that go through the verbs: `hexa eval run --repeat`,
//! `hexa bench agentic --repeat`, `hexa eval compare`, `hexa eval baseline
//! --aa`, and the source rule on `hexa-core/src/domain/eval_stats.rs`.
//! Written from the accepted spec `docs/specs/ADR-2611291345.json` before
//! the code.
//!
//! No test here runs a model or spends anything: a stand-in `claude` replays
//! a transcript, and the bench runs against a local model double.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

/// A repository to run hexa from, and a HEXA_HOME of its own.
struct Here {
    repo: tempfile::TempDir,
    home: tempfile::TempDir,
}

struct Out {
    code: i32,
    stdout: String,
    all: String,
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(ok.success(), "git {args:?}");
}

/// A committed repository whose daily budget is `budget` dollars.
fn here(budget: f64) -> Here {
    let repo = tempfile::tempdir().unwrap();
    git(repo.path(), &["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(repo.path().join(".hexa")).unwrap();
    std::fs::write(
        repo.path().join(".hexa/project.json"),
        json!({ "name": "t", "inference": { "budget_usd_per_day": budget } }).to_string(),
    )
    .unwrap();
    std::fs::write(repo.path().join("README.md"), "mine\n").unwrap();
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-qm", "x"]);
    Here { repo, home: tempfile::tempdir().unwrap() }
}

impl Here {
    fn hexa(&self, args: &[&str], env: &[(&str, String)]) -> Out {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
        c.args(args)
            .current_dir(self.repo.path())
            .env("HEXA_HOME", self.home.path())
            .env("HEXA_NO_CLAUDE_MODS", "1")
            .env("NO_COLOR", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t");
        for (k, v) in env {
            c.env(k, v);
        }
        let out = c.output().unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let all = format!("{stdout}{}", String::from_utf8_lossy(&out.stderr));
        Out { code: out.status.code().unwrap_or(-1), stdout, all }
    }

    /// The scenarios directory `hexa eval` reads by default.
    fn scenarios(&self) -> PathBuf {
        self.repo.path().join("evals/hexa-usage")
    }

    fn result_files(&self) -> Vec<PathBuf> {
        let evals = self.repo.path().join(".hexa/evals");
        let Ok(rd) = std::fs::read_dir(&evals) else { return vec![] };
        let mut v: Vec<PathBuf> =
            rd.map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        v.sort();
        v
    }
}

/// A scenario: an empty fixture, an outcome that passes once `done` exists,
/// and one expected verb the transcript below matches.
fn write_scenario(dir: &Path, name: &str, budget_usd: f64) {
    let s = dir.join(name);
    std::fs::create_dir_all(s.join("fixture")).unwrap();
    std::fs::write(s.join("fixture/README.md"), format!("{name}\n")).unwrap();
    std::fs::write(
        s.join("scenario.toml"),
        format!(
            "prompt = 'Do the thing.'\noutcome = 'test -f done'\noutcome_fails_at_start = true\nmax_turns = 5\nbudget_usd = {budget_usd}\n\n[[expect_verbs]]\nid = \"hexa\"\npattern = '\\bhexa\\b'\nweight = 1\n"
        ),
    )
    .unwrap();
}

/// A stream-json transcript: one hexa call, then a result costing `cost`.
fn transcript(dir: &Path, cost: f64) -> PathBuf {
    let p = dir.join("transcript.jsonl");
    let lines = [
        json!({"type": "system", "subtype": "init", "cwd": "/tmp/r", "session_id": "s", "tools": ["Bash"], "model": "stand-in"}),
        json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "hexa loop gate 'true' --uncounted"}}]}}),
        json!({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "recorded"}]}}),
        json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 3, "total_cost_usd": cost, "result": "done"}),
    ];
    std::fs::write(&p, lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
    p
}

/// A stand-in `claude`. Each run appends its working directory to `log`;
/// odd-numbered runs make the outcome pass by creating `done`. The log is
/// in `login`, the directory hexa is told holds claude's login
/// (`CLAUDE_CONFIG_DIR`): the one place outside the scenario's repository a
/// confined model may write (ADR-2611291346 §6).
struct Stub {
    _bin: tempfile::TempDir,
    path: String,
    login: PathBuf,
    log: PathBuf,
}

impl Stub {
    /// What a run of hexa needs to find this stub: `PATH`, and the login
    /// directory its log is in.
    fn env(&self) -> Vec<(&'static str, String)> {
        vec![("PATH", self.path.clone()), ("CLAUDE_CONFIG_DIR", self.login.display().to_string())]
    }

    fn runs(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log).map(|s| s.lines().map(str::to_string).collect()).unwrap_or_default()
    }
}

fn stub_claude(cost: f64) -> Stub {
    let bin = tempfile::tempdir().unwrap();
    let t = transcript(bin.path(), cost);
    let login = bin.path().join("login");
    std::fs::create_dir_all(&login).unwrap();
    let log = login.join("runs.log");
    let p = bin.path().join("claude");
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && {{ echo fake; exit 0; }}\npwd -P >> '{log}'\nn=$(wc -l < '{log}' | tr -d ' ')\n[ $((n % 2)) -eq 1 ] && touch done\ncat '{t}'\n",
            log = log.display(),
            t = t.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", bin.path().display(), std::env::var("PATH").unwrap_or_default());
    Stub { _bin: bin, path, login, log }
}

fn parse(stdout: &str) -> Value {
    let t = stdout.trim();
    serde_json::from_str(t)
        .or_else(|_| serde_json::from_str(t.lines().last().unwrap_or("")))
        .unwrap_or_else(|e| panic!("not JSON ({e}):\n{stdout}"))
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn mean(xs: &[f64]) -> f64 {
    xs.iter().sum::<f64>() / xs.len() as f64
}

// ── §1, §8: hexa eval run --repeat ───────────────────────────────────────────

/// S01: each scenario runs N times from a fresh repository, and every run is kept.
#[test]
fn s01_repeat_runs_each_scenario_n_times_from_a_fresh_repository_and_keeps_every_run() {
    let h = here(100.0);
    write_scenario(&h.scenarios(), "s1", 0.5);
    write_scenario(&h.scenarios(), "s2", 0.5);
    let stub = stub_claude(0.25);
    let o = h.hexa(&["eval", "run", "--repeat", "3", "--model", "stand-in"], &stub.env());
    assert_eq!(o.code, 0, "{}", o.all);

    let runs = stub.runs();
    assert_eq!(runs.len(), 6, "{runs:?}");
    let mut distinct = runs.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), 6, "each run is in a repository of its own: {runs:?}");

    let files = h.result_files();
    assert_eq!(files.len(), 1, "{files:?}");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&files[0]).unwrap()).unwrap();
    let rows = v["rows"].as_array().unwrap_or_else(|| panic!("{v}"));
    assert_eq!(rows.len(), 2, "{v}");
    let mut passed = 0;
    for row in rows {
        let rs = row["runs"].as_array().unwrap_or_else(|| panic!("no runs: {row}"));
        assert_eq!(rs.len(), 3, "{row}");
        for r in rs {
            for k in ["outcome", "process", "bypasses", "refusals", "turns", "cost_usd"] {
                assert!(r.get(k).is_some(), "a run without {k}: {r}");
            }
        }
        let wins: Vec<f64> = rs.iter().map(|r| if r["outcome"] == true { 1.0 } else { 0.0 }).collect();
        passed += wins.iter().filter(|w| **w == 1.0).count();
        assert!(close(f(&row["outcome"]), mean(&wins)), "outcome is the pass rate: {row}");
        let process: Vec<f64> = rs.iter().map(|r| f(&r["process"])).collect();
        assert!(close(f(&row["process"]), mean(&process)), "process is the mean: {row}");
        let bypasses: u64 = rs.iter().map(|r| r["bypasses"].as_u64().unwrap()).sum();
        assert_eq!(row["bypasses"].as_u64(), Some(bypasses), "bypasses are the total: {row}");
        let refusals: u64 = rs.iter().map(|r| r["refusals"].as_u64().unwrap()).sum();
        assert_eq!(row["refusals"].as_u64(), Some(refusals), "refusals are the total: {row}");
        let turns: Vec<f64> = rs.iter().map(|r| f(&r["turns"])).collect();
        assert!(close(f(&row["turns"]), mean(&turns)), "turns are the mean: {row}");
        let cost: Vec<f64> = rs.iter().map(|r| f(&r["cost_usd"])).collect();
        assert!(close(f(&row["cost_usd"]), mean(&cost)), "cost is the mean: {row}");
    }
    assert_eq!(passed, 3, "the stand-in passes every other run: {v}");
}

/// S02: a repeat outside 1 to 20 is refused before anything runs.
#[test]
fn s02_a_repeat_outside_1_to_20_is_refused_before_anything_runs() {
    let h = here(100.0);
    write_scenario(&h.scenarios(), "s1", 0.5);
    write_scenario(&h.scenarios(), "s2", 0.5);
    let stub = stub_claude(0.25);
    for n in ["0", "21"] {
        let o = h.hexa(&["eval", "run", "--repeat", n, "--model", "stand-in"], &stub.env());
        assert_ne!(o.code, 0, "--repeat {n}: {}", o.all);
        assert!(o.all.contains("bad-repeat"), "--repeat {n}: {}", o.all);
        assert!(o.all.contains("repeat"), "--repeat {n} names the field: {}", o.all);
    }
    assert!(stub.runs().is_empty(), "no model command was started: {:?}", stub.runs());
    assert!(h.result_files().is_empty(), "no result file was written");
}

// ── §3: hexa eval compare ────────────────────────────────────────────────────

/// One run: (passed, process, turns, cost).
type R = (bool, f64, u32, f64);

/// A result file as `hexa eval run --repeat` writes it: every run kept, and
/// the row's own numbers the aggregate.
fn result_file(path: &Path, model: &str, scenarios: &[(&str, Vec<R>)]) {
    let rows: Vec<Value> = scenarios
        .iter()
        .map(|(name, runs)| {
            let n = runs.len() as f64;
            let rs: Vec<Value> = runs
                .iter()
                .map(|(o, p, t, c)| json!({"outcome": o, "process": p, "bypasses": 0, "refusals": 0, "turns": t, "cost_usd": c}))
                .collect();
            json!({
                "scenario": name,
                "outcome": runs.iter().filter(|r| r.0).count() as f64 / n,
                "process": runs.iter().map(|r| r.1).sum::<f64>() / n,
                "bypasses": 0,
                "refusals": 0,
                "turns": runs.iter().map(|r| r.2 as f64).sum::<f64>() / n,
                "cost_usd": runs.iter().map(|r| r.3).sum::<f64>() / n,
                "stop": "success",
                "runs": rs,
            })
        })
        .collect();
    let v = json!({"schema": 2, "model": model, "hexa": "hexa 26.11.29", "started": "2026-11-29T00:00:00Z", "rows": rows});
    std::fs::write(path, serde_json::to_string_pretty(&v).unwrap()).unwrap();
}

fn same(n: usize, r: R) -> Vec<R> {
    vec![r; n]
}

fn compare(h: &Here, a: &Path, b: &Path, extra: &[&str]) -> Out {
    let mut args = vec!["eval", "compare", a.to_str().unwrap(), b.to_str().unwrap()];
    args.extend_from_slice(extra);
    h.hexa(&args, &[])
}

fn row<'a>(v: &'a Value, scenario: &str) -> &'a Value {
    v["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("no rows: {v}"))
        .iter()
        .find(|r| r["scenario"] == scenario)
        .unwrap_or_else(|| panic!("no row for {scenario}: {v}"))
}

/// S03: a result file written before repeats reads as one run per scenario.
#[test]
fn s03_a_result_file_written_before_repeats_reads_as_one_run_per_scenario() {
    let h = here(100.0);
    let dir = h.repo.path().join("old");
    std::fs::create_dir_all(&dir).unwrap();
    let old = |process: f64, outcome: bool, turns: u32, cost: f64| {
        json!({"schema": 1, "model": "m", "hexa": "h", "started": "t", "rows": [
            {"scenario": "s1", "outcome": outcome, "process": process, "bypasses": 0, "refusals": 0,
             "turns": turns, "cost_usd": cost, "stop": "success"}]})
        .to_string()
    };
    let (a, b) = (dir.join("a.json"), dir.join("b.json"));
    std::fs::write(&a, old(0.5, false, 10, 0.25)).unwrap();
    std::fs::write(&b, old(0.75, true, 8, 0.5)).unwrap();

    let o = compare(&h, &a, &b, &["--json"]);
    assert_eq!(o.code, 0, "{}", o.all);
    let v = parse(&o.stdout);
    let s1 = row(&v, "s1");
    assert_eq!(s1["runs_a"], 1, "{s1}");
    assert_eq!(s1["runs_b"], 1, "{s1}");
    assert!(close(f(&s1["deltas"]["process"]["delta"]), 0.25), "the one run is the row's own numbers: {s1}");
    assert!(close(f(&s1["deltas"]["pass_rate"]["delta"]), 1.0), "{s1}");
    assert!(close(f(&s1["deltas"]["turns"]["delta"]), -2.0), "{s1}");
    assert!(close(f(&s1["deltas"]["cost"]["delta"]), 0.25), "{s1}");

    let o = h.hexa(&["eval", "report", b.to_str().unwrap(), "--against", a.to_str().unwrap()], &[]);
    assert_eq!(o.code, 0, "a report still reads it: {}", o.all);
}

/// S06: compare pairs scenarios by name and gives each paired delta an interval.
#[test]
fn s06_compare_pairs_scenarios_by_name_and_gives_each_paired_delta_an_interval() {
    let h = here(100.0);
    let (a, b) = (h.repo.path().join("a.json"), h.repo.path().join("b.json"));
    result_file(
        &a,
        "m",
        &[
            ("s1", vec![(true, 0.25, 10, 0.2), (false, 0.5, 12, 0.3), (true, 0.25, 11, 0.2), (true, 0.5, 9, 0.25), (false, 0.25, 10, 0.3)]),
            ("s2", vec![(true, 0.5, 8, 0.1), (true, 0.75, 8, 0.15), (false, 0.5, 9, 0.1), (true, 0.5, 7, 0.1), (true, 0.75, 8, 0.2)]),
        ],
    );
    result_file(
        &b,
        "m",
        &[
            ("s1", vec![(true, 0.75, 9, 0.2), (true, 1.0, 10, 0.25), (false, 0.75, 9, 0.2), (true, 1.0, 8, 0.2), (true, 0.75, 9, 0.3)]),
            ("s2", vec![(true, 0.5, 8, 0.1), (false, 0.5, 9, 0.15), (true, 0.75, 8, 0.1), (true, 0.5, 8, 0.1), (true, 0.5, 7, 0.15)]),
        ],
    );
    let o = compare(&h, &a, &b, &["--json"]);
    assert_eq!(o.code, 0, "{}", o.all);
    let v = parse(&o.stdout);
    assert_eq!(v["rows"].as_array().map(Vec::len), Some(2), "{v}");
    for name in ["s1", "s2"] {
        let r = row(&v, name);
        for m in ["pass_rate", "process", "turns", "cost"] {
            let d = &r["deltas"][m];
            let (delta, low, high) = (f(&d["delta"]), f(&d["low"]), f(&d["high"]));
            assert!(low <= delta && delta <= high, "{name} {m}: the interval holds the delta: {d}");
        }
    }
    let s1 = &row(&v, "s1")["deltas"]["process"];
    assert!(close(f(&s1["delta"]), 0.85 - 0.35), "{s1}");
    assert!(f(&s1["delta"]) > 0.0 && f(&s1["low"]) > 0.0, "{s1}");
    let overall = &v["overall"];
    for m in ["pass_rate", "process", "turns", "cost"] {
        assert!(overall["deltas"][m]["low"].is_number(), "an overall row with {m}: {v}");
    }
}

/// S07: a scenario in only one file is unpaired and not compared.
#[test]
fn s07_a_scenario_in_only_one_file_is_unpaired_and_not_compared() {
    let h = here(100.0);
    let (a, b) = (h.repo.path().join("a.json"), h.repo.path().join("b.json"));
    let runs = |p: f64| vec![(true, p, 10, 0.2), (true, p + 0.25, 11, 0.25), (false, p, 9, 0.2)];
    result_file(&a, "m", &[("s1", runs(0.25)), ("s2", runs(0.5))]);
    result_file(&b, "m", &[("s1", runs(0.5)), ("s3", runs(0.0))]);
    let o = compare(&h, &a, &b, &["--json"]);
    assert_eq!(o.code, 0, "{}", o.all);
    let v = parse(&o.stdout);
    let rows = v["rows"].as_array().unwrap_or_else(|| panic!("{v}"));
    assert_eq!(rows.len(), 1, "{v}");
    assert_eq!(rows[0]["scenario"], "s1");
    let mut unpaired: Vec<&str> = v["unpaired"].as_array().unwrap_or_else(|| panic!("{v}")).iter().map(|s| s.as_str().unwrap()).collect();
    unpaired.sort();
    assert_eq!(unpaired, ["s2", "s3"], "{v}");
    for m in ["pass_rate", "process", "turns", "cost"] {
        assert!(
            close(f(&v["overall"]["deltas"][m]["delta"]), f(&rows[0]["deltas"][m]["delta"])),
            "the overall row is s1 alone ({m}): {v}"
        );
    }
}

/// S08: the same two files always give the same numbers.
#[test]
fn s08_the_same_two_files_always_give_the_same_numbers() {
    let h = here(100.0);
    let (a, b) = (h.repo.path().join("a.json"), h.repo.path().join("b.json"));
    result_file(&a, "m", &[("s1", vec![(true, 0.25, 10, 0.2), (false, 0.5, 12, 0.3), (true, 0.75, 11, 0.2), (true, 0.5, 9, 0.25)])]);
    result_file(&b, "m", &[("s1", vec![(true, 0.75, 9, 0.2), (false, 1.0, 10, 0.25), (true, 0.5, 9, 0.2), (true, 1.0, 8, 0.2)])]);
    let first = compare(&h, &a, &b, &["--json"]);
    let second = compare(&h, &a, &b, &["--json"]);
    assert_eq!(first.code, 0, "{}", first.all);
    assert!(parse(&first.stdout)["rows"].as_array().is_some_and(|r| r.len() == 1), "{}", first.stdout);
    assert_eq!(first.stdout, second.stdout);
}

/// S09: an unreadable result file is an error, not an empty comparison.
#[test]
fn s09_an_unreadable_result_file_is_an_error_not_an_empty_comparison() {
    let h = here(100.0);
    let (a, b) = (h.repo.path().join("broken.json"), h.repo.path().join("b.json"));
    std::fs::write(&a, "{ this is not json").unwrap();
    result_file(&b, "m", &[("s1", same(3, (true, 0.5, 10, 0.2)))]);
    let o = compare(&h, &a, &b, &["--json"]);
    assert_ne!(o.code, 0, "{}", o.all);
    let v = parse(&o.stdout);
    assert_eq!(v["ok"], false, "{v}");
    for k in ["code", "message", "hint", "field"] {
        assert!(v[k].as_str().is_some_and(|s| !s.is_empty()), "an error with {k}: {v}");
    }
    assert!(v.get("retryable").is_some(), "{v}");
    assert_eq!(v["field"], "a", "the field names A: {v}");
    assert!(v["message"].as_str().unwrap().contains("broken.json"), "{v}");
    assert!(v.get("rows").is_none(), "no comparison is printed: {v}");
}

// ── §5: verdicts against a noise floor ───────────────────────────────────────

fn noise_floor_file(path: &Path, s1: Value) {
    let v = json!({"binary": "hexa 26.11.29", "model": "m", "n": 5, "date": "2026-11-29",
                   "overall": s1, "scenarios": {"s1": s1}});
    std::fs::write(path, v.to_string()).unwrap();
}

/// S12 through the verb: a process delta outside the band is better, and
/// more turns outside the band is worse.
#[test]
fn s12_a_delta_outside_the_band_with_an_interval_excluding_zero_is_better_or_worse() {
    let h = here(100.0);
    let (a, b, nf) = (h.repo.path().join("a.json"), h.repo.path().join("b.json"), h.repo.path().join("nf.json"));
    result_file(&a, "m", &[("s1", same(5, (true, 0.5, 10, 0.2)))]);
    result_file(&b, "m", &[("s1", same(5, (true, 0.8, 13, 0.2)))]);
    noise_floor_file(&nf, json!({"pass_rate": 0.1, "process": 0.05, "turns": 1.0, "cost": 0.05}));
    let o = compare(&h, &a, &b, &["--json", "--noise-floor", nf.to_str().unwrap()]);
    assert_eq!(o.code, 0, "{}", o.all);
    let v = parse(&o.stdout);
    let s1 = row(&v, "s1");
    assert_eq!(s1["deltas"]["process"]["verdict"], "better", "{s1}");
    assert!(close(f(&s1["deltas"]["process"]["band"]), 0.05), "{s1}");
    assert_eq!(s1["deltas"]["turns"]["verdict"], "worse", "fewer turns is better: {s1}");
    assert!(!o.stdout.contains("no-noise-floor"), "{}", o.stdout);
}

/// S15: with no noise floor the band is zero, and the output says so.
#[test]
fn s15_with_no_noise_floor_the_band_is_zero_and_the_output_says_so() {
    let h = here(100.0);
    let (a, b) = (h.repo.path().join("a.json"), h.repo.path().join("b.json"));
    result_file(&a, "m", &[("s1", same(4, (true, 0.5, 10, 0.2)))]);
    result_file(&b, "m", &[("s1", same(4, (true, 0.55, 10, 0.2)))]);
    let o = compare(&h, &a, &b, &["--json"]);
    assert_eq!(o.code, 0, "{}", o.all);
    assert!(o.stdout.contains("no-noise-floor"), "{}", o.stdout);
    let v = parse(&o.stdout);
    let p = &row(&v, "s1")["deltas"]["process"];
    assert!(close(f(&p["band"]), 0.0), "{p}");
    assert_eq!(p["verdict"], "better", "the interval alone decides: {p}");
    assert_eq!(row(&v, "s1")["deltas"]["turns"]["verdict"], "noise", "{v}");
}

// ── §6: compare --exit-code ──────────────────────────────────────────────────

/// S16: --exit-code fails on a scenario whose outcome got worse.
#[test]
fn s16_exit_code_fails_on_a_scenario_whose_outcome_or_process_got_worse() {
    let h = here(100.0);
    let (a, b) = (h.repo.path().join("a.json"), h.repo.path().join("b.json"));
    result_file(&a, "m", &[("s1", same(5, (true, 0.5, 10, 0.2)))]);
    let mut worse = same(4, (false, 0.5, 10, 0.2));
    worse.push((true, 0.5, 10, 0.2));
    result_file(&b, "m", &[("s1", worse)]);
    let o = compare(&h, &a, &b, &["--json", "--exit-code"]);
    assert_eq!(o.code, 1, "{}", o.all);
    let v = parse(&o.stdout);
    let named = v["regressions"]
        .as_array()
        .unwrap_or_else(|| panic!("no regressions listed: {v}"))
        .iter()
        .any(|r| r["scenario"] == "s1" && r["measure"] == "pass_rate");
    assert!(named, "names s1 and the measure: {v}");
}

/// S17: --exit-code passes when nothing got worse.
#[test]
fn s17_exit_code_passes_when_nothing_got_worse() {
    let h = here(100.0);
    let (a, b) = (h.repo.path().join("a.json"), h.repo.path().join("b.json"));
    result_file(&a, "m", &[("s1", same(3, (true, 0.5, 10, 0.2))), ("s2", same(3, (true, 0.5, 10, 0.2)))]);
    result_file(&b, "m", &[("s1", same(3, (true, 0.5, 10, 0.2))), ("s2", same(3, (true, 0.8, 8, 0.1)))]);
    let o = compare(&h, &a, &b, &["--json", "--exit-code"]);
    assert_eq!(o.code, 0, "{}", o.all);
    let v = parse(&o.stdout);
    assert_eq!(row(&v, "s1")["deltas"]["process"]["verdict"], "noise", "{v}");
    assert_eq!(row(&v, "s2")["deltas"]["process"]["verdict"], "better", "{v}");
}

/// S18: --exit-code refuses a comparison that could not have found a regression.
#[test]
fn s18_exit_code_refuses_a_comparison_that_could_not_have_found_a_regression() {
    let h = here(100.0);
    let (a, b) = (h.repo.path().join("a.json"), h.repo.path().join("b.json"));
    result_file(&a, "m", &[("s1", same(1, (true, 0.5, 10, 0.2))), ("s2", same(1, (true, 0.5, 10, 0.2)))]);
    result_file(&b, "m", &[("s1", same(1, (false, 0.0, 15, 0.4))), ("s2", same(1, (true, 0.5, 10, 0.2)))]);
    let o = compare(&h, &a, &b, &["--json", "--exit-code"]);
    assert_eq!(o.code, 1, "one run a side: {}", o.all);
    assert!(o.all.contains("too-few-runs"), "{}", o.all);

    let (c, d) = (h.repo.path().join("c.json"), h.repo.path().join("d.json"));
    result_file(&c, "m", &[("s1", same(3, (true, 0.5, 10, 0.2)))]);
    result_file(&d, "m", &[("s2", same(3, (true, 0.5, 10, 0.2)))]);
    let o = compare(&h, &c, &d, &["--json", "--exit-code"]);
    assert_eq!(o.code, 1, "no scenario paired: {}", o.all);
    assert!(o.all.contains("too-few-runs"), "{}", o.all);
}

// ── §4: the noise floor ──────────────────────────────────────────────────────

/// S10: an A/A baseline writes a noise floor naming what it measured.
#[test]
fn s10_an_aa_baseline_writes_a_noise_floor_naming_what_it_measured() {
    let h = here(100.0);
    write_scenario(&h.scenarios(), "s1", 0.5);
    write_scenario(&h.scenarios(), "s2", 0.5);
    let stub = stub_claude(0.25);
    let o = h.hexa(&["eval", "baseline", "--aa", "--repeat", "3", "--model", "stand-in"], &stub.env());
    assert_eq!(o.code, 0, "{}", o.all);
    assert_eq!(stub.runs().len(), 12, "two sides × two scenarios × 3 runs: {:?}", stub.runs());

    let p = h.scenarios().join("baselines/noise-floor-stand-in.json");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}\n{}", p.display(), o.all)))
        .unwrap();
    assert!(v["binary"].as_str().is_some_and(|s| !s.is_empty()), "{v}");
    assert_eq!(v["model"], "stand-in", "{v}");
    assert_eq!(v["n"], 3, "{v}");
    let date = v["date"].as_str().unwrap_or_else(|| panic!("{v}"));
    assert!(date.len() >= 10 && date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-', "{date}");
    let check = |bands: &Value, what: &str| {
        for m in ["pass_rate", "process", "turns", "cost"] {
            let x = f(&bands[m]);
            assert!(x >= 0.0, "{what} {m}: {bands}");
        }
        // The stand-in's transcript is the same every run: nothing moved.
        for m in ["process", "turns", "cost"] {
            assert!(close(f(&bands[m]), 0.0), "{what} {m}: {bands}");
        }
    };
    check(&v["overall"], "overall");
    for s in ["s1", "s2"] {
        check(&v["scenarios"][s], s);
    }
}

/// S11: an A/A baseline refuses one run per side.
#[test]
fn s11_an_aa_baseline_refuses_to_run_with_one_run_per_side() {
    let h = here(100.0);
    write_scenario(&h.scenarios(), "s1", 0.5);
    write_scenario(&h.scenarios(), "s2", 0.5);
    let stub = stub_claude(0.25);
    let o = h.hexa(&["eval", "baseline", "--aa", "--repeat", "1", "--model", "stand-in"], &stub.env());
    assert_ne!(o.code, 0, "{}", o.all);
    assert!(o.all.contains("too-few-runs"), "{}", o.all);
    assert!(!h.scenarios().join("baselines/noise-floor-stand-in.json").exists());
}

// ── §7: the statistics module's source ──────────────────────────────────────

/// S20: the statistics module reaches nothing outside its arguments.
#[test]
fn s20_the_statistics_module_reaches_nothing_outside_its_arguments() {
    let rel = "hexa-core/src/domain/eval_stats.rs";
    let src = std::fs::read_to_string(workspace().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let code: String = src.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    for banned in [
        "std::fs", "std::env", "std::process", "std::net", "std::time", "SystemTime", "Instant", "chrono", "thread_rng",
        "OsRng", "rand::", "getrandom", "tokio", "reqwest",
    ] {
        assert!(!code.contains(banned), "{rel} reaches outside its arguments: {banned}");
    }
    // Its own small seeded generator (§7), not one borrowed from outside.
    assert!(code.contains("fn next_u64"), "{rel} has no generator of its own");
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["analyze", ".", "--file", rel])
        .current_dir(workspace())
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success(), "{text}");
    assert!(rel.contains("/domain/"), "it is in the domain layer");
}

// ── §8: what it costs ────────────────────────────────────────────────────────

/// S21: --dry-run prints the number of runs and the ceiling, and spends nothing.
#[test]
fn s21_dry_run_prints_the_number_of_runs_and_the_cost_ceiling_and_spends_nothing() {
    let h = here(100.0);
    for s in ["s1", "s2", "s3", "s4"] {
        write_scenario(&h.scenarios(), s, 0.5);
    }
    let stub = stub_claude(0.25);
    let o = h.hexa(&["eval", "run", "--repeat", "5", "--dry-run"], &stub.env());
    assert_eq!(o.code, 0, "{}", o.all);
    assert!(o.all.contains("20 runs"), "{}", o.all);
    assert!(o.all.contains("$10.00"), "{}", o.all);
    assert!(stub.runs().is_empty(), "no model command was started: {:?}", stub.runs());
}

/// S22: a real run stops at the daily budget, checked before every run.
#[test]
fn s22_a_real_run_stops_at_the_daily_budget_checked_before_every_run() {
    let h = here(1.0);
    write_scenario(&h.scenarios(), "s1", 0.3);
    write_scenario(&h.scenarios(), "s2", 0.3);
    let stub = stub_claude(0.30);
    let o = h.hexa(&["eval", "run", "--repeat", "5", "--model", "stand-in"], &stub.env());
    assert_eq!(stub.runs().len(), 3, "three runs reach $0.90; a fourth would pass $1.00: {}", o.all);
    assert!(o.all.contains("budget"), "says the budget stopped it: {}", o.all);
    let files = h.result_files();
    assert_eq!(files.len(), 1, "{files:?}\n{}", o.all);
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&files[0]).unwrap()).unwrap();
    let kept: usize = v["rows"]
        .as_array()
        .unwrap_or_else(|| panic!("{v}"))
        .iter()
        .map(|r| r["runs"].as_array().map(Vec::len).unwrap_or(0))
        .sum();
    assert_eq!(kept, 3, "records the runs it made: {v}");
}

// ── §2: hexa bench agentic --repeat ──────────────────────────────────────────

/// A local OpenAI-compatible endpoint answering every request with `content`.
fn model_double(content: &str) -> String {
    let body = format!(
        r#"{{"id":"c","object":"chat.completion","model":"m","choices":[{{"index":0,"message":{{"role":"assistant","content":{}}},"finish_reason":"stop"}}],"usage":{{"prompt_tokens":1,"completion_tokens":1,"total_tokens":2}}}}"#,
        serde_json::to_string(content).unwrap()
    );
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let mut len = 0usize;
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            if len > 0 {
                let mut buf = vec![0u8; len];
                let _ = reader.read_exact(&mut buf);
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    url
}

/// A repository with one verified fixture in `corpus/`, and a registry in
/// `home/` naming the model double.
fn bench_repo() -> (Here, String) {
    let h = here(100.0);
    let url = model_double("done");
    let root = h.repo.path();
    std::fs::write(
        root.join(".hexa/project.json"),
        r#"{"name":"b","inference":{"budget_usd_per_day":100.0,"tier_models":{"t1":"double-model","t2":"double-model","t2.5":"double-model"},"react_models":["double-model"]}}"#,
    )
    .unwrap();
    let registry = format!(
        r#"{{"endpoints":[{{"id":"double","url":"{url}","provider":"openai-compat","model":"double-model","models":"[\"double-model\"]","apiKeyRef":"","requiresAuth":false,"status":"healthy"}}]}}"#
    );
    std::fs::create_dir_all(root.join("home/.hexa")).unwrap();
    std::fs::write(root.join("home/.hexa/inference-servers.json"), &registry).unwrap();
    std::fs::write(h.home.path().join("inference-servers.json"), &registry).unwrap();
    std::fs::create_dir_all(root.join("corpus")).unwrap();
    std::fs::write(
        root.join("corpus/tiny.json"),
        json!({"id": "tiny", "tier": "t1", "status": "verified", "instruction": "Change a to b in t.txt.",
               "target_file": "t.txt", "oracle": {"setup_files": {}, "command": "grep -q b t.txt"}})
        .to_string(),
    )
    .unwrap();
    std::fs::write(root.join(".gitignore"), "home/\ncorpus/\n").unwrap();
    std::fs::write(root.join("t.txt"), "a\n").unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "bench floor"]);
    let home = root.join("home").display().to_string();
    (h, home)
}

fn branches(dir: &Path) -> String {
    let o = Command::new("git").args(["branch", "--list"]).current_dir(dir).output().unwrap();
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// S04: bench agentic --repeat N runs each fixture and arm N times and keeps every run.
#[test]
fn s04_bench_agentic_repeat_runs_each_fixture_and_arm_n_times_and_keeps_every_run() {
    let (h, home) = bench_repo();
    let o = h.hexa(
        &["bench", "agentic", "--corpus", "corpus", "--arms", "react", "--model", "double-model", "--repeat", "2", "--json"],
        &[("HOME", home)],
    );
    assert_eq!(o.code, 0, "{}", o.all);
    let v = parse(&o.stdout);
    let rows = v["rows"].as_array().unwrap_or_else(|| panic!("{v}"));
    assert_eq!(rows.len(), 1, "one row for the fixture and arm: {v}");
    let r = &rows[0];
    assert_eq!(r["fixture"], "tiny", "{r}");
    assert_eq!(r["arm"], "react", "{r}");
    let runs = r["runs"].as_array().unwrap_or_else(|| panic!("no runs: {r}"));
    assert_eq!(runs.len(), 2, "{r}");
    let passes: Vec<f64> = runs.iter().map(|x| if x["evidence_pass"] == true { 1.0 } else { 0.0 }).collect();
    let edits: Vec<f64> = runs.iter().map(|x| if x["did_edit"] == true { 1.0 } else { 0.0 }).collect();
    assert!(close(f(&r["pass_rate"]), mean(&passes)), "the aggregate is computed from the runs: {r}");
    assert!(close(f(&r["edit_rate"]), mean(&edits)), "the aggregate is computed from the runs: {r}");
}

/// S05: bench agentic refuses a repeat outside 1 to 20.
#[test]
fn s05_bench_agentic_refuses_a_repeat_outside_1_to_20() {
    let (h, home) = bench_repo();
    let before = branches(h.repo.path());
    let o = h.hexa(
        &["bench", "agentic", "--corpus", "corpus", "--arms", "react", "--model", "double-model", "--repeat", "0"],
        &[("HOME", home)],
    );
    assert_ne!(o.code, 0, "{}", o.all);
    assert!(o.all.contains("bad-repeat"), "{}", o.all);
    assert!(!o.all.contains("tiny"), "no fixture ran: {}", o.all);
    assert_eq!(branches(h.repo.path()), before, "no staging branch was made");
}
