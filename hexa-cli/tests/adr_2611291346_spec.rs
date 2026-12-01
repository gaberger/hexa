//! ADR-2611291346: a gate runs model-written code inside a confinement.
//! The scenarios that go through the verbs (`hexa do gate`, `hexa eval run`,
//! `hexa bench agentic`) and the source rules. Written from the accepted
//! spec `docs/specs/ADR-2611291346.json` before the code.
//!
//! Two switches stand in for the machine where a scenario needs one:
//! `HEXA_TEST_CONFINEMENT_RECORD=<file>` wires a recording adapter in front
//! of the resolved one, which appends one JSON line per command it wraps
//! (`adapter`, `shell`, `dir`, `allow_hosts`) and marks the command it returns
//! with `HEXA_TEST_CONFINEMENT_WRAPPED=recorded`; and
//! `HEXA_TEST_CONFINEMENT_PROBE=<adapter>=unavailable:<reason>[;…]` makes an
//! adapter's probe fail. Neither can make an adapter look available.
//!
//! No test here reaches the network or runs a model: listeners are local, a
//! stand-in `claude` replays a transcript, and the bench runs against a local
//! model double.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

/// Skip this case, or under `HEXA_NO_SKIP` refuse to: a case nobody ran is
/// not proven here (ADR-2610221540 §8).
fn skip(reason: &str) {
    if std::env::var_os("HEXA_NO_SKIP").is_some() {
        panic!("not proven here: {reason}");
    }
    eprintln!("skipping: {reason}");
}

// ── harness ──────────────────────────────────────────────────────────────────

struct Run {
    code: i32,
    out: String,
    err: String,
}

impl Run {
    fn all(&self) -> String {
        format!("{}{}", self.out, self.err)
    }

    /// The result object: the last non-empty line of stdout.
    fn result(&self) -> Value {
        let line = self
            .out
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or_else(|| panic!("no stdout at all:\n{}", self.all()));
        serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("the last stdout line is not one JSON object ({e}): {line}\n{}", self.all()))
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn write(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap_or_default()
}

fn executable(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// A repository with one commit and a hexa project whose `sandbox` section
/// is `sandbox` (none at all when `Value::Null`), a home of its own beside
/// it, and an uncommitted change to `a.txt`.
struct Project {
    _dir: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    record: PathBuf,
}

fn project(sandbox: Value) -> Project {
    let dir = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(dir.path()).unwrap();
    let root = base.join("repo");
    let home = base.join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let mut pj = json!({ "name": "p", "id": "00000000-test", "lifecycle_enforcement": "advisory" });
    if !sandbox.is_null() {
        pj["sandbox"] = sandbox;
    }
    write(&root, ".hexa/project.json", &serde_json::to_string_pretty(&pj).unwrap());
    write(&root, ".gitignore", ".hexa/loop.json\n.hexa/loop.lock\n.hexa/graph/\n");
    write(&root, "a.txt", "one\n");
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "init"]);
    write(&root, "a.txt", "two\n");
    let record = base.join("confinement.jsonl");
    Project { _dir: dir, root, home, record }
}

impl Project {
    fn hexa(&self, args: &[&str], env: &[(&str, &str)]) -> Run {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
        c.args(args)
            .current_dir(&self.root)
            .env("HOME", &self.home)
            .env("HEXA_HOME", self.home.join(".hexa"))
            .env("HEXA_NO_CLAUDE_MODS", "1")
            .env("NO_COLOR", "1")
            .env_remove("HEXA_SESSION_ID")
            .env_remove("CLAUDE_SESSION_ID")
            .env_remove("HEXA_INTERNAL")
            .env_remove("HEXA_TASK")
            .env_remove("HEXA_PROJECT_ROOT")
            .env_remove("HEXA_EVENTS")
            .env_remove("HEXA_MANAGED")
            .env_remove("HEXA_TEST_CONFINEMENT_RECORD")
            .env_remove("HEXA_TEST_CONFINEMENT_PROBE")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@x")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@x");
        for (k, v) in env {
            c.env(k, v);
        }
        let o = c.output().expect("run hexa");
        Run {
            code: o.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&o.stdout).to_string(),
            err: String::from_utf8_lossy(&o.stderr).to_string(),
        }
    }

    /// `hexa do gate --files a.txt -e <evidence> --uncounted -m change --no-land`.
    fn gate(&self, evidence: &str, env: &[(&str, &str)]) -> Run {
        self.hexa(&["do", "gate", "--files", "a.txt", "-e", evidence, "--uncounted", "-m", "change", "--no-land"], env)
    }

    fn recording(&self) -> (&'static str, String) {
        ("HEXA_TEST_CONFINEMENT_RECORD", self.record.display().to_string())
    }

    /// The commands the recording adapter wrapped, in order.
    fn recorded(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.record)
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("a recorded line is not JSON ({e}): {l}")))
            .collect()
    }

    fn commits(&self) -> usize {
        git(&self.root, &["rev-list", "--count", "HEAD"]).parse().unwrap()
    }

    fn head_message(&self) -> String {
        git(&self.root, &["log", "-1", "--format=%B"])
    }

    /// The `hexa do gate` rows of the run log under this project's HEXA_HOME.
    fn gate_runs(&self) -> Vec<Value> {
        read(&self.home, ".hexa/agent-runs.jsonl")
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter(|v| v["agent"] == "do-gate")
            .collect()
    }
}

fn hosts(v: &Value) -> Vec<String> {
    let mut h: Vec<String> = v["allow_hosts"]
        .as_array()
        .unwrap_or_else(|| panic!("no allow_hosts: {v}"))
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect();
    h.sort();
    h
}

// ── §1 the port is the one way a gate starts ─────────────────────────────────

/// S01: do gate's evidence goes through the wired adapter, and runs as the
/// adapter returned it.
#[test]
fn s01_do_gate_runs_its_evidence_through_the_wired_adapter() {
    let p = project(json!({ "adapter": "none" }));
    let (k, v) = p.recording();
    let r = p.gate("true", &[(k, &v)]);
    assert_eq!(r.code, 0, "{}", r.all());
    let rec = p.recorded();
    assert_eq!(rec.len(), 1, "one command was wrapped: {rec:?}\n{}", r.all());
    assert_eq!(rec[0]["shell"], "true", "{rec:?}");
    assert_eq!(rec[0]["dir"].as_str(), Some(p.root.to_str().unwrap()), "it runs in the worktree: {rec:?}");

    // The command that ran is the one the adapter returned.
    write(&p.root, "a.txt", "three\n");
    let r = p.gate(r#"test "$HEXA_TEST_CONFINEMENT_WRAPPED" = recorded"#, &[(k, &v)]);
    assert_eq!(r.code, 0, "the evidence ran as the adapter returned it:\n{}", r.all());
    assert_eq!(p.recorded().len(), 2);
}

/// The places in `src` that start `sh -c` or `bash -c` without the marker
/// that says the command is not a gate, as 1-based line numbers. Only the
/// code before a file's `#[cfg(test)]` counts.
fn unconfined_shells(src: &str) -> Vec<usize> {
    let lines: Vec<&str> = src.lines().collect();
    let end = lines.iter().position(|l| l.trim_start().starts_with("#[cfg(test)]")).unwrap_or(lines.len());
    let starts = |l: &str| {
        let l = l.replace(' ', "");
        ["Command::new(\"sh\")", "Command::new(\"bash\")", "child(\"sh\")", "child(\"bash\")", "cmd(\"sh\")", "cmd(\"bash\")"]
            .iter()
            .any(|p| l.contains(p))
    };
    let mut found = Vec::new();
    for i in 0..end {
        if lines[i].trim_start().starts_with("//") || !starts(lines[i]) {
            continue;
        }
        let window = &lines[i..(i + 7).min(end)];
        if !window.iter().any(|l| l.contains("\"-c\"")) {
            continue;
        }
        let above = &lines[i.saturating_sub(3)..i];
        if above.iter().chain(std::iter::once(&lines[i])).any(|l| l.contains("confinement: not a gate")) {
            continue;
        }
        found.push(i + 1);
    }
    found
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// S02: every `bash -c` of a gate outside the adapters goes through the one
/// builder; one added elsewhere fails this test, which names the file and line.
#[test]
fn s02_no_gate_starts_a_shell_outside_the_confined_builder() {
    // The guard finds a new one, by file and line.
    let planted = "fn x() {}\nfn run(cmd: &str) {\n    let o = std::process::Command::new(\"bash\")\n        .arg(\"-c\")\n        .arg(cmd);\n}\n";
    assert_eq!(unconfined_shells(planted), vec![3]);
    let marked = "fn run(cmd: &str) {\n    // confinement: not a gate (the person's own shell line)\n    let o = std::process::Command::new(\"sh\").args([\"-c\", cmd]);\n}\n";
    assert!(unconfined_shells(marked).is_empty());

    let ws = workspace();
    let mut files = Vec::new();
    rust_files(&ws.join("hexa-exec/src"), &mut files);
    rust_files(&ws.join("hexa-cli/src"), &mut files);
    files.sort();
    let mut builders = 0;
    let mut offenders = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&ws).unwrap().display().to_string();
        let src = std::fs::read_to_string(f).unwrap();
        let name = f.file_name().unwrap().to_string_lossy();
        // The adapters are where the confined shell is built.
        if rel.starts_with("hexa-exec/src/") && name.starts_with("confine") {
            builders += 1;
            continue;
        }
        for line in unconfined_shells(&src) {
            offenders.push(format!("{rel}:{line}"));
        }
    }
    assert!(builders >= 2, "the builder and at least one adapter live in hexa-exec/src/confine*.rs");
    assert!(offenders.is_empty(), "a gate or evidence command starts a shell outside the confined builder:\n{}", offenders.join("\n"));
}

// ── §2 the policy ────────────────────────────────────────────────────────────

/// S06: the policy module reaches nothing outside its arguments, and sits in
/// the domain with no violation.
#[test]
fn s06_the_policy_module_reaches_nothing_outside_its_arguments() {
    let rel = "hexa-core/src/domain/confinement.rs";
    let src = std::fs::read_to_string(workspace().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let code: String = src.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    for banned in [
        "std::fs", "std::env", "std::process", "std::net", "std::time", "SystemTime", "Instant", "chrono", "tokio",
        "reqwest", "std::os", "libc",
    ] {
        assert!(!code.contains(banned), "{rel} reaches outside its arguments: {banned}");
    }
    assert!(code.contains("pub fn resolve_policy("), "{rel} defines resolve_policy");
    // `~` in deny_read and write_allow is expanded from the home argument, in
    // the module itself, never from the environment.
    assert!(code.contains("fn expand_home("), "{rel} expands ~ from its home argument");
    let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
        .args(["analyze", ".", "--file", rel])
        .current_dir(workspace())
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    assert!(o.status.success(), "{text}");
    assert!(text.contains(rel) && !text.contains("violation"), "{text}");
    let pj = std::fs::read_to_string(workspace().join(".hexa/project.json")).unwrap();
    assert!(!pj.contains(rel), "no analyze.layers entry moves it out of the domain");
}

/// S07: env_allow ["*"] hands the gate the whole environment, and the result
/// says the environment was inherited.
#[test]
fn s07_env_allow_star_inherits_the_environment_and_the_result_says_so() {
    let p = project(json!({ "adapter": "none", "env_allow": ["*"] }));
    let r = p.gate(r#"test "$GH_TOKEN" = seen-by-the-gate"#, &[("GH_TOKEN", "seen-by-the-gate")]);
    assert_eq!(r.code, 0, "the gate saw GH_TOKEN:\n{}", r.all());
    let v = r.result();
    assert_eq!(v["confined"], "none", "{v}");
    assert_eq!(v["env"], "inherited", "{v}");
    assert!(p.head_message().contains("env: inherited"), "{}", p.head_message());
}

// ── §3 the adapters ──────────────────────────────────────────────────────────

/// S08: under none, the environment allowlist still holds.
#[test]
fn s08_under_none_the_gate_does_not_see_a_forge_token() {
    let p = project(json!({ "adapter": "none" }));
    let r = p.gate("env > gate-env.txt", &[("GH_TOKEN", "secret-forge-token")]);
    assert_eq!(r.code, 0, "{}", r.all());
    let seen = read(&p.root, "gate-env.txt");
    assert!(seen.contains("PATH="), "the gate ran env: {seen}");
    assert!(!seen.contains("GH_TOKEN") && !seen.contains("secret-forge-token"), "{seen}");
    assert_eq!(r.result()["confined"], "none", "{}", r.all());
}

/// A listener on `addr` answering every request with `body`, for as long as
/// the test runs; its address.
fn http_listener(addr: &str, body: &'static str) -> String {
    let listener = TcpListener::bind(addr).unwrap_or_else(|e| panic!("bind {addr}: {e}"));
    let at = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { break };
            let mut reader = BufReader::new(s.try_clone().unwrap());
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
            }
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    at
}

/// S11: under landlock, a gate writes only to its worktree and reaches only
/// the hosts the project allows.
#[test]
fn s11_under_landlock_a_gate_writes_only_its_worktree_and_reaches_only_allowed_hosts() {
    if !cfg!(target_os = "linux") {
        skip("landlock is Linux's");
        return;
    }
    if Command::new("curl").arg("--version").output().map(|o| !o.status.success()).unwrap_or(true) {
        skip("no curl on PATH");
        return;
    }
    let allowed = http_listener("127.0.0.1:0", "from-the-allowed-host");
    let other = http_listener("127.0.0.2:0", "from-the-second-address");
    let p = project(json!({ "adapter": "landlock", "allow_hosts": ["127.0.0.1"] }));
    let script = format!(
        "echo inside > wrote-in-worktree.txt\n\
         touch \"$HOME/escape.txt\" 2>/dev/null\n\
         curl -s --max-time 10 -p -x \"$HTTPS_PROXY\" http://{allowed}/ > via-proxy.txt 2>&1\n\
         curl -s --max-time 10 -p -x \"$HTTPS_PROXY\" http://{other}/ > second.txt 2>&1\n\
         curl -s --max-time 5 http://{other}/ >> second.txt 2>&1\n\
         true"
    );
    let r = p.gate(&script, &[]);
    if r.all().contains("confinement-unavailable") {
        skip(&format!("landlock cannot confine on this machine: {}", r.all()));
        return;
    }
    assert_eq!(r.code, 0, "{}", r.all());
    assert_eq!(r.result()["confined"], "landlock", "{}", r.all());
    assert!(!p.home.join("escape.txt").exists(), "the gate wrote outside its worktree");
    assert_eq!(read(&p.root, "wrote-in-worktree.txt"), "inside\n", "a write inside the worktree succeeds");
    assert!(
        read(&p.root, "via-proxy.txt").contains("from-the-allowed-host"),
        "the allowed host is reachable: {}\n{}",
        read(&p.root, "via-proxy.txt"),
        r.all()
    );
    assert!(
        !read(&p.root, "second.txt").contains("from-the-second-address"),
        "the second address is not: {}",
        read(&p.root, "second.txt")
    );
}

// ── §4 no silent fallback ────────────────────────────────────────────────────

/// S12: a named adapter that cannot confine fails the gate before it starts,
/// and nothing is committed.
#[test]
fn s12_a_named_adapter_that_cannot_confine_fails_before_the_command_starts() {
    let p = project(json!({ "adapter": "landlock" }));
    let before = p.commits();
    let r = p.gate("touch started.txt", &[("HEXA_TEST_CONFINEMENT_PROBE", "landlock=unavailable:no Landlock in the kernel")]);
    assert_ne!(r.code, 0, "{}", r.all());
    let v = r.result();
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["code"], "confinement-unavailable", "{v}");
    assert!(r.all().contains("no Landlock in the kernel"), "the probe's reason: {}", r.all());
    assert!(r.all().contains("sandbox.adapter"), "the setting: {}", r.all());
    assert!(!p.root.join("started.txt").exists(), "the command was not started");
    assert_eq!(p.commits(), before, "nothing was committed");
}

/// S13: auto with nothing that can confine runs under none, and says so on
/// its first line and in its record.
#[test]
fn s13_auto_with_nothing_available_says_so_first_and_in_the_record() {
    let p = project(json!({ "adapter": "auto" }));
    let reason = "user namespaces are disabled";
    let probe = format!("landlock=unavailable:{reason};sandbox-exec=unavailable:{reason};container=unavailable:{reason}");
    let r = p.gate("true", &[("HEXA_TEST_CONFINEMENT_PROBE", &probe)]);
    assert_eq!(r.code, 0, "{}", r.all());
    let platform = if cfg!(target_os = "macos") { "sandbox-exec" } else { "landlock" };
    let note = format!("confinement: none (auto: {platform} unavailable: {reason})");
    assert_eq!(r.out.lines().next(), Some(note.as_str()), "{}", r.all());
    let runs = p.gate_runs();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["confinement"], note, "{runs:?}");
    assert_eq!(runs[0]["confined"], "none", "{runs:?}");
}

// ── §5 every result says what it ran under ───────────────────────────────────

/// S14: a passing gate under none says so in the run record, the JSON object
/// printed last, and the commit's Gate: trailer.
#[test]
fn s14_the_record_the_result_and_the_trailer_each_carry_confined() {
    let p = project(json!({ "adapter": "none" }));
    let r = p.gate("true", &[]);
    assert_eq!(r.code, 0, "{}", r.all());
    assert_eq!(r.result()["confined"], "none", "{}", r.all());
    let runs = p.gate_runs();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["confined"], "none", "{runs:?}");
    let msg = p.head_message();
    let trailer = msg.lines().find(|l| l.starts_with("Gate: ")).unwrap_or_else(|| panic!("no Gate: trailer:\n{msg}"));
    assert!(trailer.contains("confined: none"), "{trailer}");
}

// ── §6 the eval and the bench run confined ───────────────────────────────────

/// A stand-in `claude` that makes the outcome pass and replays a transcript.
fn stub_claude(dir: &Path) -> String {
    let t = dir.join("transcript.jsonl");
    let lines = [
        json!({"type": "system", "subtype": "init", "cwd": "/tmp/r", "session_id": "s", "tools": ["Bash"], "model": "stand-in"}),
        json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 1, "total_cost_usd": 0.01, "result": "done"}),
    ];
    std::fs::write(&t, lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
    let p = dir.join("claude");
    std::fs::write(&p, format!("#!/bin/sh\n[ \"$1\" = --version ] && {{ echo fake; exit 0; }}\ntouch done\ncat '{}'\n", t.display()))
        .unwrap();
    executable(&p);
    format!("{}:{}", dir.display(), std::env::var("PATH").unwrap_or_default())
}

/// S16: the eval wraps the setup, the model and the outcome; only the model's
/// policy allows the inference endpoint.
#[test]
fn s16_the_eval_wraps_setup_model_and_outcome_and_only_the_model_reaches_the_endpoint() {
    let p = project(json!({ "adapter": "none", "allow_hosts": ["crates.io"] }));
    let mut pj: Value = serde_json::from_str(&read(&p.root, ".hexa/project.json")).unwrap();
    pj["inference"] = json!({ "budget_usd_per_day": 100.0 });
    write(&p.root, ".hexa/project.json", &serde_json::to_string_pretty(&pj).unwrap());
    let s = p.root.join("evals/hexa-usage/confined");
    write(&s, "fixture/README.md", "confined\n");
    write(
        &s,
        "scenario.toml",
        "prompt = 'Do the thing.'\nsetup = ['touch setup-ran']\noutcome = 'test -f done'\noutcome_fails_at_start = true\nmax_turns = 5\nbudget_usd = 0.5\n\n[[expect_verbs]]\nid = \"hexa\"\npattern = '\\bhexa\\b'\nweight = 1\n",
    );
    git(&p.root, &["add", "-A"]);
    git(&p.root, &["commit", "-qm", "scenario"]);
    let bin = tempfile::tempdir().unwrap();
    let path = stub_claude(bin.path());
    let (k, v) = p.recording();
    let r = p.hexa(
        &["eval", "run", "--scenario", "confined", "--model", "stand-in"],
        &[(k, &v), ("PATH", &path), ("ANTHROPIC_BASE_URL", "https://endpoint.test:8443")],
    );
    assert_eq!(r.code, 0, "{}", r.all());
    let rec = p.recorded();
    let find = |what: &str, pred: &dyn Fn(&str) -> bool| -> Value {
        rec.iter()
            .find(|x| pred(x["shell"].as_str().unwrap_or("")))
            .cloned()
            .unwrap_or_else(|| panic!("the {what} was not wrapped: {rec:#?}\n{}", r.all()))
    };
    let setup = find("setup", &|s| s.contains("touch setup-ran"));
    let model = find("model process", &|s| s.trim_start().starts_with("claude ") || s.contains(" claude "));
    let outcome = find("outcome", &|s| s.contains("test -f done"));
    assert_eq!(hosts(&setup), vec!["crates.io"], "{setup}");
    assert_eq!(hosts(&outcome), vec!["crates.io"], "{outcome}");
    assert_eq!(hosts(&model), vec!["crates.io", "endpoint.test"], "{model}");
    let repo = model["dir"].as_str().unwrap_or_default();
    assert!(repo.contains("hexa-eval-confined"), "the scenario's repository is the worktree: {model}");
    assert_eq!(setup["dir"], model["dir"], "{setup} {model}");
}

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

/// S17: every gate command of a bench fixture goes through the adapter.
#[test]
fn s17_the_bench_runs_each_fixture_gate_through_the_adapter() {
    let p = project(json!({ "adapter": "none" }));
    let url = model_double("done");
    let root = &p.root;
    let pj = json!({ "name": "b", "id": "00000000-test", "lifecycle_enforcement": "advisory", "sandbox": { "adapter": "none" },
        "inference": { "budget_usd_per_day": 100.0, "tier_models": { "t1": "double-model", "t2": "double-model", "t2.5": "double-model" },
                       "react_models": ["double-model"] } });
    write(root, ".hexa/project.json", &serde_json::to_string_pretty(&pj).unwrap());
    let registry = format!(
        r#"{{"endpoints":[{{"id":"double","url":"{url}","provider":"openai-compat","model":"double-model","models":"[\"double-model\"]","apiKeyRef":"","requiresAuth":false,"status":"healthy"}}]}}"#
    );
    write(&p.home, ".hexa/inference-servers.json", &registry);
    write(
        root,
        "corpus/tiny.json",
        &json!({"id": "tiny", "tier": "t1", "status": "verified", "instruction": "Change a to b in t.txt.",
                "target_file": "t.txt", "oracle": {"setup_files": {}, "command": "grep -q b t.txt"}})
        .to_string(),
    );
    write(root, ".gitignore", ".hexa/loop.json\n.hexa/loop.lock\n.hexa/graph/\ncorpus/\n");
    write(root, "t.txt", "a\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "bench floor"]);
    let (k, v) = p.recording();
    let r = p.hexa(&["bench", "agentic", "--corpus", "corpus", "--arms", "react", "--model", "double-model", "--json"], &[(k, &v)]);
    assert_eq!(r.code, 0, "{}", r.all());
    let rec = p.recorded();
    assert!(
        rec.iter().any(|x| x["shell"].as_str().is_some_and(|s| s.contains("grep -q b t.txt"))),
        "the fixture's gate went through the adapter: {rec:#?}\n{}",
        r.all()
    );
    for x in &rec {
        assert_eq!(x["adapter"], "none", "{x}");
    }
}

// ── §8 where something else confines ────────────────────────────────────────

/// S22: under test.remote, the runner's template is not wrapped, and the
/// result records confined: remote.
#[test]
fn s22_a_remote_gate_is_not_wrapped_and_records_remote() {
    let p = project(Value::Null);
    let dir = tempfile::tempdir().unwrap();
    let origin = dir.path().join("origin.git");
    git(dir.path(), &["init", "-q", "--bare", origin.to_str().unwrap()]);
    git(&p.root, &["remote", "add", "origin", origin.to_str().unwrap()]);
    let runner = dir.path().join("runner.sh");
    std::fs::write(
        &runner,
        format!(
            "#!/bin/bash\nd=$(mktemp -d)\ngit clone -q '{o}' \"$d/c\" && cd \"$d/c\" && git checkout -q \"$1\" || exit 2\n\
             echo \"runner: testing $(git rev-parse HEAD)\"\nbash -c \"$2\"; rc=$?\ncd /; rm -rf \"$d\"; exit $rc\n",
            o = origin.display()
        ),
    )
    .unwrap();
    executable(&runner);
    let pj = json!({ "name": "p", "id": "00000000-test", "lifecycle_enforcement": "advisory",
                     "test": { "remote": format!("bash {} {{commit}} {{cmd}}", runner.display()) } });
    write(&p.root, ".hexa/project.json", &serde_json::to_string_pretty(&pj).unwrap());
    git(&p.root, &["add", ".hexa/project.json"]);
    git(&p.root, &["commit", "-qm", "remote"]);
    git(&p.root, &["push", "-q", "origin", "main"]);
    git(&p.root, &["checkout", "-q", "-b", "feat"]);
    git(&p.root, &["push", "-q", "-u", "origin", "feat"]);
    let (k, v) = p.recording();
    let r = p.gate("test -f a.txt", &[(k, &v)]);
    assert_eq!(r.code, 0, "{}", r.all());
    let v = r.result();
    assert_eq!(v["mode"], "remote", "{v}");
    assert_eq!(v["confined"], "remote", "{v}");
    let rec = p.recorded();
    assert!(
        !rec.iter().any(|x| x["shell"].as_str().is_some_and(|s| s.contains("runner.sh"))),
        "the remote template was wrapped: {rec:#?}"
    );
}
