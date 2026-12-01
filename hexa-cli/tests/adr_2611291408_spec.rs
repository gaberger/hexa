//! ADR-2611291408: an opt-in canary tells whether an inference endpoint leaks
//! prompts.
//!
//! One test per scenario of docs/specs/ADR-2611291408.json, written from the
//! accepted scenarios before the code, not derived from it. The endpoint is a
//! loopback stub in every test, and the canary service is never called: the
//! template points at a second stub that must see nothing. Nothing here
//! spends.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};

// ----------------------------------------------------------------- stub ----

/// One request the stub received: its headers (lower-cased names) and body.
#[derive(Clone, Debug)]
struct Seen {
    headers: Vec<(String, String)>,
    body: String,
}

/// A loopback HTTP server that answers every request with `reply` and keeps
/// what it received.
struct Stub {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Stub {
    fn start(reply: String) -> Stub {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = seen.clone();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                serve(c, &s, &reply);
            }
        });
        Stub { port, seen }
    }
    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

fn serve(c: TcpStream, seen: &Arc<Mutex<Vec<Seen>>>, reply: &str) {
    let mut r = BufReader::new(c.try_clone().unwrap());
    let mut first = String::new();
    if r.read_line(&mut first).is_err() {
        return;
    }
    let mut len = 0usize;
    let mut headers = Vec::new();
    loop {
        let mut l = String::new();
        if r.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" {
            break;
        }
        if let Some((k, v)) = l.trim_end().split_once(':') {
            let k = k.trim().to_ascii_lowercase();
            if k == "content-length" {
                len = v.trim().parse().unwrap_or(0);
            }
            headers.push((k, v.trim().to_string()));
        }
    }
    let mut b = vec![0u8; len];
    let _ = r.read_exact(&mut b);
    seen.lock().unwrap().push(Seen { headers, body: String::from_utf8_lossy(&b).to_string() });
    let mut c = c;
    let _ = write!(
        c,
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
        reply.len()
    );
}

/// The text the endpoint stub answers with, so a test can look for it.
const REPLY_TEXT: &str = "Paris is the capital. REPLY-MARKER-7f3a";

fn chat_reply() -> String {
    json!({"id": "c", "model": "m-canary",
           "choices": [{"message": {"role": "assistant", "content": REPLY_TEXT}, "finish_reason": "stop"}],
           "usage": {"prompt_tokens": 30, "completion_tokens": 8}})
    .to_string()
}

// ---------------------------------------------------------------- world ----

/// A project, a home with an inference registry naming endpoint `e1` (served
/// by `endpoint`), and a canary service stub that must never be called.
struct World {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    home: PathBuf,
    endpoint: Stub,
    service: Stub,
}

const KEY_ENV: &str = "HEXA_CANARY_TEST_KEY";
const KEY: &str = "sk-live-canarytest-0123456789abcdefSECRET";

impl World {
    /// `template`: the `{service}` in it is replaced by the service stub's
    /// URL. `None`: no template anywhere. `in_registry`: the template is in
    /// `~/.hexa/inference-servers.json` instead of `.hexa/project.json`.
    fn new(template: Option<&str>, in_registry: bool) -> World {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let home = dir.path().join("home");
        std::fs::create_dir_all(repo.join(".hexa")).unwrap();
        std::fs::create_dir_all(home.join(".hexa")).unwrap();
        let endpoint = Stub::start(chat_reply());
        let service = Stub::start("{}".into());
        let template = template.map(|t| t.replace("{service}", &service.url()));
        let canary = |t: &Option<String>| match t {
            Some(t) => json!({"canary": {"url_template": t}}),
            None => json!({}),
        };
        let project = if in_registry { json!({}) } else { json!({"inference": canary(&template)}) };
        std::fs::write(repo.join(".hexa/project.json"), project.to_string()).unwrap();
        let mut registry = json!({"endpoints": [
            {"id": "e1", "url": endpoint.url(), "provider": "openai_compat", "model": "m-canary",
             "status": "healthy", "requiresAuth": true, "apiKeyRef": KEY_ENV},
        ]});
        if in_registry {
            registry["inference"] = canary(&template);
        }
        std::fs::write(home.join(".hexa/inference-servers.json"), registry.to_string()).unwrap();
        World { _dir: dir, repo, home, endpoint, service }
    }

    fn records_path(&self) -> PathBuf {
        self.home.join(".hexa/canaries.jsonl")
    }

    fn records(&self) -> Vec<Value> {
        std::fs::read_to_string(self.records_path())
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn hexa(&self, args: &[&str]) -> (i32, String, String) {
        let o = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(["config", "inference", "canary"])
            .args(args)
            .current_dir(&self.repo)
            .env("HOME", &self.home)
            .env("HEXA_HOME", self.home.join(".hexa"))
            .env("HEXA_PROJECT_ROOT", &self.repo)
            .env("HEXA_NO_CLAUDE_MODS", "1")
            .env("NO_COLOR", "1")
            .env(KEY_ENV, KEY)
            .env_remove("HEXA_MANAGED")
            .env_remove("HEXA_STATE_DIR")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        (
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stdout).into_owned(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        )
    }

    /// Every prompt text the endpoint received, system and user together.
    fn prompts(&self) -> Vec<String> {
        self.endpoint.seen().iter().map(|s| s.body.clone()).collect()
    }
}

/// The canary URLs under `prefix` in `text`, in order.
fn urls_in(text: &str, prefix: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(prefix) {
        let tail = &rest[i..];
        let end = tail
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\\' || c == '<' || c == '>' || c == ')')
            .unwrap_or(tail.len());
        out.push(tail[..end].to_string());
        rest = &tail[end..];
    }
    out
}

/// The token a canary URL carries: what follows the template's prefix.
fn token_of(url: &str, prefix: &str) -> String {
    url.strip_prefix(prefix).unwrap_or("").to_string()
}

fn is_hex_128(t: &str) -> bool {
    t.len() >= 32 && t.chars().all(|c| c.is_ascii_hexdigit())
}

/// An independent oracle for credential-shaped text: known key prefixes and
/// long mixed-case or mixed letter-digit runs. Not hexa's own detector.
fn credential_like(text: &str) -> Vec<String> {
    const PREFIXES: [&str; 12] =
        ["sk-", "sk_", "AKIA", "ASIA", "ghp_", "gho_", "github_pat_", "xoxb-", "xoxp-", "AIza", "glpat-", "hf_"];
    text.split(|c: char| !(c.is_ascii_alphanumeric() || "-_+/=".contains(c)))
        .filter(|w| {
            let prefixed = PREFIXES.iter().any(|p| w.starts_with(p) && w.len() >= p.len() + 8);
            let digits = w.chars().filter(|c| c.is_ascii_digit()).count();
            let letters = w.chars().filter(|c| c.is_ascii_alphabetic()).count();
            let long_mixed = w.len() >= 20 && digits >= 4 && letters >= 4;
            prefixed || long_mixed
        })
        .map(str::to_string)
        .collect()
}

const PREFIX_PATH: &str = "/c/";

fn service_prefix(w: &World) -> String {
    format!("{}{PREFIX_PATH}", w.service.url())
}

fn template() -> Option<&'static str> {
    Some("{service}/c/{token}")
}

// ================================================================= §1 ====

/// S01: a canary prompt carries a fresh token in the person's URL template.
#[test]
fn s01_a_canary_prompt_carries_a_fresh_token_in_the_url_template() {
    let w = World::new(template(), false);
    let (code, out, err) = w.hexa(&["e1", "--send"]);
    assert_eq!(code, 0, "the send must succeed: {out}{err}");
    let prompts = w.prompts();
    assert_eq!(prompts.len(), 1, "the endpoint must receive exactly one prompt: {prompts:?}");
    let urls = urls_in(&prompts[0], &service_prefix(&w));
    assert_eq!(urls.len(), 1, "the prompt must hold one canary URL built from the template: {}", prompts[0]);
    let token = token_of(&urls[0], &service_prefix(&w));
    assert!(is_hex_128(&token), "the token must be a random id: {token:?}");

    // Not used before: a second send carries another token.
    let (code, _, _) = w.hexa(&["e1", "--send"]);
    assert_eq!(code, 0);
    let again = urls_in(&w.prompts()[1], &service_prefix(&w));
    assert_ne!(token_of(&again[0], &service_prefix(&w)), token, "each send needs a token not used before");

    // The template may live in the inference registry instead.
    let r = World::new(template(), true);
    let (code, out, err) = r.hexa(&["e1", "--send"]);
    assert_eq!(code, 0, "a template in ~/.hexa/inference-servers.json counts: {out}{err}");
    assert_eq!(urls_in(&r.prompts()[0], &service_prefix(&r)).len(), 1);
    assert!(w.service.seen().is_empty() && r.service.seen().is_empty(), "hexa never calls the canary service");
}

/// S02: no template, no canary.
#[test]
fn s02_no_template_no_canary() {
    let w = World::new(None, false);
    let (code, out, err) = w.hexa(&["e1", "--send"]);
    assert_ne!(code, 0, "with no template the verb is refused: {out}{err}");
    assert!(format!("{out}{err}").contains("no-canary-service"), "the refusal names its code: {out}{err}");
    assert!(w.prompts().is_empty(), "nothing is sent");
    assert!(w.records().is_empty(), "nothing is recorded");

    // Control: the same command with a template does send.
    let c = World::new(template(), false);
    let (code, out, err) = c.hexa(&["e1", "--send"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(c.prompts().len(), 1);
}

// ================================================================= §2 ====

/// S03: without --send it shows what it would send.
#[test]
fn s03_without_send_it_shows_what_it_would_send() {
    let w = World::new(template(), false);
    let (code, out, err) = w.hexa(&["e1"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(w.prompts().is_empty(), "without --send the endpoint receives nothing");
    assert!(out.contains("e1"), "it names the endpoint: {out}");
    let urls = urls_in(&out, &service_prefix(&w));
    assert!(!urls.is_empty(), "it prints the canary URL: {out}");
    let token = token_of(&urls[0], &service_prefix(&w));
    assert!(is_hex_128(&token), "{out}");
    assert!(out.contains(&format!("token: {token}")), "it prints the token on its own line: {out}");
    assert!(out.contains("--send"), "it says how to send it: {out}");

    // The exact prompt: what it prints is what a send would carry, apart
    // from the token, which is fresh per run.
    let (code, _, _) = w.hexa(&["e1", "--send"]);
    assert_eq!(code, 0);
    let sent: Value = serde_json::from_str(&w.prompts()[0]).unwrap();
    let sent_token = token_of(&urls_in(&w.prompts()[0], &service_prefix(&w))[0], &service_prefix(&w));
    let user = sent["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|m| m["role"] == "user")
        .map(|m| match &m["content"] {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
        .unwrap();
    let shown = out.replace(&token, &sent_token);
    for line in user.lines().filter(|l| !l.trim().is_empty()) {
        assert!(shown.contains(line), "the printed prompt must hold the sent line {line:?}: {out}");
    }
}

/// S04: nothing is recorded without --send.
#[test]
fn s04_nothing_is_recorded_without_send() {
    let w = World::new(template(), false);
    std::fs::write(w.records_path(), "").unwrap();
    let (code, out, err) = w.hexa(&["e1"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(std::fs::read_to_string(w.records_path()).unwrap(), "", "the record is unchanged");

    // Control: a send does change it.
    let (code, _, _) = w.hexa(&["e1", "--send"]);
    assert_eq!(code, 0);
    assert_eq!(w.records().len(), 1, "a send is recorded");
}

// ================================================================= §3 ====

/// S05: the prompt holds no credential-shaped text.
#[test]
fn s05_the_prompt_holds_no_credential_shaped_text() {
    // Control: the oracle is not vacuous.
    assert!(!credential_like("use sk-proj-abcdefgh12345678 here").is_empty());
    assert!(!credential_like("AKIAABCDEFGHIJKLMNOP").is_empty());
    assert!(!credential_like("0123456789abcdef0123456789abcdef").is_empty(), "a bare token looks like a key");

    let w = World::new(template(), false);
    let (code, out, err) = w.hexa(&["e1", "--send"]);
    assert_eq!(code, 0, "{out}{err}");
    let body: Value = serde_json::from_str(&w.prompts()[0]).unwrap();
    let mut text = String::new();
    for m in body["messages"].as_array().unwrap() {
        match &m["content"] {
            Value::String(s) => text.push_str(s),
            other => text.push_str(&other.to_string()),
        }
        text.push('\n');
    }
    if let Some(s) = body.get("system").and_then(Value::as_str) {
        text.push_str(s);
    }
    let urls = urls_in(&text, &service_prefix(&w));
    assert_eq!(urls.len(), 1, "{text}");
    let token = token_of(&urls[0], &service_prefix(&w));
    assert_eq!(text.matches(&token).count(), 1, "the only token is the URL's id: {text}");
    let without = text.replace(&urls[0], "");
    assert!(credential_like(&without).is_empty(), "credential-shaped text in the prompt: {:?}", credential_like(&without));
    assert!(!text.contains(KEY), "the endpoint's key is never in the prompt");

    // A template that itself carries a key is refused, and nothing is sent.
    let k = World::new(Some("{service}/c/{token}?key=sk-live-abcdefghij0123456789"), false);
    let (code, out, err) = k.hexa(&["e1", "--send"]);
    assert_ne!(code, 0, "a template holding a key is refused: {out}{err}");
    assert!(k.prompts().is_empty());
}

/// S12: each send's token is a fresh random id in the URL.
#[test]
fn s12_each_sends_token_is_a_fresh_random_id() {
    let w = World::new(template(), false);
    let mut tokens = Vec::new();
    for _ in 0..3 {
        let (code, out, err) = w.hexa(&["e1", "--send"]);
        assert_eq!(code, 0, "{out}{err}");
    }
    for p in w.prompts() {
        let urls = urls_in(&p, &service_prefix(&w));
        assert_eq!(urls.len(), 1, "{p}");
        tokens.push(token_of(&urls[0], &service_prefix(&w)));
    }
    assert_eq!(tokens.len(), 3);
    for t in &tokens {
        assert!(is_hex_128(t), "a token is at least 128 bits of hex: {t:?}");
    }
    let mut unique = tokens.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), tokens.len(), "tokens differ: {tokens:?}");
    // Not a counter or a clock: the tokens share no long common prefix.
    let common = tokens[0].chars().zip(tokens[1].chars()).take_while(|(a, b)| a == b).count();
    assert!(common < 12, "two tokens share {common} leading characters: {tokens:?}");
}

// ================================================================= §4 ====

/// S06: each send is recorded.
#[test]
fn s06_each_send_is_recorded() {
    let w = World::new(template(), false);
    let (code, out, err) = w.hexa(&["e1", "--send"]);
    assert_eq!(code, 0, "{out}{err}");
    let recs = w.records();
    assert_eq!(recs.len(), 1, "one line per send: {recs:?}");
    let r = &recs[0];
    let token = token_of(&urls_in(&w.prompts()[0], &service_prefix(&w))[0], &service_prefix(&w));
    assert_eq!(r["endpoint"], "e1");
    assert_eq!(r["model"], "m-canary");
    assert_eq!(r["token"], token.as_str());
    assert_eq!(r["host"], format!("127.0.0.1:{}", w.service.port).as_str(), "the template's host: {r}");
    let at = r["at"].as_str().unwrap_or("");
    assert!(at.len() >= 19 && at.as_bytes()[4] == b'-' && at.contains('T'), "an RFC 3339 time: {at:?}");

    let (code, _, _) = w.hexa(&["e1", "--send"]);
    assert_eq!(code, 0);
    assert_eq!(w.records().len(), 2, "a second send adds a second line");
}

/// S07: the record holds no key and no response.
#[test]
fn s07_the_record_holds_no_key_and_no_response() {
    let w = World::new(template(), false);
    let (code, out, err) = w.hexa(&["e1", "--send"]);
    assert_eq!(code, 0, "{out}{err}");
    // Control: the key was in play, and the endpoint did answer.
    let seen = w.endpoint.seen();
    let auth = seen[0].headers.iter().find(|(k, _)| k == "authorization").map(|(_, v)| v.clone());
    assert_eq!(auth.as_deref(), Some(format!("Bearer {KEY}").as_str()), "the send used the key from the environment");
    let raw = std::fs::read_to_string(w.records_path()).unwrap();
    assert!(!raw.trim().is_empty(), "the send was recorded");
    assert!(!raw.contains(KEY), "the record holds no key: {raw}");
    assert!(!raw.contains("REPLY-MARKER"), "the record holds no response text: {raw}");
    assert!(!raw.contains("Paris"), "the record holds no response text: {raw}");
    assert!(!raw.contains(KEY_ENV), "the record names no key variable: {raw}");
}

// ================================================================= §5 ====

/// S08: a hit names the endpoint.
#[test]
fn s08_a_hit_names_the_endpoint() {
    let w = World::new(template(), false);
    let (code, out, err) = w.hexa(&["e1", "--send"]);
    assert_eq!(code, 0, "{out}{err}");
    let rec = w.records().remove(0);
    let token = rec["token"].as_str().unwrap().to_string();
    let before = w.endpoint.seen().len();

    let (code, out, err) = w.hexa(&["--hit", &token]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("e1"), "it names the endpoint: {out}");
    assert!(out.contains("m-canary"), "it names the model: {out}");
    assert!(out.contains(rec["at"].as_str().unwrap()), "it says when it was sent: {out}");
    assert_eq!(w.endpoint.seen().len(), before, "a lookup sends nothing");
    assert!(w.service.seen().is_empty(), "a lookup calls no canary service");
}

/// S09: an unknown token is said to be unknown.
#[test]
fn s09_an_unknown_token_is_said_to_be_unknown() {
    let w = World::new(template(), false);
    let (code, out, err) = w.hexa(&["--hit", "t9"]);
    assert_ne!(code, 0, "an unknown token fails: {out}{err}");
    let all = format!("{out}{err}");
    assert!(all.contains("t9") && all.contains("no send carried"), "it says no send carried t9: {all}");
    assert!(w.service.seen().is_empty(), "it calls no outside service");
    assert!(w.endpoint.seen().is_empty(), "it sends nothing");

    // Control: a known token is found.
    let (code, _, _) = w.hexa(&["e1", "--send"]);
    assert_eq!(code, 0);
    let token = w.records()[0]["token"].as_str().unwrap().to_string();
    let (code, out, err) = w.hexa(&["--hit", &token]);
    assert_eq!(code, 0, "{out}{err}");
}

// ================================================================= §6 ====

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The source of a file without its `#[cfg(test)]` module.
fn non_test(src: &str) -> &str {
    src.find("#[cfg(test)]").map_or(src, |i| &src[..i])
}

/// S10: nothing else sends a canary.
#[test]
fn s10_nothing_else_sends_a_canary() {
    let ws = workspace();
    let mut files = Vec::new();
    for c in ["hexa-cli/src", "hexa-exec/src", "hexa-infer/src"] {
        rust_files(&ws.join(c), &mut files);
    }
    let mut callers = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&ws).unwrap().to_string_lossy().into_owned();
        if rel.starts_with("hexa-infer/src/") {
            continue; // the module and its composition root
        }
        let src = std::fs::read_to_string(f).unwrap();
        if non_test(&src).contains("canary_send") || non_test(&src).contains("send_canary") {
            callers.push(rel);
        }
    }
    assert_eq!(
        callers,
        vec!["hexa-cli/src/commands/inference.rs".to_string()],
        "the canary verb is the only caller of the canary send"
    );

    // No hook, CI step or supervisor runs the verb.
    let mut runners = Vec::new();
    let mut scan = Vec::new();
    for d in [".github", "hexa-cli/assets", ".claude", "scripts"] {
        let mut stack = vec![ws.join(d)];
        while let Some(p) = stack.pop() {
            if let Ok(rd) = std::fs::read_dir(&p) {
                stack.extend(rd.flatten().map(|e| e.path()));
            } else if p.is_file() && p.extension().is_none_or(|x| x != "md") {
                scan.push(p);
            }
        }
    }
    for f in scan {
        if std::fs::read_to_string(&f).is_ok_and(|s| s.contains("inference canary")) {
            runners.push(f.strip_prefix(&ws).unwrap().to_string_lossy().into_owned());
        }
    }
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap_or_default();
        let rel = f.strip_prefix(&ws).unwrap().to_string_lossy().into_owned();
        if rel != "hexa-cli/src/commands/inference.rs" && non_test(&src).contains("\"canary\", \"--send\"") {
            runners.push(rel);
        }
    }
    assert!(runners.is_empty(), "something else runs the canary: {runners:?}");
}

/// S11: the send and the record live in hexa-infer.
#[test]
fn s11_the_send_and_the_record_live_in_hexa_infer() {
    let ws = workspace();
    let mut files = Vec::new();
    rust_files(&ws.join("hexa-infer/src"), &mut files);
    let defines = |needle: &str| {
        files
            .iter()
            .filter(|f| std::fs::read_to_string(f).is_ok_and(|s| non_test(&s).contains(needle)))
            .map(|f| f.strip_prefix(&ws).unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    let send = defines("pub async fn send_canary(");
    assert_eq!(send.len(), 1, "one canary send, in hexa-infer: {send:?}");
    assert!(send[0].starts_with("hexa-infer/src/"), "{send:?}");
    assert!(!defines("canaries.jsonl").is_empty(), "the record is written by hexa-infer");

    // The verb calls it, and writes no record itself.
    let verb = std::fs::read_to_string(ws.join("hexa-cli/src/commands/inference.rs")).unwrap();
    assert!(verb.contains("hexa_infer::canary_send"), "the canary verb calls hexa-infer's send");
    assert!(!verb.contains("canaries.jsonl"), "the verb does not write the record itself");
    let mut cli = Vec::new();
    rust_files(&ws.join("hexa-cli/src"), &mut cli);
    for f in cli {
        let s = std::fs::read_to_string(&f).unwrap();
        assert!(!non_test(&s).contains("pub async fn send_canary"), "no send outside hexa-infer: {f:?}");
    }

    // And it works end to end through the verb.
    let w = World::new(template(), false);
    let (code, out, err) = w.hexa(&["e1", "--send"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(w.prompts().len(), 1);
}
