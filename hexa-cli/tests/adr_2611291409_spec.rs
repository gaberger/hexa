//! ADR-2611291409: `hexa hey` and the prompt hook say when they are unsure.
//!
//! One test per scenario of docs/specs/ADR-2611291409.json, written from the
//! accepted scenarios before the code, not derived from it. The routing table
//! is exercised through its port; `hexa hey` and `hexa hook route` through
//! the built binary in a temp project. The decider's model is a loopback
//! stub. Nothing here spends.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

use hexa_cli::commands::hook::{classify_scored, Tier};
use hexa_core::ports::intent::{rank, route, unsure, Band, Routed, ScoredRoute};
use serde_json::{json, Value};

/// Every request in ADR-2610271308's route tests (its corpus, with the
/// requests the where-am-I, design and drift tests name), and the route each
/// had before this decision: `(text, kind, command)`.
const BEFORE: &[(&str, &str, &str)] = &[
    ("", "none", ""),
    (" ", "none", ""),
    ("grade the architecture", "hexa", "analyze ."),
    ("what's the architecture grade", "hexa", "analyze ."),
    ("show me the git status", "shell", "git status"),
    ("what's the git status", "shell", "git status"),
    ("show recent commits", "shell", "git log --oneline -20"),
    ("what changed (diff)", "shell", "git diff --stat"),
    ("harden nowhere/at-all", "hexa", "harden nowhere/at-all"),
    ("harden src/parser", "hexa", "harden src/parser"),
    ("harden it", "none", ""),
    ("harden", "none", ""),
    ("bug-hunt src/parser", "hexa", "harden src/parser"),
    ("bug-hunt", "none", ""),
    ("search memory for retry backoff", "hexa", "memory search retry backoff"),
    ("search memory", "none", ""),
    ("memory search", "none", ""),
    ("where does the work stand", "hexa", "loop"),
    ("what should I do next", "hexa", "go"),
    ("check every decision's gate", "hexa", "adr gates"),
    ("check my install", "hexa", "doctor"),
    ("update hexa", "hexa", "self-update --check"),
    ("update hexa now", "hexa", "self-update --check"),
    ("self-update", "hexa", "self-update --check"),
    ("clean up the dev worktrees", "hexa", "dev worktree cleanup"),
    ("validate the brain", "none", ""),
    ("show my inbox", "none", ""),
    ("give me the brief", "none", ""),
    ("run the report audit", "none", ""),
    ("secrets status", "none", ""),
    ("scheduler status", "none", ""),
    ("make me a sandwich", "none", ""),
    ("doctr plz", "none", ""),
    ("HARDEN SRC/PARSER", "hexa", "harden SRC/PARSER"),
    ("Grade The Architecture", "hexa", "analyze ."),
    ("analyze", "hexa", "analyze ."),
    ("loop", "hexa", "loop"),
    ("go", "hexa", "go"),
    ("doctor", "hexa", "doctor"),
    ("adr gates", "hexa", "adr gates"),
    ("please harden lib/a.rs and lib/b.rs", "hexa", "harden lib/a.rs"),
    ("search memory for 🦀 unicode", "hexa", "memory search 🦀 unicode"),
    ("git", "shell", "git status"),
    ("status", "hexa", "status"),
    ("\n\t\r", "none", ""),
    ("!!!???", "none", ""),
    ("rm -rf /", "none", ""),
    ("nqvppg c-niwhsf", "none", ""),
    ("vhrulcyocny-", "none", ""),
    ("wdz twuxzycfjtraxr", "none", ""),
    ("-//", "none", ""),
    (" xhnkcqmn qwvumw", "none", ""),
    ("k/bhpdx.zucdlyoxdse r", "none", ""),
    ("alixkjtgcx-e", "none", ""),
    ("z.mslgzwfalepiacxhabyi", "none", ""),
    ("rht c./ifuqwzed", "none", ""),
    ("gao-/sdyiixspoqswl/nd", "none", ""),
    ("typnfbsryo  jaqcryzsgoy", "none", ""),
    ("qs/oof", "none", ""),
    ("fzrncvb", "none", ""),
    ("r/-skhnl", "none", ""),
    ("f", "none", ""),
    ("lmtgzuylmpco/x", "none", ""),
    (".kqavns", "none", ""),
    ("ck", "none", ""),
    ("pmwoy fe.gtgolk", "none", ""),
    ("cnapmv -mm./qjq/xt.../", "none", ""),
    ("-rxedhl-u", "none", ""),
    ("dhh.batmlne vkybrl/h", "none", ""),
    ("yhew/dqtchnazoomel", "none", ""),
    ("/zosqja x/mou", "none", ""),
    ("csumberubzibizin", "none", ""),
    ("hoyagws..r-", "none", ""),
    ("skea", "none", ""),
    ("qq", "none", ""),
    ("hait eprj.hpv", "none", ""),
    ("rbcrj.jeyeee", "none", ""),
    ("gukuis eerjlyiy", "none", ""),
    ("w- eh -p", "none", ""),
    ("w-aj", "none", ""),
    ("zzssfzuouur-ocuxxolbvux", "none", ""),
    ("a.tqni fcgw/-otw/a/.sm", "none", ""),
    ("ru.pm.iv/zxtegu", "none", ""),
    ("bnx/fjvcen", "none", ""),
    ("s-jon lmsret/", "none", ""),
    (" vkiz .kmlnjimclytlbdcn", "none", ""),
    ("who uses src/a.rs", "hexa", "graph consumers src/a.rs"),
    ("what depends on src/a.rs?", "hexa", "graph consumers src/a.rs"),
    ("is it safe to delete src/a.rs", "hexa", "graph consumers src/a.rs"),
    ("where am I", "hexa", "status"),
    ("what next", "hexa", "go"),
    ("who uses it", "none", ""),
    ("brainstorm an offline sync mode", "hexa", "design brainstorm \"an offline sync mode\""),
    ("review the design in docs/design/idea.md", "hexa", "design review docs/design/idea.md"),
    ("review my design", "none", ""),
    ("review my design docs/designs/d.md", "hexa", "design review docs/designs/d.md"),
    ("check for drift", "hexa", "drift"),
    ("do the docs match the code?", "hexa", "drift"),
];

// ------------------------------------------------------------- requests ----

/// Matches two routes about equally: the plans and the inference providers.
const TWO: &str = "list the plans and providers";
/// Matches one route, plainly.
const SURE: &str = "grade the architecture";
/// Its only match is a hint, not a request.
const WEAK_ONLY: &str = "help me with my setup";

/// Requests that must land in the ask band.
const MUST_LAND: &[&str] = &[
    TWO,
    WEAK_ONLY,
    "check the git history and grade the architecture",
    "show the docs and the tests",
];

/// Requests that must not land in it.
const MUST_NOT: &[&str] = &[
    SURE,
    "harden src/parser",
    "check for drift",
    "update hexa",
    "search memory for retry backoff",
    "who uses src/a.rs",
    "what next",
    "doctor",
    "status",
];

/// A prompt that only just reaches T3: one feature verb and one subsystem noun.
const CLOSE_PROMPT: &str = "implement the retry helper in the adapter";
/// The same, with one more work verb.
const CLOSE_PROMPT_2: &str = "implement the retry helper in the adapter and add logging";

/// The hook's T3 suite, as it stood before this decision.
const T3_BEFORE: &[&str] = &[
    "implement OAuth login with refresh tokens",
    "add support for a new mcp tool that dispatches swarms",
    "build an end-to-end audit pipeline across all adapters",
    "design a new authentication subsystem with JWT",
    "implement a new feature for spacetimedb module deployment via the CLI",
    "implement the auth subsystem with jwt",
    "build a new feature for the database migration pipeline",
];

/// The hook's T2 suite, as it stood before this decision.
const T2_BEFORE: &[&str] = &[
    "add a helper function to trim whitespace",
    "refactor the retry loop in fs_adapter",
    "update the timeout in the llm adapter",
];

/// The hook's T1 cases, as they stood before this decision.
const T1_BEFORE: &[&str] = &[
    "how does the planner work?",
    "what is HexFlo?",
    "can you explain the ADR process",
    "why do workplans need specs first?",
    "show me the hook router",
    "fix typo in README",
    "rename getCwd to getCurrentWorkingDirectory",
    "add a comment explaining the regex",
    "update the docstring on fn foo",
    "run rustfmt",
    "",
    "   ",
    "yes",
    "go ahead",
    "lgtm",
    "rename the variable that implements the OAuth feature",
    "add a comment explaining the migration pipeline endpoint",
    "fix typo in the authentication subsystem adapter module",
];

/// The hook's false-positive suite, as it stood before this decision: none
/// of these may be T3.
const FALSE_POSITIVES_BEFORE: &[&str] = &[
    "what files does the route hook read?",
    "how does classify_prompt differ from classify_work_intent?",
    "show me the SessionState struct",
    "explain the three-tier sizing",
    "fix typo in the ADR header",
    "rename the Tier variants to Todo/MiniPlan/Workplan",
    "add a comment to the match arm",
    "reformat the tests module with rustfmt",
    "why is the threshold at score >= 4?",
    "can you explain how the scoring works?",
    "update the docstring on classify_work_intent",
    "yes",
    "lgtm",
    "go ahead",
    "hexa skip plan: implement oauth",
    "?",
    "",
    "run rustfmt",
    "one-line fix to the regex",
];

fn command_of(r: &Routed) -> Option<&str> {
    match r {
        Routed::Hexa(r) | Routed::Shell(r) => Some(r.command.as_str()),
        Routed::None => None,
    }
}

fn commands(ranked: &[ScoredRoute]) -> Vec<String> {
    ranked.iter().filter_map(|s| command_of(&s.routed).map(str::to_string)).collect()
}

// ---------------------------------------------------------------- stub ----

/// A loopback chat-completions endpoint that answers `reply` and keeps the
/// request bodies.
struct Stub {
    port: u16,
    bodies: Arc<Mutex<Vec<String>>>,
}

impl Stub {
    fn start(reply: &str) -> Stub {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let b = bodies.clone();
        let reply = json!({"id": "c", "model": "t1-stub",
            "choices": [{"message": {"role": "assistant", "content": reply}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 20, "completion_tokens": 1}})
        .to_string();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                serve(c, &b, &reply);
            }
        });
        Stub { port, bodies }
    }
    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
    fn bodies(&self) -> Vec<String> {
        self.bodies.lock().unwrap().clone()
    }
}

fn serve(c: TcpStream, bodies: &Arc<Mutex<Vec<String>>>, reply: &str) {
    let mut r = BufReader::new(c.try_clone().unwrap());
    let mut first = String::new();
    if r.read_line(&mut first).is_err() {
        return;
    }
    let mut len = 0usize;
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" {
            break;
        }
        if let Some((k, v)) = l.trim_end().split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    let mut b = vec![0u8; len];
    let _ = r.read_exact(&mut b);
    bodies.lock().unwrap().push(String::from_utf8_lossy(&b).to_string());
    let mut c = c;
    let _ = write!(
        c,
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
        reply.len()
    );
}

// ------------------------------------------------------------- project ----

struct Project {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    dir: PathBuf,
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@x", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// A hexa project in a git repo, with `project` as its `.hexa/project.json`
/// and `registry` as `~/.hexa/inference-servers.json`.
fn project(project: Value, registry: Option<Value>) -> Project {
    let tmp = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(tmp.path()).unwrap();
    let home = base.join("home");
    let dir = base.join("repo");
    std::fs::create_dir_all(home.join(".hexa")).unwrap();
    std::fs::create_dir_all(dir.join(".hexa")).unwrap();
    let mut p = project;
    p["name"] = json!("p");
    p["id"] = json!("00000000-test");
    std::fs::write(dir.join(".hexa/project.json"), p.to_string()).unwrap();
    if let Some(r) = registry {
        std::fs::write(home.join(".hexa/inference-servers.json"), r.to_string()).unwrap();
    }
    std::fs::write(dir.join("README.md"), "# p\n").unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "init"]);
    Project { _tmp: tmp, home, dir }
}

impl Project {
    fn hexa(&self, args: &[&str], stdin: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(args)
            .current_dir(&self.dir)
            .env("HOME", &self.home)
            .env("HEXA_HOME", self.home.join(".hexa"))
            .env("HEXA_PROJECT_ROOT", &self.dir)
            .env("CLAUDE_PROJECT_DIR", &self.dir)
            .env("HEXA_NO_CLAUDE_MODS", "1")
            .env("HEXA_NO_UPDATE_CHECK", "1")
            .env("HEXA_NO_CACHE", "1")
            .env("NO_COLOR", "1")
            .env("HEXA_AUTO_PLAN", "0")
            .env_remove("HEXA_MANAGED")
            .env_remove("HEXA_INTERNAL")
            .env_remove("HEXA_TASK")
            .env_remove("HEXA_SESSION_ID")
            .env_remove("CLAUDE_SESSION_ID")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    }

    fn hey(&self, args: &[&str], stdin: &str) -> Output {
        let mut a = vec!["hey"];
        a.extend_from_slice(args);
        self.hexa(&a, stdin)
    }

    fn hook_route(&self, session: &str, prompt: &str) -> Output {
        let p = json!({"session_id": session, "hook_event_name": "UserPromptSubmit", "cwd": self.dir, "prompt": prompt});
        self.hexa(&["hook", "route"], &p.to_string())
    }

    fn session_state(&self, session: &str) -> Value {
        let p = self.home.join(format!(".hexa/sessions/agent-{session}.json"));
        serde_json::from_str(&std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())))
            .unwrap()
    }

    /// A file a routed command would leave if it ran: none of the routes
    /// here write one, so the tree must stay as it was.
    fn tree(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut stack = vec![self.dir.clone()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.file_name().is_some_and(|n| n == ".git") {
                    continue;
                }
                if p.is_dir() {
                    stack.push(p);
                } else {
                    out.push(p.strip_prefix(&self.dir).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        out.sort();
        out
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn all(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// The JSON object on the last non-empty line of stdout.
fn json_of(o: &Output) -> Value {
    let out = stdout(o);
    let line = out.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    serde_json::from_str(line).unwrap_or_else(|e| panic!("not JSON ({e}): {out}"))
}

/// Text that a `hexa hey` run prints only when it ran the route.
fn ran(o: &Output) -> bool {
    stdout(o).contains("completed") || stdout(o).contains("failed:")
}

// ================================================================= §1 ====

/// S01: rank returns every matching route, highest first, deterministically.
#[test]
fn s01_rank_returns_every_matching_route_highest_first() {
    let a = rank(TWO);
    let b = rank(TWO);
    assert_eq!(a, b, "the same text gives the same list");
    assert_eq!(a.len(), 2, "two routes match {TWO:?}: {a:?}");
    let cmds = commands(&a);
    assert!(cmds.contains(&"plan list".to_string()), "{cmds:?}");
    assert!(cmds.contains(&"config inference list".to_string()), "{cmds:?}");
    assert!(a.windows(2).all(|w| w[0].score >= w[1].score), "highest first: {a:?}");
    assert!(a.iter().all(|s| s.score > 0 && s.score <= 100), "scores are 1 to 100: {a:?}");
    assert!(a.iter().all(|s| command_of(&s.routed).is_some()), "no Routed::None in a ranking");

    // Control: a request that matches nothing ranks nothing.
    assert!(rank("make me a sandwich").is_empty());
    // And one that matches one route ranks one.
    assert_eq!(commands(&rank(SURE)), vec!["analyze .".to_string()]);
}

/// S02: route is unchanged when the top is sure.
#[test]
fn s02_route_is_unchanged() {
    for (text, kind, command) in BEFORE {
        let got = route(text);
        let (k, c) = match &got {
            Routed::Hexa(r) => ("hexa", r.command.as_str()),
            Routed::Shell(r) => ("shell", r.command.as_str()),
            Routed::None => ("none", ""),
        };
        assert_eq!((k, c), (*kind, *command), "route({text:?}) changed");
        let ranked = rank(text);
        if !ranked.is_empty() && !unsure(&ranked, &Band::default()) {
            assert_eq!(ranked[0].routed, got, "route({text:?}) is the top of a sure ranking");
        }
    }
    assert!(BEFORE.iter().filter(|(_, k, _)| *k != "none").count() >= 30, "the golden table is not vacuous");
    // Control: some of them rank at all.
    assert!(BEFORE.iter().filter(|(t, _, _)| !rank(t).is_empty()).count() >= 30);
}

// ================================================================= §2 ====

/// S03: a close call prints the two closest routes and runs nothing.
#[test]
fn s03_a_close_call_prints_both_routes_and_runs_nothing() {
    let ranked = rank(TWO);
    assert!(unsure(&ranked, &Band::default()), "{TWO:?} is a close call: {ranked:?}");
    let p = project(json!({}), None);
    let before = p.tree();
    let o = p.hey(&[TWO], "");
    assert_eq!(o.status.code(), Some(3), "a close call exits 3: {}", all(&o));
    assert!(!ran(&o), "it runs neither route: {}", all(&o));
    let out = stdout(&o);
    for s in &ranked[..2] {
        let r = match &s.routed {
            Routed::Hexa(r) | Routed::Shell(r) => r,
            Routed::None => unreachable!(),
        };
        assert!(out.contains(&r.command), "it prints {:?}: {out}", r.command);
        assert!(out.contains(&r.description), "it prints {:?}: {out}", r.description);
    }
    assert_eq!(p.tree(), before);

    let o = p.hey(&["--json", TWO], "");
    assert_eq!(o.status.code(), Some(3), "{}", all(&o));
    let j = json_of(&o);
    assert_eq!(j["unsure"], true, "{j}");
    let routes = j["routes"].as_array().unwrap();
    assert!(routes.len() >= 2, "{j}");
    let cmds: Vec<&str> = routes.iter().filter_map(|r| r["command"].as_str()).collect();
    assert!(cmds.contains(&"plan list") && cmds.contains(&"config inference list"), "{j}");
    assert!(routes.iter().all(|r| r["description"].as_str().is_some_and(|d| !d.is_empty())), "{j}");
}

/// S04: a sure call is not in the band.
#[test]
fn s04_a_sure_call_is_not_in_the_band() {
    let ranked = rank(SURE);
    assert!(!unsure(&ranked, &Band::default()), "{ranked:?}");
    let p = project(json!({}), None);
    let o = p.hey(&["--json", SURE], "");
    assert_eq!(o.status.code(), Some(0), "{}", all(&o));
    let j = json_of(&o);
    assert_eq!(j["unsure"], false, "{j}");
    assert_eq!(j["routes"][0]["command"], "analyze .", "{j}");

    // Routed and run as before.
    let o = p.hey(&[SURE], "");
    assert!(ran(&o), "a sure call runs: {}", all(&o));
    assert!(stdout(&o).contains("Grade the architecture"), "{}", all(&o));
    assert_ne!(o.status.code(), Some(3));

    // Control: the close call is marked unsure by the same flag.
    let j = json_of(&p.hey(&["--json", TWO], ""));
    assert_eq!(j["unsure"], true);
}

/// S05: a weak top score is in the band even with one candidate.
#[test]
fn s05_a_weak_top_is_in_the_band() {
    let ranked = rank(WEAK_ONLY);
    assert_eq!(ranked.len(), 1, "one candidate: {ranked:?}");
    assert!(ranked[0].score < Band::default().min_score, "{ranked:?}");
    assert!(unsure(&ranked, &Band::default()));
    let p = project(json!({}), None);
    let before = p.tree();
    let o = p.hey(&[WEAK_ONLY], "");
    assert_eq!(o.status.code(), Some(3), "{}", all(&o));
    assert!(!ran(&o), "it runs nothing: {}", all(&o));
    assert!(stdout(&o).contains("doctor"), "it prints the route it would have taken: {}", all(&o));
    assert_eq!(p.tree(), before);

    // The thresholds come from hey.min_score: lowered, the same request is sure.
    let low = project(json!({"hey": {"min_score": 30}}), None);
    let j = json_of(&low.hey(&["--json", WEAK_ONLY], ""));
    assert_eq!(j["unsure"], false, "hey.min_score 30 takes it out of the band: {j}");
}

// ================================================================= §3 ====

/// S06: the prompt hook stays quiet in the band.
#[test]
fn s06_the_prompt_hook_stays_quiet_in_the_band() {
    for prompt in [CLOSE_PROMPT, CLOSE_PROMPT_2] {
        let call = classify_scored(prompt);
        assert!(call.close, "{prompt:?} is a close call: {call:?}");
        assert_eq!(call.tier, Tier::T1Todo, "in the band it behaves as T1: {call:?}");
        assert!(call.score >= 4, "it scored T3 and was held back: {call:?}");
    }
    let p = project(json!({}), None);
    let o = p.hook_route("s06", CLOSE_PROMPT);
    assert!(o.status.success(), "{}", all(&o));
    assert!(!stdout(&o).contains("feature-sized"), "no plan is suggested: {}", stdout(&o));
    let state = p.session_state("s06");
    assert_eq!(state["last_tier"], "T1", "{state}");
    assert_eq!(state["last_tier_close"], true, "the saved tier records that the call was close: {state}");
}

/// S07: a clear T3 prompt is still T3.
#[test]
fn s07_a_clear_t3_prompt_is_still_t3() {
    for prompt in T3_BEFORE {
        let call = classify_scored(prompt);
        assert_eq!(call.tier, Tier::T3Workplan, "{prompt:?}: {call:?}");
        assert!(!call.close, "{prompt:?} is not close: {call:?}");
        assert!(call.score >= 4, "the tier comes with the score that made it T3: {call:?}");
    }
    let p = project(json!({}), None);
    let o = p.hook_route("s07", T3_BEFORE[2]);
    assert!(stdout(&o).contains("feature-sized"), "a T3 prompt still gets the plan line: {}", all(&o));
    let state = p.session_state("s07");
    assert_eq!(state["last_tier"], "T3", "{state}");
    assert_eq!(state["last_tier_close"], false, "the saved tier records that the call was not close: {state}");
}

// ================================================================= §4 ====

fn decider_project(decider: bool, t1: bool, stub: &Stub) -> Project {
    let mut cfg = json!({});
    if decider {
        cfg["hey"] = json!({"decider": true});
    }
    if t1 {
        cfg["inference"] = json!({"tier_models": {"t1": "t1-stub"}});
    }
    let registry = json!({"endpoints": [
        {"id": "t1", "url": stub.url(), "provider": "openai_compat", "model": "t1-stub", "status": "healthy"}
    ]});
    project(cfg, Some(registry))
}

/// S08: the decider chooses in the band when turned on.
#[test]
fn s08_the_decider_chooses_in_the_band() {
    let stub = Stub::start("2");
    let p = decider_project(true, true, &stub);
    let j = json_of(&p.hey(&["--json", TWO], ""));
    let second = j["routes"][1]["command"].as_str().unwrap().to_string();
    let first = j["routes"][0]["command"].as_str().unwrap().to_string();
    assert!(stub.bodies().is_empty(), "--json asks no model");

    let o = p.hey(&[TWO], "n\n");
    let out = stdout(&o);
    assert_eq!(stub.bodies().len(), 1, "the T1 model was asked once: {}", all(&o));
    let asked = &stub.bodies()[0];
    assert!(asked.contains("t1-stub"), "it asked the T1 tier's model: {asked}");
    assert!(asked.contains(&first) && asked.contains(&second), "it offered both routes: {asked}");
    let chose = out.lines().find(|l| l.to_lowercase().contains("chose")).unwrap_or("");
    assert!(chose.contains(&second) || out.contains(&format!("chose {second}")), "it shows the second route as the choice: {out}");
    assert!(out.contains("Proceed?"), "it asks for confirmation: {out}");
    assert!(!ran(&o), "answered no, it runs nothing: {out}");
    assert!(out.contains("aborted"), "{out}");
}

/// S09: the decider is off by default and refuses without a T1 model.
#[test]
fn s09_the_decider_is_off_by_default_and_needs_a_t1_model() {
    let stub = Stub::start("2");
    let off = decider_project(false, true, &stub);
    let o = off.hey(&[TWO], "");
    assert_eq!(o.status.code(), Some(3), "with no decider it prints both and exits 3: {}", all(&o));
    assert!(stub.bodies().is_empty(), "no model is asked by default");
    assert!(stdout(&o).contains("plan list") && stdout(&o).contains("config inference list"), "{}", all(&o));

    let none = decider_project(true, false, &stub);
    let o = none.hey(&[TWO], "y\n");
    assert_ne!(o.status.code(), Some(0), "{}", all(&o));
    assert!(all(&o).contains("no-t1-model"), "it refuses with no-t1-model: {}", all(&o));
    assert!(!ran(&o), "it runs nothing: {}", all(&o));
    assert!(stub.bodies().is_empty(), "it guesses nothing");
}

// ================================================================= §5 ====

/// S10: the suites gain ask-band cases.
#[test]
fn s10_the_suites_gain_ask_band_cases() {
    let band = Band::default();
    for t in MUST_LAND {
        let r = rank(t);
        assert!(!r.is_empty() && unsure(&r, &band), "{t:?} must land in the band: {r:?}");
    }
    for t in MUST_NOT {
        let r = rank(t);
        assert!(!r.is_empty() && !unsure(&r, &band), "{t:?} must not land in the band: {r:?}");
    }
    for p in [CLOSE_PROMPT, CLOSE_PROMPT_2] {
        assert!(classify_scored(p).close, "{p:?} must be close");
    }
    for p in T3_BEFORE.iter().chain(T2_BEFORE).chain(T1_BEFORE).chain(FALSE_POSITIVES_BEFORE) {
        assert!(!classify_scored(p).close, "{p:?} must not be close");
    }

    // The crates' own suites hold ask-band cases too.
    let ws = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let intent = std::fs::read_to_string(ws.join("hexa-core/src/domain/intent.rs")).unwrap();
    let hook = std::fs::read_to_string(ws.join("hexa-cli/src/commands/hook/mod.rs")).unwrap();
    for (name, src) in [("intent.rs", &intent), ("hook/mod.rs", &hook)] {
        let tests = &src[src.find("#[cfg(test)]").unwrap_or_else(|| panic!("{name} has a test module"))..];
        assert!(tests.contains("fn ask_band_"), "{name}'s suite has ask-band cases");
    }
}

/// S11: the existing cases are unchanged.
#[test]
fn s11_the_existing_cases_are_unchanged() {
    let ws = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let hook = std::fs::read_to_string(ws.join("hexa-cli/src/commands/hook/mod.rs")).unwrap();
    let tests = &hook[hook.find("#[cfg(test)]").unwrap()..];
    let fp = &tests[tests.find("fn t1_regression_false_positives").expect("the false-positive suite is still there")..];
    let fp = &fp[..fp.find("#[test]").unwrap_or(fp.len())];
    for p in FALSE_POSITIVES_BEFORE {
        assert!(fp.contains(&format!("{p:?}")), "the false-positive suite still holds {p:?}");
        assert_ne!(classify_scored(p).tier, Tier::T3Workplan, "{p:?} is still not T3");
    }
    assert!(fp.contains("Tier::T3Workplan") && fp.contains("assert_ne!"), "with its earlier expectation");
    for p in T3_BEFORE {
        assert_eq!(classify_scored(p).tier, Tier::T3Workplan, "{p:?}");
    }
    for p in T2_BEFORE {
        assert_eq!(classify_scored(p).tier, Tier::T2MiniPlan, "{p:?}");
    }
    for p in T1_BEFORE {
        assert_eq!(classify_scored(p).tier, Tier::T1Todo, "{p:?}");
    }

    // Control: the hook's score is real, not a constant.
    assert!(classify_scored(T3_BEFORE[2]).score > classify_scored(CLOSE_PROMPT).score);
}
