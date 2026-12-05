//! `hexa panel`: the panel's HTML view, served on localhost (ADR-2612051106).
//!
//! `serve` binds 127.0.0.1 on a free port and serves one embedded page, its
//! `PanelState` as JSON, a server-sent-events stream of new states, and
//! `POST /act`, which takes one action from an allow-list. `open` starts it
//! when it is not running and opens the URL. It is opt-in: no other verb
//! starts it or needs it, and it exits after 30 minutes with no page connected.
//!
//! HTTP/1.1 is written by hand on tokio's `TcpListener`: one request per
//! connection, no dependency. Every request must carry the token and the
//! page's own `Origin`; the one exception is the browser's first `GET /`,
//! which sends no `Origin`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{bail, Context};
use clap::Subcommand;
use hexa_core::ports::panel::{
    accept_target, allow_list_text, blocked_reason, build_state, is_adr_id, read_only_argv, Action,
    Activity, PanelClock, PanelFacts, PanelSource, PanelState, DEFAULT_RATIONALE, NO_PERSON,
    SOURCE_ASKS, SOURCE_BOARD, SOURCE_FINISH, SOURCE_RELEASE, SOURCE_SPECS, SOURCE_STATUS,
    SOURCE_SUPERVISOR,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, watch};

#[derive(Subcommand, Debug)]
pub enum PanelAction {
    /// Serve the page on 127.0.0.1 and print its URL; exits after 30 minutes with no page connected
    Serve {
        /// The port to bind on 127.0.0.1 (default: a free one)
        #[arg(long)]
        port: Option<u16>,
    },
    /// Start the server when it is not running, and open the page ($BROWSER, else `rex open`, else print the URL)
    Open {
        /// The port a server started here binds (default: a free one)
        #[arg(long)]
        port: Option<u16>,
    },
}

/// The only address the server listens on (decision 5).
const LOOPBACK: &str = "127.0.0.1";

// ── what a server is made of ─────────────────────────────────────────────────

/// What a server is made of: where it reads, what time it is, how often it looks.
pub struct PanelDeps {
    pub project: PathBuf,
    pub source: Arc<dyn PanelSource>,
    pub clock: Arc<dyn PanelClock>,
    /// The hexa binary an action runs.
    pub hexa: PathBuf,
    /// How often a connected page is sent a new state with nothing changed.
    pub refresh: Duration,
    /// How often the server looks for a change, and at the clock.
    pub poll: Duration,
    /// How long the server stays up with no page connected, by the clock.
    pub idle_ms: u64,
    /// The port to bind on 127.0.0.1; 0 takes a free one.
    pub port: u16,
    /// Where the running server is put on record, for `open` and a second `serve`.
    pub record: Option<PathBuf>,
}

impl PanelDeps {
    pub fn new(project: PathBuf, source: Arc<dyn PanelSource>, clock: Arc<dyn PanelClock>) -> Self {
        PanelDeps {
            project,
            source,
            clock,
            hexa: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("hexa")),
            refresh: Duration::from_secs(10),
            poll: Duration::from_millis(500),
            idle_ms: 30 * 60 * 1000,
            port: 0,
            record: None,
        }
    }
}

/// A server that is up.
pub struct PanelHandle {
    pub url: String,
    pub port: u16,
    pub token: String,
    stop: watch::Sender<bool>,
    done: tokio::task::JoinHandle<anyhow::Result<()>>,
}

impl PanelHandle {
    /// Ask the server to stop.
    pub fn stop(&self) {
        let _ = self.stop.send(true);
    }

    /// Resolves when the server has exited and its port is free.
    pub async fn wait(self) -> anyhow::Result<()> {
        self.done.await.context("the panel server's task")?
    }
}

struct Pushing {
    /// What `.hexa/` and `docs/` looked like at the last push; `None` while no page is connected.
    seen: Option<u64>,
    last: Instant,
}

struct Server {
    deps: PanelDeps,
    token: String,
    /// Pages holding an event stream.
    pages: AtomicUsize,
    states: broadcast::Sender<Arc<String>>,
    stop: watch::Sender<bool>,
    activity: Mutex<Vec<Activity>>,
    /// One action at a time.
    acting: tokio::sync::Mutex<()>,
    reading: AtomicBool,
    pushing: Mutex<Pushing>,
    last_page_ms: Mutex<u64>,
}

/// Bind 127.0.0.1 and serve the page.
pub async fn start(deps: PanelDeps) -> anyhow::Result<PanelHandle> {
    let listener = TcpListener::bind((LOOPBACK, deps.port))
        .await
        .with_context(|| format!("cannot bind {LOOPBACK}:{}", deps.port))?;
    let port = listener.local_addr()?.port();
    let token = new_token();
    let url = format!("http://{LOOPBACK}:{port}/?t={token}");
    let (stop, _) = watch::channel(false);
    let (states, _) = broadcast::channel(8);
    let now = deps.clock.now_ms();
    let server = Arc::new(Server {
        deps,
        token: token.clone(),
        pages: AtomicUsize::new(0),
        states,
        stop: stop.clone(),
        activity: Mutex::new(Vec::new()),
        acting: tokio::sync::Mutex::new(()),
        reading: AtomicBool::new(false),
        pushing: Mutex::new(Pushing {
            seen: None,
            last: Instant::now(),
        }),
        last_page_ms: Mutex::new(now),
    });
    if let Some(record) = &server.deps.record {
        write_record(
            record,
            &json!({"url": url, "port": port, "pid": std::process::id(), "project": server.deps.project, "started": chrono::Utc::now().to_rfc3339()}),
        )?;
    }
    let done = tokio::spawn(serve_loop(listener, server));
    Ok(PanelHandle {
        url,
        port,
        token,
        stop,
        done,
    })
}

async fn serve_loop(listener: TcpListener, server: Arc<Server>) -> anyhow::Result<()> {
    let mut stop = server.stop.subscribe();
    let mut tick = tokio::time::interval(server.deps.poll);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            conn = listener.accept() => {
                if let Ok((stream, _)) = conn {
                    let server = server.clone();
                    tokio::spawn(async move {
                        let _ = handle(stream, server).await;
                    });
                }
            }
            _ = tick.tick() => on_tick(&server),
        }
    }
    drop(listener);
    if let Some(record) = &server.deps.record {
        remove_own_record(record);
    }
    Ok(())
}

/// The idle exit (decision 1) and the refresh (decision 3). With no page
/// connected nothing is read and nothing is pushed.
fn on_tick(server: &Arc<Server>) {
    let now = server.deps.clock.now_ms();
    if server.pages.load(Ordering::SeqCst) == 0 {
        server.pushing.lock().unwrap().seen = None;
        let last = *server.last_page_ms.lock().unwrap();
        if now.saturating_sub(last) >= server.deps.idle_ms {
            let _ = server.stop.send(true);
        }
        return;
    }
    *server.last_page_ms.lock().unwrap() = now;
    if server.reading.swap(true, Ordering::SeqCst) {
        return;
    }
    let server = server.clone();
    tokio::spawn(async move {
        let project = server.deps.project.clone();
        let now_seen = tokio::task::spawn_blocking(move || fingerprint(&project))
            .await
            .unwrap_or(0);
        let min_gap = (server.deps.refresh / 2).min(Duration::from_millis(1500));
        let due = {
            let mut p = server.pushing.lock().unwrap();
            match p.seen {
                // A page has just connected: it was sent the state as it connected.
                None => {
                    p.seen = Some(now_seen);
                    p.last = Instant::now();
                    false
                }
                Some(seen) => {
                    (seen != now_seen && p.last.elapsed() >= min_gap)
                        || p.last.elapsed() >= server.deps.refresh
                }
            }
        };
        if due && server.pages.load(Ordering::SeqCst) > 0 {
            push(&server).await;
        }
        server.reading.store(false, Ordering::SeqCst);
    });
}

/// Read the sources and send the state to every connected page.
async fn push(server: &Arc<Server>) -> Arc<PanelState> {
    let (_, state) = read_state(server).await;
    let project = server.deps.project.clone();
    // After the read: what the read itself wrote under .hexa/ is not a change.
    let seen = tokio::task::spawn_blocking(move || fingerprint(&project))
        .await
        .unwrap_or(0);
    {
        let mut p = server.pushing.lock().unwrap();
        if p.seen.is_some() {
            p.seen = Some(seen);
        }
        p.last = Instant::now();
    }
    let _ = server.states.send(Arc::new(
        serde_json::to_string(&*state).unwrap_or_else(|_| "{}".to_string()),
    ));
    state
}

async fn read_state(server: &Arc<Server>) -> (Arc<PanelFacts>, Arc<PanelState>) {
    let source = server.deps.source.clone();
    let activity = server.activity.lock().unwrap().clone();
    tokio::task::spawn_blocking(move || {
        let mut facts = source.read();
        facts.activity = activity;
        let state = build_state(&facts);
        (Arc::new(facts), Arc::new(state))
    })
    .await
    .unwrap_or_else(|_| {
        let facts = PanelFacts::default();
        let state = build_state(&facts);
        (Arc::new(facts), Arc::new(state))
    })
}

/// What `.hexa/` and `docs/` look like: every file's size and time, as one number.
fn fingerprint(project: &Path) -> u64 {
    fn walk(dir: &Path, depth: u32, h: &mut DefaultHasher) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let Ok(meta) = e.metadata() else { continue };
            e.file_name().hash(h);
            if meta.is_dir() {
                if depth < 8 {
                    walk(&e.path(), depth + 1, h);
                }
            } else {
                meta.len().hash(h);
                meta.modified().ok().hash(h);
            }
        }
    }
    let mut h = DefaultHasher::new();
    walk(&project.join(".hexa"), 0, &mut h);
    walk(&project.join("docs"), 0, &mut h);
    h.finish()
}

fn new_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

// ── HTTP, by hand ────────────────────────────────────────────────────────────

struct Request {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn token(&self) -> Option<&str> {
        self.query
            .split('&')
            .find_map(|kv| kv.strip_prefix("t="))
            .or_else(|| self.header("x-hexa-token"))
    }
}

const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 64 * 1024;

async fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if buf.len() > MAX_HEAD {
            return None;
        }
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target) = (first.next()?.to_string(), first.next()?.to_string());
    let (path, query) = target
        .split_once('?')
        .map(|(p, q)| (p.to_string(), q.to_string()))
        .unwrap_or((target.clone(), String::new()));
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string()))
        .collect();
    let length = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    if length > MAX_BODY {
        return None;
    }
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < length {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(length);
    Some(Request {
        method,
        path,
        query,
        headers,
        body,
    })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        422 => "Unprocessable Entity",
        _ => "Error",
    }
}

async fn respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    extra: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n{extra}Connection: close\r\n\r\n",
        reason(status),
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.shutdown().await
}

async fn respond_json(stream: &mut TcpStream, status: u16, body: &Value) -> std::io::Result<()> {
    respond(
        stream,
        status,
        "application/json; charset=utf-8",
        "",
        body.to_string().as_bytes(),
    )
    .await
}

fn refusal(text: impl Into<String>) -> Value {
    json!({"ok": false, "text": text.into()})
}

/// `host[:port]` names this machine's loopback.
fn is_loopback_host(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host),
    };
    matches!(name, "127.0.0.1" | "localhost" | "::1")
}

fn same(a: &str, b: &str) -> bool {
    // Every byte is compared, whatever differs.
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// The token, and the page's own Origin (decision 5). The Origin is the
/// page's own when it is `http://` and the very host the request was sent to,
/// and that host is loopback. Only the first `GET /` may come without one.
fn allowed(server: &Server, req: &Request) -> bool {
    if !req.token().is_some_and(|t| same(t, &server.token)) {
        return false;
    }
    let Some(host) = req.header("host").filter(|h| is_loopback_host(h)) else {
        return false;
    };
    match req.header("origin") {
        Some(origin) => origin.strip_prefix("http://").is_some_and(|o| o == host),
        None => req.method == "GET" && req.path == "/",
    }
}

async fn handle(mut stream: TcpStream, server: Arc<Server>) -> std::io::Result<()> {
    let Ok(Some(req)) =
        tokio::time::timeout(Duration::from_secs(10), read_request(&mut stream)).await
    else {
        return respond_json(
            &mut stream,
            400,
            &refusal("not an HTTP request this server reads"),
        )
        .await;
    };
    if !allowed(&server, &req) {
        return respond_json(
            &mut stream,
            403,
            &refusal("forbidden: every request carries the token and the page's own Origin"),
        )
        .await;
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") => {
            let page = page();
            respond(
                &mut stream,
                200,
                "text/html; charset=utf-8",
                &page.headers,
                page.html.as_bytes(),
            )
            .await
        }
        ("GET" | "POST", "/state") => {
            let (_, state) = read_state(&server).await;
            respond(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                "",
                serde_json::to_string(&*state)
                    .unwrap_or_default()
                    .as_bytes(),
            )
            .await
        }
        ("GET" | "POST", "/events") => events(stream, server).await,
        ("POST", "/act") => {
            let (status, body) = act(&server, &req.body).await;
            respond_json(&mut stream, status, &body).await
        }
        (_, "/" | "/state" | "/events" | "/act") => {
            respond_json(
                &mut stream,
                405,
                &refusal("that method is not served on this route"),
            )
            .await
        }
        _ => respond_json(&mut stream, 404, &refusal("no such route")).await,
    }
}

/// One page's event stream: the state now, then every state pushed, until the
/// page goes away or the server stops.
async fn events(mut stream: TcpStream, server: Arc<Server>) -> std::io::Result<()> {
    struct Connected<'a>(&'a AtomicUsize);
    impl Drop for Connected<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let mut pushed = server.states.subscribe();
    let mut stop = server.stop.subscribe();
    server.pages.fetch_add(1, Ordering::SeqCst);
    let _connected = Connected(&server.pages);
    stream
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nX-Accel-Buffering: no\r\nConnection: close\r\n\r\n")
        .await?;
    let (_, first) = read_state(&server).await;
    stream
        .write_all(event(&serde_json::to_string(&*first).unwrap_or_default()).as_bytes())
        .await?;
    let (mut rd, mut wr) = stream.split();
    let mut keep_alive = tokio::time::interval(Duration::from_secs(15));
    keep_alive.tick().await;
    let mut sink = [0u8; 256];
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            got = rd.read(&mut sink) => match got {
                Ok(0) | Err(_) => break, // the page has gone
                Ok(_) => {}
            },
            state = pushed.recv() => match state {
                Ok(json) => wr.write_all(event(&json).as_bytes()).await?,
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => break,
            },
            _ = keep_alive.tick() => wr.write_all(b": keep-alive\n\n").await?,
        }
    }
    Ok(())
}

fn event(json: &str) -> String {
    format!("event: state\ndata: {json}\n\n")
}

// ── the page ─────────────────────────────────────────────────────────────────

struct Page {
    html: String,
    /// The policy that lets the page run its own inline script and style, and nothing else.
    headers: String,
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        out.push(ABC[(n >> 18) as usize & 63] as char);
        out.push(ABC[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            ABC[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            ABC[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

fn inline<'a>(html: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let start = html.find(&open)? + open.len();
    let end = html[start..].find(&format!("</{tag}>"))? + start;
    Some(&html[start..end])
}

/// The one embedded asset, and the headers it is served with.
fn page() -> &'static Page {
    static PAGE: OnceLock<Page> = OnceLock::new();
    PAGE.get_or_init(|| {
        let html = crate::assets::Assets::get_str("panel-web/index.html").unwrap_or_else(|| "<!doctype html><title>hexa</title><p>The panel page is missing from this build.</p>".to_string());
        let hash = |tag: &str| inline(&html, tag).map(|body| format!("'sha256-{}'", base64(&Sha256::digest(body.as_bytes())))).unwrap_or_else(|| "'none'".to_string());
        let headers = format!(
            "Content-Security-Policy: default-src 'none'; script-src {}; style-src {}; connect-src 'self'; img-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\nX-Frame-Options: DENY\r\n",
            hash("script"),
            hash("style")
        );
        Page { html, headers }
    })
}

// ── POST /act ────────────────────────────────────────────────────────────────

struct Ran {
    ok: bool,
    out: String,
}

/// Run `program args` in `dir`, by no shell, and wait at most `limit`.
fn run_in(dir: &Path, program: &Path, args: &[String], limit: Duration) -> Ran {
    let child = Command::new(program)
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            return Ran {
                ok: false,
                out: format!("could not run {}: {e}", program.display()),
            }
        }
    };
    let pipes = (child.stdout.take(), child.stderr.take());
    let reader = std::thread::spawn(move || {
        use std::io::Read as _;
        let (mut out, mut err) = (String::new(), String::new());
        let t = pipes.1.map(|mut e| {
            std::thread::spawn(move || {
                let mut s = String::new();
                let _ = e.read_to_string(&mut s);
                s
            })
        });
        if let Some(mut o) = pipes.0 {
            let _ = o.read_to_string(&mut out);
        }
        if let Some(t) = t {
            err = t.join().unwrap_or_default();
        }
        (out, err)
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if started.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => break None,
        }
    };
    let (out, err) = reader.join().unwrap_or_default();
    match status {
        Some(s) => Ran {
            ok: s.success(),
            out: format!("{out}{err}"),
        },
        None => Ran {
            ok: false,
            out: format!(
                "{out}{err}\nit did not finish within {}s and was stopped",
                limit.as_secs()
            ),
        },
    }
}

fn plain(text: &str) -> String {
    // Colour codes are for a terminal.
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            for d in chars.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The line of a failed run that says why: hexa's own message, else its last line.
fn why_refused(out: &str) -> String {
    let text = plain(out);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let from_json = lines
        .iter()
        .rev()
        .find_map(|l| serde_json::from_str::<Value>(l).ok())
        .and_then(|j| {
            let msg = j.get("message").and_then(Value::as_str)?.to_string();
            Some(match j.get("hint").and_then(Value::as_str) {
                Some(h) => format!("{msg}. {h}"),
                None => msg,
            })
        });
    let said = from_json
        .or_else(|| {
            lines
                .iter()
                .find(|l| l.starts_with("Error:") || l.starts_with("error:") || l.starts_with('✗'))
                .map(|l| l.to_string())
        })
        .or_else(|| lines.last().map(|l| l.to_string()));
    let said = said.unwrap_or_else(|| "the command failed and said nothing".to_string());
    said.trim_start_matches("Error:")
        .trim_start_matches("error:")
        .trim_start_matches('✗')
        .trim()
        .chars()
        .take(600)
        .collect()
}

fn tail(out: &str, lines: usize) -> String {
    let text = plain(out);
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..]
        .join("\n")
        .trim()
        .to_string()
}

/// Commit one decision record by itself, as hexa wants an acceptance committed.
fn commit_record(dir: &Path, path: &str, message: &str) -> Option<String> {
    let git = |args: &[&str]| {
        run_in(
            dir,
            Path::new("git"),
            &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
            Duration::from_secs(30),
        )
    };
    let add = git(&["add", "--", path]);
    if !add.ok {
        return Some(why_refused(&add.out));
    }
    let commit = git(&["commit", "-q", "-m", message, "--", path]);
    (!commit.ok).then(|| why_refused(&commit.out))
}

fn adr_file(dir: &Path, id: &str) -> Option<String> {
    let rd = std::fs::read_dir(dir.join("docs/adrs")).ok()?;
    rd.flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .find(|n| {
            n.ends_with(".md") && (n.starts_with(&format!("{id}-")) || n == &format!("{id}.md"))
        })
        .map(|n| format!("docs/adrs/{n}"))
}

/// Whether an acceptance still waits, by what hexa says: a spec no one has
/// accepted (or that changed since), an ADR still proposed.
fn still_waits(facts: &PanelFacts, kind: &str, id: &str) -> bool {
    if kind == "spec" {
        let rows = facts.specs.as_ref().ok().and_then(Value::as_array);
        rows.is_some_and(|r| {
            r.iter().any(|x| {
                x["adr"] == id && matches!(x["acceptance"].as_str(), Some("none" | "stale"))
            })
        })
    } else {
        let adrs = facts.board.as_ref().ok().and_then(|b| b["adrs"].as_array());
        adrs.is_some_and(|a| a.iter().any(|x| x["id"] == id && x["state"] == "proposed"))
    }
}

/// Accept a spec or an ADR as `who`, and commit the record alone.
fn accept(dir: &Path, hexa: &Path, kind: &str, id: &str, who: &str) -> Ran {
    let args: Vec<String> = if kind == "spec" {
        ["spec", "accept", id, "--by", who]
            .iter()
            .map(|s| s.to_string())
            .collect()
    } else {
        [
            "adr",
            "accept",
            id,
            "--rationale",
            DEFAULT_RATIONALE,
            "--by",
            who,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    };
    let ran = run_in(dir, hexa, &args, Duration::from_secs(120));
    if !ran.ok {
        return Ran {
            ok: false,
            out: format!("hexa refused: {}", why_refused(&ran.out)),
        };
    }
    let path = if kind == "spec" {
        Some(format!("docs/specs/{id}.json"))
    } else {
        adr_file(dir, id)
    };
    let committed = match path {
        Some(p) => commit_record(dir, &p, &format!("{kind}: {id} accepted by {who}")),
        None => Some("its file was not found under docs/adrs".to_string()),
    };
    let what = if kind == "spec" {
        format!("Spec for {id}")
    } else {
        id.to_string()
    };
    Ran {
        ok: true,
        out: match committed {
            None => format!("{what} accepted by {who}, and committed"),
            Some(why) => format!("{what} accepted by {who}; not committed: {why}"),
        },
    }
}

/// Carry out one allowed action. Blocking: it runs hexa.
fn carry_out(
    dir: &Path,
    hexa: &Path,
    action: &Action,
    facts: &PanelFacts,
    state: &PanelState,
) -> Ran {
    let hexa_run = |args: &[&str], limit: u64| {
        run_in(
            dir,
            hexa,
            &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
            Duration::from_secs(limit),
        )
    };
    let refused = |ran: Ran| Ran {
        ok: false,
        out: format!("hexa refused: {}", why_refused(&ran.out)),
    };
    let who = facts.person.clone().unwrap_or_default();
    match action {
        Action::AcceptSpec { adr } => accept(dir, hexa, "spec", adr, &who),
        Action::AcceptAdr { adr } => accept(dir, hexa, "adr", adr, &who),
        Action::Answer { ask, option } => {
            let needs = state.needs.value.as_deref().unwrap_or(&[]);
            let need = needs
                .iter()
                .find(|n| n.ask.as_deref() == Some(ask.as_str()));
            let command = need
                .and_then(|n| n.buttons.iter().find(|b| &b.label == option))
                .and_then(|b| b.command.clone())
                .unwrap_or_default();
            let mut said = Vec::new();
            // An acceptance is the person's alone: it is recorded here, as the
            // person, before the ask is answered. An answer that says to open
            // or read it is only an answer.
            let opens = ["open", "read", "show", "review"]
                .iter()
                .any(|w| option.trim().to_lowercase().starts_with(w));
            if let Some(t) = accept_target(&command)
                .filter(|t| !opens && is_adr_id(&t.id) && still_waits(facts, &t.kind, &t.id))
            {
                if who.is_empty() {
                    return Ran {
                        ok: false,
                        out: NO_PERSON.to_string(),
                    };
                }
                let accepted = accept(dir, hexa, &t.kind, &t.id, &who);
                if !accepted.ok {
                    return accepted;
                }
                said.push(accepted.out);
            }
            let mut args = vec!["ask", "answer", ask.as_str(), option.as_str()];
            if !who.is_empty() {
                args.extend(["--by", who.as_str()]);
            }
            let ran = hexa_run(&args, 30);
            if !ran.ok {
                return refused(ran);
            }
            let question = need.map(|n| n.title.clone()).unwrap_or_default();
            said.push(format!("answered \"{option}\": {question}"));
            Ran {
                ok: true,
                out: said.join(". "),
            }
        }
        Action::TaskDone { n } => {
            let n = n.to_string();
            let ran = hexa_run(&["loop", "task", "done", &n], 60);
            if ran.ok {
                Ran {
                    ok: true,
                    out: format!("step {n} is done"),
                }
            } else {
                refused(ran)
            }
        }
        Action::StageDone => {
            // It runs the gate: as long as the gate takes.
            let ran = hexa_run(&["loop", "stage", "done"], 60 * 60);
            if ran.ok {
                Ran {
                    ok: true,
                    out: tail(&ran.out, 6),
                }
            } else {
                refused(ran)
            }
        }
        Action::Read { command } => match read_only_argv(command) {
            Ok(argv) => {
                let ran = run_in(dir, hexa, &argv, Duration::from_secs(300));
                Ran {
                    ok: ran.ok,
                    out: tail(&ran.out, 200),
                }
            }
            Err(why) => Ran {
                ok: false,
                out: why,
            },
        },
    }
}

/// One action from the allow-list (decision 4). 400: not on the list. 409: on
/// the list, and a rule refuses it now. 422: hexa ran it and refused.
async fn act(server: &Arc<Server>, body: &[u8]) -> (u16, Value) {
    let not_allowed = |what: &str| (400, refusal(format!("{what}: {}", allow_list_text())));
    let Ok(asked) = serde_json::from_slice::<Value>(body) else {
        return not_allowed("the request is not a JSON action");
    };
    let Ok(action) = serde_json::from_value::<Action>(asked.clone()) else {
        return not_allowed(&format!(
            "`{}` is not an action of this page",
            asked
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("(no action)")
        ));
    };
    let _one = server.acting.lock().await;
    let (facts, state) = read_state(server).await;
    // A placeholder is refused before anything else is asked of the command.
    if let Some(why) = blocked_reason(&action, &state) {
        return (409, refusal(why));
    }
    match &action {
        Action::Read { command } => {
            if let Err(why) = read_only_argv(command) {
                return not_allowed(&why);
            }
        }
        Action::AcceptSpec { adr } | Action::AcceptAdr { adr } => {
            let kind = if matches!(action, Action::AcceptSpec { .. }) {
                "spec"
            } else {
                "adr"
            };
            if !is_adr_id(adr) {
                return not_allowed(&format!("`{adr}` is not an ADR id"));
            }
            if !still_waits(&facts, kind, adr) {
                return (
                    409,
                    refusal(format!("{adr} has no {kind} waiting to be accepted here")),
                );
            }
        }
        _ => {}
    }
    let (dir, hexa) = (server.deps.project.clone(), server.deps.hexa.clone());
    let (a, f, s) = (action.clone(), facts.clone(), state.clone());
    let ran = tokio::task::spawn_blocking(move || carry_out(&dir, &hexa, &a, &f, &s))
        .await
        .unwrap_or_else(|_| Ran {
            ok: false,
            out: "the action could not be run".to_string(),
        });
    if !matches!(action, Action::Read { .. }) {
        let mut activity = server.activity.lock().unwrap();
        activity.insert(
            0,
            Activity {
                at: chrono::Utc::now().to_rfc3339(),
                text: ran.out.clone(),
                ok: ran.ok,
            },
        );
        activity.truncate(20);
    }
    let state = push(server).await;
    (
        if ran.ok { 200 } else { 422 },
        json!({"ok": ran.ok, "text": ran.out, "state": &*state}),
    )
}

// ── the real source and clock ────────────────────────────────────────────────

/// hexa's JSON, from hexa: each verb run by the same binary, in the project.
struct HexaVerbs {
    project: PathBuf,
    hexa: PathBuf,
}

impl HexaVerbs {
    /// One verb's JSON. A failure, or output that does not parse, is its `Err`.
    fn json(&self, command: &str) -> Result<Value, String> {
        let args: Vec<String> = command.split(' ').skip(1).map(str::to_string).collect();
        let child = Command::new(&self.hexa)
            .args(&args)
            .current_dir(&self.project)
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .output();
        let out = child.map_err(|e| format!("could not run it: {e}"))?;
        if !out.status.success() {
            let said = why_refused(&String::from_utf8_lossy(&out.stderr));
            return Err(format!(
                "it exited {}: {said}",
                out.status
                    .code()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "on a signal".to_string())
            ));
        }
        serde_json::from_slice(&out.stdout).map_err(|e| format!("its JSON does not parse: {e}"))
    }
}

impl PanelSource for HexaVerbs {
    fn read(&self) -> PanelFacts {
        let verbs = [
            SOURCE_STATUS,
            SOURCE_BOARD,
            SOURCE_RELEASE,
            SOURCE_ASKS,
            SOURCE_SUPERVISOR,
            SOURCE_FINISH,
            SOURCE_SPECS,
        ];
        let mut read: Vec<Result<Value, String>> = std::thread::scope(|s| {
            let threads: Vec<_> = verbs
                .iter()
                .map(|v| s.spawn(move || self.json(v)))
                .collect();
            threads
                .into_iter()
                .map(|t| {
                    t.join()
                        .unwrap_or_else(|_| Err("the read panicked".to_string()))
                })
                .collect()
        });
        let mut next = || read.remove(0);
        // The person who accepts: HEXA_PERSON, else git config hexa.person. Never
        // user.name, which names the checkout, not a person (ADR-2612011643 §4).
        let person = std::env::var("HEXA_PERSON")
            .ok()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .or_else(|| {
                let o = Command::new("git")
                    .args(["config", "hexa.person"])
                    .current_dir(&self.project)
                    .output()
                    .ok()?;
                Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .filter(|p| o.status.success() && !p.is_empty())
            });
        PanelFacts {
            status: next(),
            board: next(),
            release: next(),
            asks: next(),
            supervisor: next(),
            finish: next(),
            specs: next(),
            person,
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
            activity: Vec::new(),
        }
    }
}

struct WallClock(Instant);

impl PanelClock for WallClock {
    fn now_ms(&self) -> u64 {
        self.0.elapsed().as_millis() as u64
    }
}

// ── the record of a running server ───────────────────────────────────────────

fn project_root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let top = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(&cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
    let root = top.unwrap_or(cwd);
    std::fs::canonicalize(&root).unwrap_or(root)
}

fn hexa_home() -> PathBuf {
    std::env::var("HEXA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".hexa")
        })
}

/// Where the server of `project` is on record: `$HEXA_HOME/panel/<project>.json`.
/// Outside the project, so the token in it is never committed.
fn record_path(project: &Path) -> PathBuf {
    let mut h = DefaultHasher::new();
    project.hash(&mut h);
    let name = project
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let name: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(40)
        .collect();
    hexa_home()
        .join("panel")
        .join(format!("{name}-{:016x}.json", h.finish()))
}

fn write_record(path: &Path, record: &Value) -> anyhow::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(dir) = path.parent() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .with_context(|| format!("cannot create {}", dir.display()))?;
    }
    let _ = std::fs::remove_file(path);
    // The URL holds the token: the file is the owner's alone.
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("cannot write {}", path.display()))?;
    f.write_all(record.to_string().as_bytes())?;
    Ok(())
}

fn remove_own_record(path: &Path) {
    let ours = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .is_some_and(|r| r["pid"] == std::process::id());
    if ours {
        let _ = std::fs::remove_file(path);
    }
}

/// The URL of the server on record, when it is still there: its process
/// lives and its port answers.
fn running(record: &Path) -> Option<String> {
    let r: Value = serde_json::from_str(&std::fs::read_to_string(record).ok()?).ok()?;
    let (pid, port, url) = (
        r["pid"].as_i64()?,
        u16::try_from(r["port"].as_u64()?).ok()?,
        r["url"].as_str()?.to_string(),
    );
    // SAFETY: signal 0 sends nothing; it asks whether the process exists.
    let alive = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
    let answers = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(500),
    )
    .is_ok();
    (alive && answers).then_some(url)
}

// ── the verbs ────────────────────────────────────────────────────────────────

pub async fn run(action: PanelAction) -> anyhow::Result<()> {
    match action {
        PanelAction::Serve { port } => serve(port.unwrap_or(0)).await,
        PanelAction::Open { port } => {
            let url = tokio::task::spawn_blocking(move || open(port)).await??;
            println!("{url}");
            Ok(())
        }
    }
}

async fn serve(port: u16) -> anyhow::Result<()> {
    let project = project_root();
    let record = record_path(&project);
    if let Some(url) = running(&record) {
        bail!("the panel server is already running for this project: {url}\n  open it: hexa panel open");
    }
    let hexa = std::env::current_exe().context("the path of this binary")?;
    let source = Arc::new(HexaVerbs {
        project: project.clone(),
        hexa: hexa.clone(),
    });
    let mut deps = PanelDeps::new(project, source, Arc::new(WallClock(Instant::now())));
    deps.hexa = hexa;
    deps.port = port;
    deps.record = Some(record);
    let handle = start(deps).await?;
    println!("⬡ hexa panel: {}", handle.url);
    println!("  on 127.0.0.1 only; it exits after 30 minutes with no page connected (Ctrl-C stops it now)");
    std::io::stdout().flush().ok();
    let stop = handle.stop.clone();
    tokio::spawn(async move {
        let mut term =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async { match term.as_mut() { Some(t) => { t.recv().await; } None => std::future::pending().await } } => {}
        }
        let _ = stop.send(true);
    });
    handle.wait().await
}

/// The URL of this project's server, started here when none runs, opened in a browser.
fn open(port: Option<u16>) -> anyhow::Result<String> {
    let project = project_root();
    let record = record_path(&project);
    let url = match running(&record) {
        Some(url) => url,
        None => start_detached(&project, &record, port)?,
    };
    match browser(&url) {
        Some(how) => eprintln!("⬡ hexa panel: opened with {how}"),
        None => eprintln!("⬡ hexa panel: no $BROWSER and no rex here; open this URL yourself"),
    }
    Ok(url)
}

/// Start `hexa panel serve` on its own, and wait until it is on record.
fn start_detached(project: &Path, record: &Path, port: Option<u16>) -> anyhow::Result<String> {
    use std::os::unix::process::CommandExt;
    let log = record.with_extension("log");
    if let Some(dir) = log.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let out =
        std::fs::File::create(&log).with_context(|| format!("cannot write {}", log.display()))?;
    let mut cmd = Command::new(std::env::current_exe().context("the path of this binary")?);
    cmd.args(["panel", "serve"]);
    if let Some(p) = port {
        cmd.args(["--port", &p.to_string()]);
    }
    cmd.current_dir(project)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out);
    // SAFETY: setsid only detaches the child from this terminal's session; it touches no memory.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn().context("cannot start hexa panel serve")?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(url) = running(record) {
            return Ok(url);
        }
        let said = || why_refused(&std::fs::read_to_string(&log).unwrap_or_default());
        if let Ok(Some(status)) = child.try_wait() {
            bail!("the panel server did not start ({status}): {}", said());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            bail!("the panel server did not come up within 20s: {}", said());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Open `url`: `$BROWSER`, else `rex open`. `None` when neither is there.
fn browser(url: &str) -> Option<String> {
    let launch = |program: &str, args: Vec<String>| -> bool {
        let Ok(mut child) = Command::new(program)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        // A launcher returns at once; a browser that stays in the foreground is left to run.
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(3) {
            if let Ok(Some(status)) = child.try_wait() {
                return status.success();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    };
    if let Some(b) = std::env::var("BROWSER")
        .ok()
        .filter(|b| !b.trim().is_empty())
    {
        let mut words = hexa_core::ports::panel::split_args(&b);
        let program = words.remove(0);
        words.push(url.to_string());
        if launch(&program, words) {
            return Some("$BROWSER".to_string());
        }
    }
    launch("rex", vec!["open".to_string(), url.to_string()]).then(|| "rex open".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_the_standard_alphabet_with_padding() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn only_a_loopback_host_is_this_machine() {
        for h in ["127.0.0.1:8080", "localhost:1", "127.0.0.1", "[::1]:9"] {
            assert!(is_loopback_host(h), "{h}");
        }
        for h in [
            "127.0.0.1.evil.example:80",
            "evil.example:8080",
            "example.com",
            "localhost.evil.example:1",
            "",
            "0.0.0.0:1",
        ] {
            assert!(!is_loopback_host(h), "{h}");
        }
    }

    #[test]
    fn hexas_own_message_is_the_reason_given() {
        assert_eq!(
            why_refused(
                "noise\n{\"ok\":false,\"message\":\"no person is named\",\"hint\":\"set it\"}\n"
            ),
            "no person is named. set it"
        );
        assert_eq!(why_refused("a\nError: step 2 is done\nb"), "step 2 is done");
        assert_eq!(why_refused("\u{1b}[31mlast line\u{1b}[0m\n"), "last line");
    }
}
