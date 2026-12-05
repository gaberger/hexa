//! `hexa supervise`: the one long-running process (ADR-2611290029).
//!
//! A pass reads where every ADR stands on the remote's default branch and on
//! the supervisor's own `supervise/<ADR>` branches, asks the domain
//! (`ports::supervisor::classify`) what each unfinished item is, and acts
//! within the guards: it runs `hexa do run` on its own branch, records what a
//! passing gate built, takes the six delegated steps, pushes its branch and
//! opens a pull request. Everything else it reports, once.
//!
//! `serve` runs passes until it is stopped, under systemd: it says READY,
//! pings the watchdog while a pass is alive and inside its deadline, wakes on
//! its interval, on a change at the remote, and on SIGUSR1, reloads its config
//! on SIGHUP, and stops between steps on SIGTERM. Nothing is cached between
//! passes but its own state file: every pass reads the record again.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Subcommand;
use colored::Colorize;
use hexa_core::ports::forge::{CheckRollup, PrDraft};
use hexa_core::ports::supervisor as sv;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

/// The identity the supervisor commits under, and by which it knows an ADR it wrote.
const SUPERVISOR_NAME: &str = "hexa-supervisor";
const SUPERVISOR_EMAIL: &str = "supervisor@hexa.local";
const UNIT_NAME: &str = "hexa-supervise.service";
/// The owner the supervisor's ledger tasks carry (`hexa agent register --owner`).
const SUPERVISOR_OWNER: &str = "supervisor";

#[derive(Subcommand, Debug)]
pub enum SuperviseAction {
    /// One pass: read every ADR, act on what the guards allow, report the rest
    Run {
        /// The checkout to supervise (repeatable); the current one when none is named
        #[arg(long = "project", value_name = "DIR")]
        projects: Vec<PathBuf>,
        #[arg(long)]
        json: bool,
        /// Read and classify; act on nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Run passes until stopped: the systemd service's command
    Serve {
        /// The checkout to supervise (repeatable); the current one when none is named
        #[arg(long = "project", value_name = "DIR")]
        projects: Vec<PathBuf>,
        /// Stop after this many passes (for a test; the service runs forever)
        #[arg(long)]
        max_passes: Option<u64>,
    },
    /// The last pass, what is parked, and the pull requests it holds
    Status {
        #[arg(long)]
        json: bool,
        /// Clear an item's failures so the next pass tries it again
        #[arg(long)]
        unpark: Option<String>,
    },
    /// Ask a running `serve` for a pass now (SIGUSR1)
    Wake,
    /// Write the systemd user unit; with --enable, start it
    Install {
        #[arg(long)]
        enable: bool,
        /// Print the unit and where it would go; write nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Stop and remove the systemd user unit
    Uninstall {
        #[arg(long)]
        dry_run: bool,
    },
}

// ── State ────────────────────────────────────────────────────────────────────

/// A branch the supervisor pushed, and its pull request.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Tracked {
    adr: String,
    /// The commit it last pushed: a merge is pinned to it.
    pushed: String,
    number: Option<u64>,
    url: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    history: sv::History,
    /// Branch → what it pushed there.
    branches: BTreeMap<String, Tracked>,
    /// ADRs whose pull request the person closed unmerged.
    #[serde(default)]
    declined: std::collections::BTreeSet<String>,
}

/// A failure a caller can act on: printed as one JSON object with `code`,
/// `message`, `hint`, `field` and `retryable`, like the ledger's errors.
#[derive(Debug)]
struct SvError {
    code: &'static str,
    message: String,
    hint: String,
    field: Option<&'static str>,
    retryable: bool,
    /// The process's exit status.
    exit: i32,
    /// An item for the person, when the failure has become theirs (§11).
    person: Option<sv::Item>,
}

impl std::fmt::Display for SvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for SvError {}

fn sv_error(
    code: &'static str,
    field: Option<&'static str>,
    retryable: bool,
    message: String,
    hint: &str,
) -> anyhow::Error {
    anyhow::Error::new(SvError {
        code,
        message,
        hint: hint.to_string(),
        field,
        retryable,
        exit: 1,
        person: None,
    })
}

/// Managed mode's settings, checked before anything runs (§10). The token is
/// never read here: only where it is, so each run can be handed it on a fd.
#[derive(Debug, Clone)]
struct ManagedRun {
    token_path: PathBuf,
    url: String,
    tiers: String,
    /// `HEXA_STATE_DIR` for each run: given, or under the supervisor's state.
    state_dir: Option<PathBuf>,
}

/// `Ok(None)` unless `HEXA_MANAGED=1`. A missing or malformed setting is an
/// error that exits 64, as managed mode does, and never carries the token.
fn managed_settings() -> anyhow::Result<Option<ManagedRun>> {
    if std::env::var("HEXA_MANAGED").as_deref() != Ok("1") {
        return Ok(None);
    }
    let bad = |field: &'static str, why: String| {
        anyhow::Error::new(SvError {
            code: "managed_settings",
            message: format!("managed mode: {field} {why}"),
            hint: "Set HEXA_MANAGED_URL and HEXA_MANAGED_TIERS in the unit's EnvironmentFile, and the token with LoadCredential=hexa-managed-token:<path>".into(),
            field: Some(field),
            retryable: false,
            exit: 64,
            person: None,
        })
    };
    let url = std::env::var("HEXA_MANAGED_URL").unwrap_or_default();
    let host = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .map(|r| r.split('/').next().unwrap_or(""))
        .unwrap_or("");
    if url.trim().is_empty() {
        return Err(bad("HEXA_MANAGED_URL", "is not set".into()));
    }
    if host.is_empty() || url.contains(char::is_whitespace) {
        return Err(bad(
            "HEXA_MANAGED_URL",
            "is not an http or https URL".into(),
        ));
    }
    let tiers = std::env::var("HEXA_MANAGED_TIERS").unwrap_or_default();
    if tiers.trim().is_empty() {
        return Err(bad("HEXA_MANAGED_TIERS", "is not set".into()));
    }
    let creds = std::env::var("CREDENTIALS_DIRECTORY").unwrap_or_default();
    let token_path = PathBuf::from(&creds).join("hexa-managed-token");
    if creds.is_empty() || !token_path.is_file() {
        return Err(bad(
            "CREDENTIALS_DIRECTORY",
            "holds no hexa-managed-token (LoadCredential=hexa-managed-token:<path>)".into(),
        ));
    }
    let state_dir = std::env::var("HEXA_STATE_DIR")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    Ok(Some(ManagedRun {
        token_path,
        url,
        tiers,
        state_dir,
    }))
}

struct Ctx {
    root: PathBuf,
    state_dir: PathBuf,
    managed: Option<ManagedRun>,
    exe: PathBuf,
    cfg: sv::Config,
    default_branch: String,
    /// The remote the default branch tracks (`branch.<default>.remote`), else
    /// `origin`; `None` with neither. Every fetch, push and remote ref the
    /// supervisor reads goes through it: a stale `origin` beside the tracked
    /// remote once had it judging every ADR against an old main.
    remote: Option<String>,
}

impl Ctx {
    /// The remote's name, `origin` when there is none (a ref that resolves to nothing).
    fn rn(&self) -> &str {
        self.remote.as_deref().unwrap_or("origin")
    }

    fn base(&self) -> String {
        if let Some(r) = &self.remote {
            format!("{r}/{}", self.default_branch)
        } else {
            self.default_branch.clone()
        }
    }
}

pub(crate) fn state_dir() -> PathBuf {
    if let Ok(d) = std::env::var("HEXA_SUPERVISE_STATE") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    // systemd's StateDirectory=: `$STATE_DIRECTORY`.
    if let Ok(d) = std::env::var("STATE_DIRECTORY") {
        if let Some(first) = d.split(':').next().filter(|s| !s.is_empty()) {
            return PathBuf::from(first);
        }
    }
    // Outside the service (a terminal, the pane), the folder systemd gave it:
    // `StateDirectory=hexa-supervise` is `$XDG_STATE_HOME/hexa-supervise` for a
    // user unit. Without this, status read an empty folder beside a running service.
    if std::env::var_os("HEXA_HOME").is_none() {
        let xdg = std::env::var("XDG_STATE_HOME")
            .ok()
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .map(|h| PathBuf::from(h).join(".local/state"))
            });
        if let Some(d) = xdg.map(|x| x.join("hexa-supervise")).filter(|d| d.is_dir()) {
            return d;
        }
    }
    let home = std::env::var("HEXA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".hexa")
        });
    home.join("supervise")
}

fn load_state(dir: &Path) -> anyhow::Result<State> {
    let p = dir.join("state.json");
    match std::fs::read_to_string(&p) {
        Ok(t) => serde_json::from_str(&t).map_err(|e| {
            anyhow::anyhow!(
                "{} does not parse: {e}; move it aside to start over",
                p.display()
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
        Err(e) => Err(e.into()),
    }
}

/// Written whole to a temp file and renamed: a kill mid-write leaves the old state.
fn save_state(dir: &Path, s: &State) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join("state.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(s)?)?;
    std::fs::rename(&tmp, dir.join("state.json"))?;
    Ok(())
}

fn append_wake(dir: &Path, v: &Value) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("wakes.jsonl"))?;
    writeln!(f, "{}", serde_json::to_string(v)?)?;
    Ok(())
}

/// One pass at a time, across processes: an exclusive flock, released when dropped or killed.
struct PassLock(#[allow(dead_code)] std::fs::File);

impl PassLock {
    fn try_take(dir: &Path) -> anyhow::Result<Option<PassLock>> {
        use std::os::unix::io::AsRawFd;
        std::fs::create_dir_all(dir)?;
        let f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("lock"))?;
        // SAFETY: flock on a descriptor this process owns; no memory is shared.
        let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        Ok((rc == 0).then_some(PassLock(f)))
    }
}

pub(crate) fn read_config(root: &Path) -> anyhow::Result<sv::Config> {
    let p = root.join(".hexa/project.json");
    let Ok(text) = std::fs::read_to_string(&p) else {
        return Ok(sv::Config::default());
    };
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| anyhow::anyhow!("{} does not parse: {e}", p.display()))?;
    match v.get("supervise") {
        None | Some(Value::Null) => Ok(sv::Config::default()),
        Some(s) => serde_json::from_value(s.clone())
            .map_err(|e| anyhow::anyhow!("{} → supervise: {e}", p.display())),
    }
}

// ── Processes ────────────────────────────────────────────────────────────────

struct Out {
    ok: bool,
    text: String,
}

/// Run `cmd` in `dir`, killing it after `deadline`. stdout and stderr together.
fn run_in(dir: &Path, cmd: &mut Command, deadline: Duration) -> Out {
    cmd.current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return Out {
                ok: false,
                text: format!("could not start: {e}"),
            }
        }
    };
    let mut so = child.stdout.take();
    let mut se = child.stderr.take();
    let t1 = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = so.as_mut() {
            let _ = std::io::Read::read_to_string(o, &mut s);
        }
        s
    });
    let t2 = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = se.as_mut() {
            let _ = std::io::Read::read_to_string(o, &mut s);
        }
        s
    });
    let start = Instant::now();
    let status = loop {
        HEARTBEAT.store(now_secs(), Ordering::Relaxed);
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => break None,
        }
    };
    let text = format!(
        "{}{}",
        t1.join().unwrap_or_default(),
        t2.join().unwrap_or_default()
    );
    match status {
        Some(s) => Out {
            ok: s.success(),
            text,
        },
        None => Out {
            ok: false,
            text: format!("{text}\nkilled after {}s", deadline.as_secs()),
        },
    }
}

fn git(dir: &Path, args: &[&str]) -> Out {
    run_in(
        dir,
        Command::new("git").args(args),
        Duration::from_secs(600),
    )
}

fn git_ok(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let o = git(dir, args);
    if o.ok {
        Ok(o.text.trim().to_string())
    } else {
        anyhow::bail!("git {}: {}", args.join(" "), o.text.trim())
    }
}

/// A `git commit` as the supervisor, so its own commits and files are known as its.
fn commit_as_supervisor(dir: &Path, msg: &str) -> anyhow::Result<()> {
    let name = format!("user.name={SUPERVISOR_NAME}");
    let email = format!("user.email={SUPERVISOR_EMAIL}");
    git_ok(dir, &["-c", &name, "-c", &email, "commit", "-q", "-m", msg])?;
    Ok(())
}

fn hexa(ctx: &Ctx, dir: &Path, args: &[&str], deadline: Duration) -> Out {
    let mut c = Command::new(&ctx.exe);
    c.args(args)
        .env("NO_COLOR", "1")
        .env("HEXA_SUPERVISED", "1")
        .env("HEXA_SPEND_SOURCE", "supervise");
    // Managed settings go only to a run that calls a model, and never as the token.
    for v in [
        "HEXA_MANAGED",
        "HEXA_MANAGED_URL",
        "HEXA_MANAGED_TIERS",
        "HEXA_MANAGED_TOKEN_FD",
        "HEXA_MANAGED_DEADLINE",
        "CREDENTIALS_DIRECTORY",
    ] {
        c.env_remove(v);
    }
    shared_target(ctx, &mut c);
    let calls_a_model = args.first() == Some(&"do") || args.first() == Some(&"build");
    let token = match (&ctx.managed, calls_a_model) {
        (Some(m), true) => match managed_child(ctx, m, &mut c, deadline) {
            Ok(f) => Some(f),
            Err(e) => {
                return Out {
                    ok: false,
                    text: format!("managed mode: {e}"),
                }
            }
        },
        _ => None,
    };
    let out = run_in(dir, &mut c, deadline);
    drop(token);
    out
}

/// Give a run managed mode's settings (§10): the token on an inherited file
/// descriptor named by `HEXA_MANAGED_TOKEN_FD`, its deadline and its state
/// directory. Returns the open token file, which must outlive the spawn.
fn managed_child(
    ctx: &Ctx,
    m: &ManagedRun,
    c: &mut Command,
    deadline: Duration,
) -> anyhow::Result<std::fs::File> {
    use std::os::unix::io::AsRawFd;
    use std::os::unix::process::CommandExt;
    let f = std::fs::File::open(&m.token_path).map_err(|e| {
        anyhow::anyhow!(
            "the credential hexa-managed-token cannot be opened: {}",
            e.kind()
        )
    })?;
    let fd = f.as_raw_fd();
    let state = m
        .state_dir
        .clone()
        .unwrap_or_else(|| ctx.state_dir.join("run-state"));
    std::fs::create_dir_all(&state)?;
    c.env("HEXA_MANAGED", "1")
        .env("HEXA_MANAGED_URL", &m.url)
        .env("HEXA_MANAGED_TIERS", &m.tiers)
        .env("HEXA_MANAGED_TOKEN_FD", fd.to_string())
        .env(
            "HEXA_MANAGED_DEADLINE",
            (now_secs() + deadline.as_secs()).to_string(),
        )
        .env("HEXA_STATE_DIR", &state);
    // SAFETY: fcntl(2) on a descriptor this process owns is async-signal-safe;
    // it only clears close-on-exec in the child, so the run inherits the token.
    unsafe {
        c.pre_exec(move || {
            if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(f)
}

/// One cargo target directory for every worktree the supervisor builds in,
/// unless the environment names one: a fresh worktree would rebuild from nothing.
fn shared_target(ctx: &Ctx, c: &mut Command) {
    if std::env::var_os("CARGO_TARGET_DIR").is_none() {
        c.env("CARGO_TARGET_DIR", ctx.state_dir.join("target"));
    }
}

static HEARTBEAT: AtomicU64 = AtomicU64::new(0);

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ── Worktrees ────────────────────────────────────────────────────────────────

/// A worktree of the project under the state directory, checked out at `rev`
/// (detached), clean. Created once, reused after.
fn worktree_at(ctx: &Ctx, name: &str, rev: &str) -> anyhow::Result<PathBuf> {
    let dir = ctx.state_dir.join("worktrees").join(name.replace('/', "-"));
    if !dir.join(".git").exists() {
        std::fs::create_dir_all(dir.parent().unwrap_or(&ctx.state_dir))?;
        let _ = git(&ctx.root, &["worktree", "prune"]);
        git_ok(
            &ctx.root,
            &[
                "worktree",
                "add",
                "-f",
                "--detach",
                &dir.to_string_lossy(),
                rev,
            ],
        )?;
    } else {
        git_ok(&dir, &["checkout", "-q", "-f", "--detach", rev])?;
        git_ok(&dir, &["reset", "-q", "--hard", rev])?;
        git_ok(&dir, &["clean", "-q", "-fd"])?;
    }
    Ok(dir)
}

/// The remote the default branch tracks: `branch.main.remote` (or `master`'s)
/// where it names a configured remote, else `origin` where that is configured.
fn tracked_remote(root: &Path) -> Option<String> {
    let configured = |r: &str| {
        !r.is_empty() && r != "." && git(root, &["config", "--get", &format!("remote.{r}.url")]).ok
    };
    for b in ["main", "master"] {
        let r = git(root, &["config", "--get", &format!("branch.{b}.remote")])
            .text
            .trim()
            .to_string();
        if configured(&r) {
            return Some(r);
        }
    }
    configured("origin").then(|| "origin".to_string())
}

fn remote_branch_exists(ctx: &Ctx, branch: &str) -> bool {
    ctx.remote.is_some()
        && git(
            &ctx.root,
            &[
                "rev-parse",
                "--verify",
                "-q",
                &format!("refs/remotes/{}/{branch}", ctx.rn()),
            ],
        )
        .ok
}

/// Commits on `origin/<branch>` that the default branch does not hold.
fn unlanded(ctx: &Ctx, branch: &str) -> bool {
    if !remote_branch_exists(ctx, branch) {
        return false;
    }
    git(
        &ctx.root,
        &[
            "rev-list",
            "--count",
            &format!("{}..{}/{branch}", ctx.base(), ctx.rn()),
        ],
    )
    .text
    .trim()
    .parse::<u64>()
    .map(|n| n > 0)
    .unwrap_or(false)
}

// ── Readings ─────────────────────────────────────────────────────────────────

fn board(ctx: &Ctx, dir: &Path) -> anyhow::Result<Vec<Value>> {
    let o = hexa(
        ctx,
        dir,
        &["adr", "board", "--json"],
        Duration::from_secs(300),
    );
    let unreadable = |why: String| {
        sv_error(
            "board_unreadable",
            Some("board"),
            true,
            format!("the ADR board could not be read, so this pass classified nothing: {why}"),
            "Run `hexa adr board` in the checkout and fix what it reports",
        )
    };
    read_board(&o, dir).map_err(unreadable)
}

/// The board's JSON as a list of ADRs. No ADR yet (`no_adrs`: `docs/adrs/` is
/// empty, or absent from the committed tree, as git keeps no empty directory)
/// is an empty list, not a failure: there is nothing to supervise. A
/// `docs/adrs` that exists and is not a directory cannot be read: a failure.
fn read_board(o: &Out, dir: &Path) -> Result<Vec<Value>, String> {
    let json = o
        .text
        .trim()
        .lines()
        .skip_while(|l| !l.starts_with('{'))
        .collect::<Vec<_>>()
        .join("\n");
    let v: Value = match serde_json::from_str(&json) {
        Ok(v) => v,
        Err(e) => {
            return Err(format!(
                "`hexa adr board --json` did not print JSON ({e}): {}",
                o.text.trim().chars().take(400).collect::<String>()
            ))
        }
    };
    let adrs = dir.join("docs/adrs");
    if v.get("code").and_then(Value::as_str) == Some("no_adrs") && (adrs.is_dir() || !adrs.exists())
    {
        return Ok(Vec::new());
    }
    if !o.ok || v.get("ok").and_then(Value::as_bool) == Some(false) {
        return Err(format!(
            "`hexa adr board --json` failed: {}",
            v.to_string().chars().take(400).collect::<String>()
        ));
    }
    Ok(v.get("adrs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

fn adr_file(dir: &Path, id: &str) -> Option<PathBuf> {
    let d = dir.join("docs/adrs");
    let mut hits: Vec<PathBuf> = std::fs::read_dir(&d)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            n.ends_with(".md") && (n == format!("{id}.md") || n.starts_with(&format!("{id}-")))
        })
        .collect();
    hits.sort();
    hits.into_iter().next()
}

/// The gate an ADR records: the first backquoted span of its last `## Gate`
/// section, else of a `**Gate` line. The span must look like a command, not a commit id.
fn gate_of(text: &str) -> Option<String> {
    let first_span = |s: &str| -> Option<String> {
        let mut parts = s.split('`');
        parts.next();
        parts
            .step_by(2)
            .map(str::trim)
            .find(|p| {
                !p.is_empty()
                    && !(p.len() >= 7 && p.len() <= 40 && p.chars().all(|c| c.is_ascii_hexdigit()))
            })
            .map(str::to_string)
    };
    let lines: Vec<&str> = text.lines().collect();
    if let Some(start) = lines
        .iter()
        .rposition(|l| l.trim_start().starts_with("## Gate"))
    {
        let body: Vec<&str> = lines[start + 1..]
            .iter()
            .take_while(|l| !l.starts_with("## "))
            .copied()
            .collect();
        if let Some(g) = first_span(&body.join("\n")) {
            return Some(g);
        }
    }
    let i = lines.iter().position(|l| l.contains("**Gate"))?;
    first_span(
        &lines[i..]
            .iter()
            .take(8)
            .copied()
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn drivers_quote(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    if let Some(l) = lines
        .iter()
        .find(|l| l.trim_start().starts_with("**Drivers:**"))
    {
        return sv::owner_quote(l);
    }
    let start = lines
        .iter()
        .position(|l| l.trim_start().starts_with("## Drivers"))?;
    let body: Vec<&str> = lines[start + 1..]
        .iter()
        .take_while(|l| !l.starts_with("## "))
        .copied()
        .collect();
    sv::owner_quote(&body.join(" "))
}

fn age_days(text: &str, today: chrono::NaiveDate) -> i64 {
    let date = text.lines().find_map(|l| {
        let l = l.trim();
        let v = l
            .strip_prefix("date:")
            .or_else(|| l.strip_prefix("**Date:**"))?;
        chrono::NaiveDate::parse_from_str(v.trim().get(..10)?, "%Y-%m-%d").ok()
    });
    date.map(|d| (today - d).num_days()).unwrap_or(0)
}

fn sha256_file(p: &Path) -> Option<String> {
    let b = std::fs::read(p).ok()?;
    Some(
        Sha256::digest(&b)
            .iter()
            .map(|x| format!("{x:02x}"))
            .collect(),
    )
}

/// Before ADR-2610221540 an accepted ADR needed no spec.
fn is_legacy(id: &str) -> bool {
    let digits: String = id.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.len() == 10 && digits.as_str() < "2610221540"
}

/// The first unfinished task or step for `id` in docs/workplans that names a file.
fn workplan_file(dir: &Path, id: &str) -> Option<String> {
    let done = |s: &str| {
        matches!(
            s.to_ascii_lowercase().as_str(),
            "done" | "completed" | "complete" | "skipped"
        )
    };
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir.join("docs/workplans"))
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort();
    for p in paths {
        let Ok(v) = serde_json::from_str::<Value>(&std::fs::read_to_string(&p).unwrap_or_default())
        else {
            continue;
        };
        if !v
            .get("adr")
            .and_then(Value::as_str)
            .is_some_and(|a| a.eq_ignore_ascii_case(id))
            || v.get("status").and_then(Value::as_str).is_some_and(done)
        {
            continue;
        }
        let mut tasks: Vec<&Value> = v
            .get("steps")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .collect();
        for ph in v
            .get("phases")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            tasks.extend(
                ph.get("tasks")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten(),
            );
        }
        for t in tasks {
            if t.get("status").and_then(Value::as_str).is_some_and(done) {
                continue;
            }
            let f = t
                .get("files")
                .and_then(|f| {
                    f.as_array()
                        .and_then(|a| a.first())
                        .and_then(Value::as_str)
                        .or_else(|| f.as_str())
                })
                .or_else(|| t.get("file").and_then(Value::as_str));
            if let Some(f) = f.filter(|f| !f.is_empty()) {
                return Some(f.to_string());
            }
        }
    }
    None
}

fn plan_word_done(s: &str) -> bool {
    matches!(
        s.to_ascii_lowercase().as_str(),
        "done" | "completed" | "complete" | "skipped"
    )
}

/// Every workplan JSON that references `id`, the way `hexa adr complete`
/// finds them: by the ADR id in its text or its file name, drafts included.
fn workplans_for(dir: &Path, id: &str) -> Vec<(PathBuf, Value)> {
    let needle = id
        .trim()
        .trim_start_matches("ADR-")
        .trim_start_matches("adr-")
        .to_lowercase();
    let mut out = Vec::new();
    for d in [
        dir.join("docs/workplans"),
        dir.join("docs/workplans/drafts"),
    ] {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        paths.sort();
        for p in paths {
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_lowercase();
            if !(text.to_lowercase().contains(&needle) || name.contains(&needle)) {
                continue;
            }
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                out.push((p, v));
            }
        }
    }
    out
}

/// The steps of a workplan: top-level `steps` and each phase's `tasks`.
fn plan_steps(v: &Value) -> Vec<&Value> {
    let mut steps: Vec<&Value> = v
        .get("steps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .collect();
    for ph in v
        .get("phases")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        steps.extend(
            ph.get("tasks")
                .and_then(Value::as_array)
                .into_iter()
                .flatten(),
        );
    }
    steps
}

/// Where the ADR's workplans stand. Done only when every workplan that
/// references it is done and every step in each is done.
fn workplan_state(dir: &Path, id: &str) -> sv::Workplan {
    let plans = workplans_for(dir, id);
    if plans.is_empty() {
        return sv::Workplan::Missing;
    }
    let mut left = Vec::new();
    for (p, v) in &plans {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        let status = v.get("status").and_then(Value::as_str).unwrap_or("");
        for st in plan_steps(v) {
            if !st
                .get("status")
                .and_then(Value::as_str)
                .is_some_and(plan_word_done)
            {
                let what = st
                    .get("id")
                    .or_else(|| st.get("description"))
                    .and_then(Value::as_str)
                    .unwrap_or("a step");
                left.push(format!("{name}: {what}"));
            }
        }
        if !plan_word_done(status) {
            left.push(format!(
                "{name}: status {}",
                if status.is_empty() { "unset" } else { status }
            ));
        }
    }
    if left.is_empty() {
        sv::Workplan::Done
    } else {
        sv::Workplan::Open(left)
    }
}

/// After a run whose gate passed, the step it carried out is done: mark it,
/// and the workplan completed once no step is left.
fn mark_step_done(dir: &Path, id: &str, file: &str) -> anyhow::Result<()> {
    for (p, mut v) in workplans_for(dir, id) {
        let names = |t: &Value| {
            t.get("files")
                .and_then(|f| {
                    f.as_array()
                        .and_then(|a| a.first())
                        .and_then(Value::as_str)
                        .or_else(|| f.as_str())
                })
                .or_else(|| t.get("file").and_then(Value::as_str))
                == Some(file)
        };
        let mut hit = false;
        let mark = |arr: &mut Vec<Value>, hit: &mut bool| {
            for t in arr.iter_mut() {
                if !*hit
                    && names(t)
                    && !t
                        .get("status")
                        .and_then(Value::as_str)
                        .is_some_and(plan_word_done)
                {
                    t["status"] = Value::from("done");
                    *hit = true;
                }
            }
        };
        if let Some(a) = v.get_mut("steps").and_then(Value::as_array_mut) {
            mark(a, &mut hit);
        }
        if let Some(phs) = v.get_mut("phases").and_then(Value::as_array_mut) {
            for ph in phs {
                if let Some(a) = ph.get_mut("tasks").and_then(Value::as_array_mut) {
                    mark(a, &mut hit);
                }
            }
        }
        if !hit {
            continue;
        }
        if plan_steps(&v).iter().all(|t| {
            t.get("status")
                .and_then(Value::as_str)
                .is_some_and(plan_word_done)
        }) {
            v["status"] = Value::from("completed");
        }
        std::fs::write(&p, serde_json::to_string_pretty(&v)? + "\n")?;
        return Ok(());
    }
    Ok(())
}

/// The command that runs every test in the project: `gate.full`.
fn full_suite(dir: &Path) -> Option<String> {
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join(".hexa/project.json")).ok()?)
            .ok()?;
    v.pointer("/gate/full")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// The full suite passes only on exit 0 with tests reported passed and none failed.
fn suite_passes(ctx: &Ctx, dir: &Path, suite: &str) -> bool {
    let (ok, out) = gate_passes(ctx, dir, suite);
    let ran = out.lines().any(|l| {
        l.split_whitespace()
            .collect::<Vec<_>>()
            .windows(2)
            .any(|w| w[1].starts_with("passed") && w[0].parse::<u64>().is_ok_and(|n| n > 0))
    });
    ok && ran
}

/// Who, other than the supervisor, holds this ADR in the task ledger.
fn held_by(ctx: &Ctx, id: &str) -> Option<String> {
    let text = std::fs::read_to_string(ctx.root.join(".hexa/tasks.json")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let tasks = v
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| v.as_array().cloned())?;
    tasks.iter().find_map(|t| {
        let status = t.get("status").and_then(Value::as_str).unwrap_or("");
        if !matches!(status, "claimed" | "running") {
            return None;
        }
        let owner = t.get("owner").and_then(Value::as_str).unwrap_or("");
        if owner == SUPERVISOR_NAME {
            return None;
        }
        let name = t.get("name").and_then(Value::as_str).unwrap_or("");
        let leases: Vec<&str> = t
            .get("leases")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        (name.contains(id) || leases.iter().any(|l| l.contains(id))).then(|| {
            if owner.is_empty() {
                name.to_string()
            } else {
                owner.to_string()
            }
        })
    })
}

fn spec_state(ctx: &Ctx, dir: &Path, id: &str) -> (sv::SpecState, BTreeMap<String, String>) {
    let rel = format!("docs/specs/{id}.json");
    let Ok(text) = std::fs::read_to_string(dir.join(&rel)) else {
        return (sv::SpecState::None, BTreeMap::new());
    };
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let sealed: BTreeMap<String, String> = v
        .get("sealed")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    if v.get("accepted").is_some_and(|a| !a.is_null()) {
        return (
            if sealed.is_empty() {
                sv::SpecState::Accepted
            } else {
                sv::SpecState::Sealed
            },
            sealed,
        );
    }
    let complete = hexa(ctx, dir, &["spec", "check", id], Duration::from_secs(120)).ok;
    let tracked = git(dir, &["ls-files", "--error-unmatch", &rel]).ok;
    let clean = git(dir, &["status", "--porcelain", "--", &rel])
        .text
        .trim()
        .is_empty();
    (
        sv::SpecState::Drafted {
            complete,
            committed: tracked && clean,
        },
        sealed,
    )
}

/// A gate passes on exit 0 with tests run: "running 0 tests" alone is vacuous.
/// The gate runs confined, like every gate (ADR-2611291346): the shared
/// target directory is passed in and made writable to it.
fn gate_passes(ctx: &Ctx, dir: &Path, gate: &str) -> (bool, String) {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| ctx.state_dir.join("target"));
    let extra = hexa_exec::confine::Extra {
        env: vec![
            ("HEXA_NO_SKIP".to_string(), "1".to_string()),
            ("CARGO_TARGET_DIR".to_string(), target.display().to_string()),
        ],
        writable: vec![target],
        ..Default::default()
    };
    let run = match hexa_exec::confine::gate_command_with(gate, dir, &extra) {
        Ok(r) => r,
        Err(e) => return (false, format!("the gate could not be confined: {e}")),
    };
    let (mut c, _, _dirs) = run.into_std();
    let o = run_in(dir, &mut c, Duration::from_secs(ctx.cfg.run_deadline_secs));
    let vacuous = o.text.contains("running 0 tests")
        && !o
            .text
            .lines()
            .any(|l| l.contains(" passed") && !l.contains(" 0 passed"));
    (o.ok && !vacuous, o.text)
}

struct View {
    dir: PathBuf,
    own: bool,
}

/// Where an ADR is read: its own branch while that holds work the default
/// branch does not, else the default branch.
fn view_for(ctx: &Ctx, probe: &Path, id: &str) -> anyhow::Result<View> {
    let branch = sv::branch_for(id);
    if unlanded(ctx, &branch) {
        let dir = worktree_at(
            ctx,
            &format!("view-{id}"),
            &format!("{}/{branch}", ctx.rn()),
        )?;
        return Ok(View { dir, own: true });
    }
    Ok(View {
        dir: probe.to_path_buf(),
        own: false,
    })
}

fn read_adr(
    ctx: &Ctx,
    probe: &Path,
    row: &Value,
    today: chrono::NaiveDate,
    gates_left: &mut u32,
) -> anyhow::Result<Option<(sv::AdrReading, PathBuf)>> {
    let id = row
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let status0 = row
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    if id.is_empty() || !matches!(status0.as_str(), "proposed" | "accepted") {
        return Ok(None);
    }
    let view = view_for(ctx, probe, &id)?;
    let row = if view.own {
        board(ctx, &view.dir)?
            .into_iter()
            .find(|r| r.get("id").and_then(Value::as_str) == Some(id.as_str()))
            .unwrap_or_else(|| row.clone())
    } else {
        row.clone()
    };
    let status = row
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let Some(file) = adr_file(&view.dir, &id) else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let units = row.get("units").cloned().unwrap_or(Value::Null);
    let total = units.get("total").and_then(Value::as_u64).unwrap_or(1) as usize;
    let done = units.get("done").and_then(Value::as_u64).unwrap_or(0) as usize;
    let phases: Vec<&Value> = units
        .get("phases")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .collect();
    let mut unbuilt: Vec<String> = phases
        .iter()
        .filter(|p| !p.get("built").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|p| p.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    if unbuilt.is_empty() && done < total {
        unbuilt.push("all".into());
    }
    let (spec, sealed) = spec_state(ctx, &view.dir, &id);
    let rel = file
        .strip_prefix(&view.dir)
        .unwrap_or(&file)
        .to_string_lossy()
        .to_string();
    let first_author = git(
        &view.dir,
        &["log", "--diff-filter=A", "--format=%ae", "--", &rel],
    )
    .text;
    // The commit that added the file as it now exists: the newest addition.
    let supervisor_authored = first_author.lines().next().map(str::trim) == Some(SUPERVISOR_EMAIL);
    let legacy = is_legacy(&id);
    let sealed_drift: Vec<sv::SealDrift> = sealed
        .iter()
        .filter(|(f, h)| sha256_file(&view.dir.join(f)).as_deref() != Some(h.as_str()))
        .map(|(f, _)| sv::SealDrift {
            file: f.clone(),
            committed: git(&view.dir, &["status", "--porcelain", "--", f])
                .text
                .trim()
                .is_empty(),
            on_own_branch: view.own,
        })
        .collect();
    let gate = gate_of(&text);
    let mut a = sv::AdrReading {
        id: id.clone(),
        status: status.clone(),
        age_days: age_days(&text, today),
        units_total: total,
        unbuilt,
        gate: gate.clone(),
        gate_passes: None,
        spec: spec.clone(),
        legacy,
        held_by: held_by(ctx, &id),
        owner_quote: drivers_quote(&text),
        supervisor_authored,
        edit_file: workplan_file(&view.dir, &id),
        sealed_drift,
        unlanded: view.own,
        declined: false,
        workplan: workplan_state(&view.dir, &id),
        suite: None,
        suite_passes: None,
    };
    // The gate runs only where a step depends on it: an accepted ADR whose
    // spec is sealed (or legacy), with no sealed test drifting.
    let ready = status == "accepted"
        && (legacy || matches!(spec, sv::SpecState::Sealed))
        && a.sealed_drift.is_empty()
        && a.held_by.is_none();
    if ready && *gates_left > 0 {
        if let Some(g) = &gate {
            *gates_left -= 1;
            a.gate_passes = Some(gate_passes(ctx, &view.dir, g).0);
        }
    }
    Ok(Some((a, view.dir)))
}

fn closed_days(closed_at: Option<&str>) -> Option<i64> {
    let t = chrono::DateTime::parse_from_rfc3339(closed_at?).ok()?;
    Some((chrono::Utc::now() - t.with_timezone(&chrono::Utc)).num_days())
}

fn forge() -> Option<Box<dyn hexa_exec::ports::ForgeBoth>> {
    super::forge::front().ok()?.forge().ok()
}

fn read_prs(
    state: &State,
    forge: Option<&dyn hexa_exec::ports::ForgeBoth>,
    errors: &mut Vec<String>,
) -> Vec<sv::PrReading> {
    let Some(forge) = forge else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (branch, t) in &state.branches {
        let Some(n) = t.number else { continue };
        match forge.pr_state(n) {
            Ok(p) => out.push(sv::PrReading {
                number: n,
                branch: branch.clone(),
                adr: Some(t.adr.clone()),
                open: p.open,
                merged: p.merged,
                ci: match p.checks {
                    CheckRollup::Success => sv::Ci::Green,
                    CheckRollup::Failure => sv::Ci::Red,
                    CheckRollup::Pending => sv::Ci::Pending,
                    CheckRollup::None => sv::Ci::None,
                },
                mergeable: p.mergeable,
                changes_requested: p.changes_requested,
                approvals: p.approvals,
                head_matches: p.head_sha == t.pushed,
                head_sha: p.head_sha,
                closed_days: if p.open || p.merged {
                    None
                } else {
                    closed_days(p.closed_at.as_deref())
                },
            }),
            Err(e) => errors.push(format!("pull request #{n}: {e}")),
        }
    }
    out
}

/// Whether an agent run started in `dir` would run under the adapter `none`
/// (ADR-2612031808 §1). A project whose tests run on its own runner
/// (`test.remote`) counts as confined (ADR-2611291346 §8); a setting that cannot be read
/// counts as unconfined, so the guard holds rather than passes.
fn runs_unconfined(dir: &Path) -> bool {
    match hexa_exec::test_exec::test_config(dir) {
        Ok(t) if t.remote.is_some() => return false,
        Ok(_) => {}
        Err(_) => return true,
    }
    hexa_exec::confine::confined_as(dir).map_or(true, |c| c.confined == "none")
}

/// Whether the gate evidence on a pull request's head, the trailer `hexa do`
/// writes on its commit, records `confined: none` (ADR-2612031808 §1). A head
/// that cannot be read, or carries no such record, is not called unconfined.
fn evidence_unconfined(root: &Path, head_sha: &str) -> bool {
    let msg = git(root, &["log", "-1", "--format=%B", head_sha]);
    msg.ok && msg.text.contains("confined: none")
}

fn spent_today() -> f64 {
    use hexa_infer::spend_report as spend;
    // Each run once, as the budget counts it (ADR-2611300700 §1).
    let rows = hexa_infer::spend_entries();
    spend::spent_since(&rows, &spend::start_of_today())
}

/// The `code` of the last JSON object line in a verb's output, if any.
fn result_code(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .find(|v| v.is_object())
        .and_then(|v| v.get("code").and_then(Value::as_str).map(str::to_string))
}

/// What `hexa spend --check` reports: today's flagged runs and whether the
/// budget alert holds (ADR-2611300700 P4). Output it cannot read is an error,
/// never "nothing flagged".
fn spend_check(ctx: &Ctx, dir: &Path) -> Result<(Vec<sv::FlaggedRun>, bool), String> {
    let o = hexa(
        ctx,
        dir,
        &["spend", "--check", "--json"],
        Duration::from_secs(60),
    );
    let report = o
        .text
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
        .find(|v| v.get("flagged").is_some() && v.get("budget").is_some())
        .ok_or_else(|| format!("hexa spend --check gave no report: {}", o.text.trim()))?;
    let flagged = report["flagged"]
        .as_array()
        .ok_or("hexa spend --check: flagged is not a list")?
        .iter()
        .map(|f| sv::FlaggedRun {
            run_id: f
                .get("run_id")
                .and_then(Value::as_str)
                .unwrap_or("?")
                .to_string(),
            source: f
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            flags: f
                .get("flags")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect();
    let alert = report["budget"]["alert"]
        .as_bool()
        .ok_or("hexa spend --check: budget.alert is not a boolean")?;
    Ok((flagged, alert))
}

// ── Acting ───────────────────────────────────────────────────────────────────

/// Do `work` on the ADR's own branch, commit what it left, push, and make
/// sure a pull request is open. Returns what was pushed.
fn on_branch(
    ctx: &Ctx,
    state: &mut State,
    forge: Option<&dyn hexa_exec::ports::ForgeBoth>,
    id: &str,
    msg: &str,
    work: impl FnOnce(&Path) -> anyhow::Result<()>,
) -> anyhow::Result<String> {
    let branch = sv::branch_for(id);
    let start_rev = if unlanded(ctx, &branch) {
        format!("{}/{branch}", ctx.rn())
    } else {
        ctx.base()
    };
    let wt = worktree_at(ctx, &format!("work-{id}"), &start_rev)?;
    git_ok(&wt, &["checkout", "-q", "-B", &branch])?;
    let start = git_ok(&wt, &["rev-parse", "HEAD"])?;
    let done = work(&wt);
    // Whatever the work changed, committed or not: refuse the person's files.
    let changed = git(&wt, &["diff", "--name-only", &start]).text
        + &git(&wt, &["status", "--porcelain", "--untracked-files=all"]).text;
    for line in changed.lines() {
        let path = line
            .get(3..)
            .filter(|_| line.len() > 3 && line.as_bytes().get(2) == Some(&b' '))
            .unwrap_or(line)
            .trim();
        if let Err(r) = sv::may_write(path) {
            let _ = git(&wt, &["reset", "-q", "--hard", &start]);
            anyhow::bail!("{}: {}", r.reason, r.command);
        }
    }
    if let Err(e) = done {
        let _ = git(&wt, &["reset", "-q", "--hard", &start]);
        let _ = git(&wt, &["clean", "-q", "-fd"]);
        return Err(e);
    }
    // Everything the work left, except hexa's own session files under .hexa/
    // that nothing tracks (the loop, its lock).
    git_ok(&wt, &["add", "-A", "--", ".", ":(exclude).hexa"])?;
    let _ = git(&wt, &["add", "-u", "--", ".hexa"]);
    if !git(&wt, &["diff", "--cached", "--quiet"]).ok {
        commit_as_supervisor(&wt, msg)?;
    }
    let head = git_ok(&wt, &["rev-parse", "HEAD"])?;
    if head == start {
        anyhow::bail!("nothing changed");
    }
    if !ctx.cfg.push {
        return Ok(format!(
            "committed {} on {branch} (supervise.push is off)",
            &head[..12.min(head.len())]
        ));
    }
    if let Err(r) = sv::may_push(&branch, &ctx.default_branch, false) {
        anyhow::bail!("{}", r.reason);
    }
    git_ok(
        &wt,
        &["push", "-q", ctx.rn(), &format!("HEAD:refs/heads/{branch}")],
    )?;
    let _ = git(&ctx.root, &["fetch", "-q", ctx.rn(), &branch]);
    let t = state.branches.entry(branch.clone()).or_default();
    t.adr = id.to_string();
    t.pushed = head.clone();
    let mut said = format!("pushed {} to {branch}", &head[..12.min(head.len())]);
    if ctx.cfg.open_pr {
        match forge {
            None => said
                .push_str("; no forge is known for origin, so no pull request (`hexa forge add`)"),
            Some(f) => {
                let existing = f.find_pr(&branch).map_err(|e| anyhow::anyhow!("{e}"))?;
                let pr = match existing {
                    Some(p) => p,
                    None => f
                        .open_pr(&PrDraft {
                            head: branch.clone(),
                            base: ctx.default_branch.clone(),
                            title: format!("supervise: {id}"),
                            body: format!(
                                "The supervisor's work on {id}.\n\nEach commit names what it did and why. It merges this itself only when CI is green with checks reported, the forge says it merges cleanly, nobody has asked for changes, and the head is the commit it pushed.\n\n_Opened by `hexa supervise`._"
                            ),
                            draft: false,
                        })
                        .map_err(|e| anyhow::anyhow!("{e}"))?,
                };
                said.push_str(&format!("; pull request #{} {}", pr.number, pr.url));
                t.number = Some(pr.number);
                t.url = Some(pr.url);
            }
        }
    }
    Ok(said)
}

pub(crate) fn insert_built_line(text: &str, line: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut put = false;
    let mut in_header = false;
    for l in text.lines() {
        // Below the header block the status line opens (`**Status:**`, `**Date:**`, …).
        if in_header && !l.trim_start().starts_with("**") {
            out.push(String::new());
            out.push(line.to_string());
            in_header = false;
            put = true;
        }
        out.push(l.to_string());
        if !put && l.trim_start().starts_with("**Status:**") {
            in_header = true;
        }
    }
    if in_header {
        out.push(String::new());
        out.push(line.to_string());
        put = true;
    }
    if !put {
        out.push(String::new());
        out.push(line.to_string());
    }
    out.join("\n") + "\n"
}

fn require(o: Out, what: &str) -> anyhow::Result<()> {
    if o.ok {
        Ok(())
    } else {
        anyhow::bail!(
            "{what}: {}",
            o.text
                .trim()
                .lines()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join(" / ")
        )
    }
}

/// The worktree step (ADR-2612031730 §3, §4): `hexa dev worktree cleanup
/// --force` removes what loses nothing, and each `Ask` worktree becomes one
/// `hexa ask`, once per branch and head. The questions are filed even when a
/// removal failed; the step then fails, saying which.
fn prune_worktrees(ctx: &Ctx, deadline: Duration) -> anyhow::Result<String> {
    use hexa_core::ports::ask::AskEvent;
    use hexa_core::ports::worktree_staleness as ws;
    let o = hexa(
        ctx,
        &ctx.root,
        &["dev", "worktree", "cleanup", "--force", "--json"],
        deadline,
    );
    let list: Vec<Value> = o
        .text
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('['))
        .and_then(|l| serde_json::from_str(l).ok())
        .ok_or_else(|| {
            anyhow::anyhow!("hexa dev worktree cleanup gave no list: {}", o.text.trim())
        })?;
    let mut said: Vec<String> = Vec::new();
    for w in &list {
        if let Some(done) = w["outcome"]
            .as_str()
            .filter(|d| d.starts_with("removed") || *d == "pruned")
        {
            said.push(format!(
                "{} {}: {done} ({})",
                w["class"].as_str().unwrap_or("?"),
                w["path"].as_str().unwrap_or("?"),
                w["why"].as_str().unwrap_or("")
            ));
        }
    }
    // The ask record, as `hexa ask` keeps it: what was asked before, answered or not.
    let record = ctx.root.join(".hexa/asks.jsonl");
    let events: Vec<AskEvent> = match std::fs::read_to_string(&record) {
        Ok(text) => text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| {
                serde_json::from_str(l)
                    .map_err(|e| anyhow::anyhow!("{}: not an ask record: {e}", record.display()))
            })
            .collect::<anyhow::Result<_>>()?,
        Err(_) => Vec::new(),
    };
    for w in list.iter().filter(|w| w["class"] == "Ask") {
        let (Some(branch), Some(head)) = (w["branch"].as_str(), w["head"].as_str()) else {
            continue;
        };
        if ws::asked_at(&events, branch, head) {
            continue;
        }
        let ahead = u32::try_from(w["ahead_of_main"].as_u64().unwrap_or(0)).unwrap_or(u32::MAX);
        let q = ws::question(branch, ahead, w["idle_days"].as_i64().unwrap_or(0), head);
        let mut args: Vec<String> = vec![
            "ask".into(),
            "add".into(),
            q.id.clone(),
            "--question".into(),
            q.question.clone(),
        ];
        for opt in &q.options {
            args.push("--option".into());
            args.push(format!("{}={}", opt.label, opt.command));
        }
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        require(hexa(ctx, &ctx.root, &argv, deadline), "hexa ask add")?;
        said.push(format!("asked {}", q.id));
    }
    if !o.ok {
        let failed: Vec<String> = list
            .iter()
            .filter_map(|w| {
                w["outcome"]
                    .as_str()
                    .filter(|d| d.starts_with("not "))
                    .map(|d| format!("{}: {d}", w["path"].as_str().unwrap_or("?")))
            })
            .collect();
        let done = if said.is_empty() {
            String::new()
        } else {
            format!(" (done: {})", said.join("; "))
        };
        anyhow::bail!("hexa dev worktree cleanup: {}{done}", failed.join("; "));
    }
    Ok(if said.is_empty() {
        "no worktree to remove, prune or ask about".into()
    } else {
        said.join("; ")
    })
}

fn act(
    ctx: &Ctx,
    state: &mut State,
    forge: Option<&dyn hexa_exec::ports::ForgeBoth>,
    item: &sv::Item,
    readings: &sv::Readings,
) -> anyhow::Result<String> {
    let deadline = Duration::from_secs(ctx.cfg.run_deadline_secs);
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    match &item.action {
        sv::Action::Dispatch {
            adr,
            file,
            gate,
            instruction,
        } => {
            // The person's files are refused before a model is paid to edit
            // them: a run that fails and restores the file would otherwise
            // report its own failure, not the refusal.
            if let Err(r) = sv::may_write(file) {
                anyhow::bail!("{}: {}", r.reason, r.command);
            }
            let msg = format!("supervise({adr}): build toward its gate");
            let task = register_step(ctx, adr, file)?;
            let done = on_branch(ctx, state, forge, adr, &msg, |wt| {
                let mut args: Vec<&str> = vec![
                    "do",
                    "run",
                    instruction,
                    "--file",
                    file,
                    "--evidence",
                    gate,
                    "--json",
                ];
                args.extend(ctx.cfg.do_args.iter().map(String::as_str));
                let run = hexa(ctx, wt, &args, deadline);
                // A cap reached is one failed attempt that names the cap (ADR-2611300700 P4).
                if let Some(why) = result_code(&run.text).as_deref().and_then(sv::cap_failure) {
                    anyhow::bail!("{why}");
                }
                require(run, "hexa do run")?;
                let (ok, out) = gate_passes(ctx, wt, gate);
                if !ok {
                    anyhow::bail!(
                        "the gate still fails after the run: {}",
                        out.lines().last().unwrap_or("")
                    );
                }
                mark_step_done(wt, adr, file)
            });
            report_step(ctx, &task, done.is_ok());
            done
        }
        sv::Action::MarkBuilt { adr, units } => on_branch(
            ctx,
            state,
            forge,
            adr,
            &format!("supervise({adr}): record {} built", units.join(", ")),
            |wt| {
                let f = adr_file(wt, adr).ok_or_else(|| anyhow::anyhow!("{adr} has no file"))?;
                let text = std::fs::read_to_string(&f)?;
                let line = format!(
                    "**Built:** {} on {today}: its gate passed on {} (hexa supervise).",
                    units.join(" "),
                    sv::branch_for(adr)
                );
                std::fs::write(&f, insert_built_line(&text, &line))?;
                Ok(())
            },
        ),
        sv::Action::AcceptSpec { adr } => on_branch(
            ctx,
            state,
            forge,
            adr,
            &format!("supervise({adr}): accept its spec on the owner's delegation"),
            |wt| {
                require(
                    hexa(
                        ctx,
                        wt,
                        &["spec", "accept", adr, "--by", SUPERVISOR_NAME],
                        deadline,
                    ),
                    "hexa spec accept",
                )
            },
        ),
        sv::Action::AcceptAdr { adr, reason } => on_branch(
            ctx,
            state,
            forge,
            adr,
            &format!("supervise({adr}): accept it on the owner's delegation"),
            |wt| {
                require(
                    hexa(
                        ctx,
                        wt,
                        &["adr", "accept", adr, "-r", reason, "--by", SUPERVISOR_NAME],
                        deadline,
                    ),
                    "hexa adr accept",
                )
            },
        ),
        sv::Action::CompleteAdr { adr, reason } => {
            // Close-out happens on a fresh branch from the default branch: the work is landed.
            on_branch(
                ctx,
                state,
                forge,
                adr,
                &format!("supervise({adr}): mark it Completed on the owner's delegation"),
                |wt| {
                    require(
                        hexa(ctx, wt, &["adr", "complete", adr, "-r", reason], deadline),
                        "hexa adr complete",
                    )
                },
            )
        }
        sv::Action::AmendSealedTest { adr, file, reason } => on_branch(
            ctx,
            state,
            forge,
            adr,
            &format!("supervise({adr}): amend sealed {file} on the owner's delegation"),
            |wt| {
                let sha =
                    sha256_file(&wt.join(file)).ok_or_else(|| anyhow::anyhow!("{file} is gone"))?;
                require(
                    hexa(
                        ctx,
                        wt,
                        &[
                            "spec",
                            "amend",
                            adr,
                            "--file",
                            file,
                            "--reason",
                            reason,
                            "--confirm",
                            &sha,
                            "--by",
                            SUPERVISOR_NAME,
                        ],
                        deadline,
                    ),
                    "hexa spec amend",
                )
            },
        ),
        sv::Action::Merge { pr, head_sha } => {
            let f = forge.ok_or_else(|| anyhow::anyhow!("no forge is known for origin"))?;
            // Read again just before: the guard holds on what the forge says now.
            let mut errs = Vec::new();
            let fresh = read_prs(state, Some(f), &mut errs)
                .into_iter()
                .find(|p| p.number == *pr)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "pull request #{pr} could not be read again: {}",
                        errs.join("; ")
                    )
                })?;
            if fresh.head_sha != *head_sha {
                anyhow::bail!("its head moved since the pass read it");
            }
            let unconfined = evidence_unconfined(&ctx.root, &fresh.head_sha);
            if let Err(r) = sv::guard_merge_confined(&ctx.cfg, &fresh, unconfined) {
                anyhow::bail!("{}", r.reason);
            }
            f.merge_pr(*pr, head_sha)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let _ = git(&ctx.root, &["fetch", "-q", ctx.rn()]);
            Ok(format!(
                "merged pull request #{pr} at {}",
                &head_sha[..12.min(head_sha.len())]
            ))
        }
        sv::Action::DeleteBranch { branch, pr } => {
            if let Err(r) = sv::may_push(branch, &ctx.default_branch, false) {
                anyhow::bail!("{}", r.reason);
            }
            let head = git(
                &ctx.root,
                &["rev-parse", &format!("refs/remotes/{}/{branch}", ctx.rn())],
            )
            .text
            .trim()
            .to_string();
            // Recorded before it goes, so it can be put back.
            append_wake(
                &ctx.state_dir,
                &json!({"at": chrono::Utc::now().to_rfc3339(), "deleted_branch": branch, "pr": pr, "head": head, "restore": format!("git push {} {head}:refs/heads/{branch}", ctx.rn())}),
            )?;
            git_ok(&ctx.root, &["push", "-q", ctx.rn(), "--delete", branch])?;
            state.branches.remove(branch);
            let _ = readings;
            Ok(format!("deleted {branch} (was {head}); restore with `git push {} {head}:refs/heads/{branch}`", ctx.rn()))
        }
        sv::Action::PruneWorktrees => prune_worktrees(ctx, deadline),
        // `hexa spec tests` writes the tests, proves each fails, commits the red
        // and seals; a refusal from it commits nothing (ADR-2612031508 §3).
        sv::Action::SealSpec { adr, krate } => on_branch(
            ctx,
            state,
            forge,
            adr,
            &format!("supervise({adr}): write and seal its accepted spec's tests"),
            |wt| {
                require(
                    hexa(ctx, wt, &["spec", "tests", adr, "--crate", krate], deadline),
                    "hexa spec tests",
                )
            },
        ),
        sv::Action::Report { .. } | sv::Action::None => Ok(String::new()),
    }
}

/// One word for `sh`, whatever `s` holds.
fn shell_word(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Run the person's `notify` template once, with `{summary}` and `{json}`
/// replaced, each as one shell word. The supervisor sends nothing by any other
/// means (§8).
fn notify(ctx: &Ctx, summary: &str, items: &Value) {
    if let Some(template) = &ctx.cfg.notify {
        let cmd = template
            .replace("{summary}", &shell_word(summary))
            .replace("{json}", &shell_word(&items.to_string()));
        let _ = run_in(
            &ctx.root,
            // confinement: not a gate (the person's own notify template)
            Command::new("sh")
                .args(["-c", &cmd])
                .env("HEXA_SUPERVISE_NEWS", summary),
            Duration::from_secs(60),
        );
    }
}

// ── A pass ───────────────────────────────────────────────────────────────────

#[derive(Debug, Default, Serialize)]
struct Acted {
    key: String,
    ok: bool,
    detail: String,
}

#[derive(Debug, Default, Serialize)]
struct PassReport {
    pass: u64,
    trigger: String,
    busy: bool,
    items: Vec<sv::Item>,
    acted: Vec<Acted>,
    errors: Vec<String>,
    spent_today_usd: f64,
    budget_usd_per_day: Option<f64>,
    /// The checkout this pass read.
    project: String,
    /// Agent and record items this pass did not act on, and why.
    skipped: Vec<Acted>,
    /// The fixed steps every pass takes after its items (`pass_steps`), and how each went.
    steps: Vec<Acted>,
    /// How runs are given managed mode's settings, when it is on (§10).
    #[serde(skip_serializing_if = "Option::is_none")]
    managed: Option<Value>,
}

/// The context for one checkout: `project`, or the current directory.
/// With several projects each keeps its own state under the state directory.
fn context_for(project: Option<&Path>, multi: bool) -> anyhow::Result<Ctx> {
    let cwd = match project {
        Some(p) if !p.is_dir() => {
            return Err(sv_error(
                "project_not_found",
                Some("project"),
                false,
                format!("{} is not a directory", p.display()),
                "Pass the path of a git checkout: --project <dir>",
            ))
        }
        Some(p) => p.to_path_buf(),
        None => std::env::current_dir()?,
    };
    let root = PathBuf::from(
        git_ok(&cwd, &["rev-parse", "--show-toplevel"]).map_err(|_| {
            sv_error(
                "not_a_repository",
                Some("project"),
                false,
                format!("{} is not in a git repository", cwd.display()),
                "Run it in a git checkout, or pass one with --project <dir>",
            )
        })?,
    );
    std::env::set_current_dir(&root)?;
    let remote = tracked_remote(&root);
    let rn = remote.clone().unwrap_or_else(|| "origin".into());
    let default_branch = git(
        &root,
        &[
            "symbolic-ref",
            "--short",
            &format!("refs/remotes/{rn}/HEAD"),
        ],
    )
    .text
    .trim()
    .strip_prefix(&format!("{rn}/"))
    .map(str::to_string)
    .filter(|s| !s.is_empty())
    .unwrap_or_else(|| {
        for b in ["main", "master"] {
            if git(
                &root,
                &[
                    "rev-parse",
                    "--verify",
                    "-q",
                    &format!("refs/remotes/{rn}/{b}"),
                ],
            )
            .ok || git(&root, &["rev-parse", "--verify", "-q", b]).ok
            {
                return b.to_string();
            }
        }
        "main".to_string()
    });
    let state_dir = if multi {
        let name: String = root
            .to_string_lossy()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        state_dir().join("projects").join(name.trim_matches('-'))
    } else {
        state_dir()
    };
    Ok(Ctx {
        cfg: read_config(&root)?,
        root,
        state_dir,
        managed: managed_settings()?,
        exe: std::env::current_exe()?,
        default_branch,
        remote,
    })
}

/// A worktree removed when this goes out of scope.
struct Removed {
    root: PathBuf,
    dir: PathBuf,
}

impl Drop for Removed {
    fn drop(&mut self) {
        let _ = git(
            &self.root,
            &["worktree", "remove", "--force", &self.dir.to_string_lossy()],
        );
        let _ = git(&self.root, &["worktree", "prune"]);
    }
}

/// An unreadable state file fails the pass and says why; the third failure in a
/// row becomes the person's (§11). The count is kept beside the state file.
fn state_failure(ctx: &Ctx, e: anyhow::Error) -> anyhow::Error {
    let counter = ctx.state_dir.join("state-failures");
    let n = std::fs::read_to_string(&counter)
        .ok()
        .and_then(|t| t.trim().parse::<u32>().ok())
        .unwrap_or(0)
        + 1;
    let _ = std::fs::create_dir_all(&ctx.state_dir);
    let _ = std::fs::write(&counter, n.to_string());
    let person = (n >= 3).then(|| sv::Item {
        key: "supervise:state".into(),
        adr: None,
        class: sv::Class::Person,
        action: sv::Action::Report {
            command: format!(
                "mv {0}/state.json {0}/state.json.bad",
                ctx.state_dir.display()
            ),
        },
        why: format!("the supervisor's state file has failed {n} passes in a row: {e:#}"),
    });
    anyhow::Error::new(SvError {
        code: "state_unreadable",
        message: format!("the supervisor's state cannot be read, so this pass did nothing: {e:#}"),
        hint: "Move the state file aside to start over; history is lost, the record is not".into(),
        field: Some("state"),
        retryable: false,
        exit: 1,
        person,
    })
}

/// A task the supervisor registered and never reported was left by a crash: no
/// pass is running but this one, which holds the lock. Release it and say so (§11).
fn release_abandoned(ctx: &Ctx, probe: &Path, rep: &mut PassReport) {
    let o = hexa(
        ctx,
        probe,
        &["agent", "list", "--active", "--json"],
        Duration::from_secs(60),
    );
    let Ok(v) = serde_json::from_str::<Value>(o.text.trim()) else {
        return;
    };
    for t in v
        .get("tasks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let owner = t.get("owner").and_then(Value::as_str).unwrap_or("");
        let status = t.get("status").and_then(Value::as_str).unwrap_or("");
        let Some(id) = t.get("id").and_then(Value::as_str) else {
            continue;
        };
        if owner != SUPERVISOR_OWNER || !matches!(status, "claimed" | "running") {
            continue;
        }
        let run = t
            .get("run")
            .and_then(Value::as_str)
            .unwrap_or("no run record");
        let r = hexa(
            ctx,
            probe,
            &["agent", "release", "--id", id, "--json"],
            Duration::from_secs(60),
        );
        rep.acted.push(Acted {
            key: format!("{id}:abandoned"),
            ok: r.ok,
            detail: if r.ok {
                format!("released the abandoned supervisor task {id} (run {run}), left by a pass that stopped mid-step")
            } else {
                format!("could not release the abandoned supervisor task {id}: {}", r.text.trim())
            },
        });
    }
}

/// Claim the paths a step will touch, as every agent does (§4). The task is
/// reported when the step ends; a crash leaves it for [`release_abandoned`].
fn register_step(ctx: &Ctx, adr: &str, lease: &str) -> anyhow::Result<String> {
    let task = format!("supervise-{adr}");
    let o = hexa(
        ctx,
        &ctx.root,
        &[
            "agent",
            "register",
            "--task",
            &task,
            "--lease",
            lease,
            "--owner",
            SUPERVISOR_OWNER,
            "--json",
        ],
        Duration::from_secs(60),
    );
    let v: Value = serde_json::from_str(o.text.trim()).unwrap_or(Value::Null);
    match v.get("id").and_then(Value::as_str) {
        Some(id) if o.ok => Ok(id.to_string()),
        _ => anyhow::bail!("hexa agent register: {}", o.text.trim()),
    }
}

fn report_step(ctx: &Ctx, id: &str, passed: bool) {
    let outcome = if passed { "passed" } else { "failed" };
    let _ = hexa(
        ctx,
        &ctx.root,
        &[
            "agent",
            "report",
            "--id",
            id,
            "--outcome",
            outcome,
            "--json",
        ],
        Duration::from_secs(60),
    );
}

fn pass(ctx: &Ctx, trigger: &str, dry_run: bool) -> anyhow::Result<PassReport> {
    let Some(_lock) = PassLock::try_take(&ctx.state_dir)? else {
        return Ok(PassReport {
            trigger: trigger.into(),
            busy: true,
            ..Default::default()
        });
    };
    let mut state = match load_state(&ctx.state_dir) {
        Ok(s) => {
            let _ = std::fs::remove_file(ctx.state_dir.join("state-failures"));
            s
        }
        Err(e) => return Err(state_failure(ctx, e)),
    };
    state.history.pass += 1;
    let mut rep = PassReport {
        pass: state.history.pass,
        trigger: trigger.into(),
        project: ctx.root.display().to_string(),
        managed: ctx.managed.as_ref().map(|m| {
            json!({
                "on": true,
                "token": "passed to each run on an inherited fd named by HEXA_MANAGED_TOKEN_FD",
                "deadline": "HEXA_MANAGED_DEADLINE, the run deadline",
                "state_dir": m.state_dir.as_ref().map_or_else(|| ctx.state_dir.join("run-state").display().to_string(), |p| p.display().to_string()),
            })
        }),
        ..Default::default()
    };
    if ctx.remote.is_some() {
        let f = git(&ctx.root, &["fetch", "-q", "--prune", ctx.rn()]);
        if !f.ok {
            rep.errors.push(format!("git fetch: {}", f.text.trim()));
        }
    }
    let probe = worktree_at(ctx, "probe", &ctx.base())?;
    // The probe is the pass's alone: gone when the pass ends, so no other verb
    // (`hexa adr board` lists worktrees) sees the supervisor (§1).
    let _probe_gone = Removed {
        root: ctx.root.clone(),
        dir: probe.clone(),
    };
    let today = chrono::Local::now().date_naive();
    let mut readings = sv::Readings {
        spent_today_usd: spent_today(),
        project_budget_usd_per_day: hexa_infer::spend_budget(),
        unconfined: runs_unconfined(&probe),
        ..Default::default()
    };
    // Gates are the costly reading: a few per pass, starting where the last pass stopped.
    let mut rows = board(ctx, &probe)?;
    if !dry_run {
        release_abandoned(ctx, &probe, &mut rep);
    }
    if !rows.is_empty() {
        let k =
            (state.history.pass as usize * ctx.cfg.max_gates_per_wake.max(1) as usize) % rows.len();
        rows.rotate_left(k);
    }
    let mut gates_left = ctx.cfg.max_gates_per_wake;
    for row in rows {
        match read_adr(ctx, &probe, &row, today, &mut gates_left) {
            Ok(Some((a, _))) => readings.adrs.push(a),
            Ok(None) => {}
            Err(e) => rep.errors.push(format!(
                "{}: {e}",
                row.get("id").and_then(Value::as_str).unwrap_or("?")
            )),
        }
    }
    // Every test in the project, once per pass, and only when it is all an
    // ADR's close-out still waits on: it is the costliest reading.
    let suite = full_suite(&probe);
    let waits_on_suite = |a: &sv::AdrReading| {
        a.status == "accepted"
            && a.unbuilt.is_empty()
            && !a.unlanded
            && a.gate_passes == Some(true)
            && a.workplan == sv::Workplan::Done
    };
    let suite_result = match &suite {
        Some(cmd) if readings.adrs.iter().any(waits_on_suite) => {
            Some(suite_passes(ctx, &probe, cmd))
        }
        _ => None,
    };
    for a in readings.adrs.iter_mut() {
        a.suite = suite.clone();
        if waits_on_suite(a) {
            a.suite_passes = suite_result;
        }
    }
    let forge = forge();
    readings.prs = read_prs(&state, forge.as_deref(), &mut rep.errors);
    readings.unconfined_prs = readings
        .prs
        .iter()
        .filter(|p| p.open && evidence_unconfined(&ctx.root, &p.head_sha))
        .map(|p| p.number)
        .collect();
    for p in readings.prs.iter().filter(|p| !p.open && !p.merged) {
        if let Some(a) = &p.adr {
            state.declined.insert(a.clone());
        }
    }
    for a in readings.adrs.iter_mut() {
        a.declined = state.declined.contains(&a.id);
    }
    match spend_check(ctx, &probe) {
        Ok((flagged, alert)) => {
            readings.flagged_runs = flagged;
            readings.budget_alert = alert;
        }
        Err(e) => rep.errors.push(e),
    }
    rep.spent_today_usd = readings.spent_today_usd;
    rep.budget_usd_per_day = ctx.cfg.budget_usd_per_day;
    // Only the open release is worked on, once any ADR names one (ADR-2612031602 §6).
    // A release view that cannot be read is said, and the pass is not scoped.
    let release = match crate::commands::release::supervisor_view(&probe) {
        Ok(v) => v,
        Err(e) => {
            rep.errors.push(format!(
                "the releases could not be read, so this pass was not kept to the open release: {e}. Run `hexa release status` in the checkout and fix what it reports"
            ));
            sv::ReleaseView::default()
        }
    };
    let items = sv::classify_release_scoped(&readings, &state.history, &ctx.cfg, &release);

    if !dry_run && ctx.cfg.mode == sv::Mode::Dispatch {
        let mut dispatched = 0u32;
        for it in &items {
            if !matches!(it.class, sv::Class::Agent | sv::Class::Record) {
                continue;
            }
            if STOP.load(Ordering::Relaxed) {
                break;
            }
            if it.class == sv::Class::Agent {
                if dispatched >= ctx.cfg.max_dispatch_per_wake {
                    continue;
                }
                dispatched += 1;
            }
            match act(ctx, &mut state, forge.as_deref(), it, &readings) {
                Ok(detail) => {
                    state.history.clear(&it.key);
                    rep.acted.push(Acted {
                        key: it.key.clone(),
                        ok: true,
                        detail,
                    });
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    state.history.failed(&it.key, &msg);
                    rep.acted.push(Acted {
                        key: it.key.clone(),
                        ok: false,
                        detail: msg,
                    });
                }
            }
        }
    }
    // The pass's own probe goes first: it is the pass's scratch, not a worktree
    // the steps below should see.
    drop(_probe_gone);
    // The fixed steps of every pass, after its items (ADR-2612031730 §3, §4).
    if !dry_run {
        for step in sv::pass_steps(&ctx.cfg) {
            if STOP.load(Ordering::Relaxed) {
                break;
            }
            let deadline = Duration::from_secs(ctx.cfg.run_deadline_secs);
            let (key, done) = match step {
                sv::Action::PruneWorktrees => ("worktrees:prune", prune_worktrees(ctx, deadline)),
                other => {
                    rep.errors
                        .push(format!("a pass step this build cannot take: {other:?}"));
                    continue;
                }
            };
            rep.steps.push(match done {
                Ok(detail) => Acted {
                    key: key.into(),
                    ok: true,
                    detail,
                },
                Err(e) => Acted {
                    key: key.into(),
                    ok: false,
                    detail: format!("{e:#}"),
                },
            });
        }
    }
    // Each new thing the person must do, said once; a key that is gone may be said again later.
    let fresh: Vec<String> = sv::news(&items, &state.history)
        .iter()
        .map(|i| format!("{}: {}", i.key, i.why))
        .collect();
    if !dry_run && !fresh.is_empty() {
        let news_json =
            serde_json::to_value(sv::news(&items, &state.history)).unwrap_or(Value::Null);
        notify(ctx, &fresh.join("\n"), &news_json);
        for i in sv::news(&items, &state.history)
            .iter()
            .map(|i| i.key.clone())
            .collect::<Vec<_>>()
        {
            state.history.reported.insert(i);
        }
    }
    let live: std::collections::BTreeSet<&str> = items.iter().map(|i| i.key.as_str()).collect();
    state.history.reported.retain(|k| live.contains(k.as_str()));
    let acted_keys: std::collections::BTreeSet<&str> =
        rep.acted.iter().map(|a| a.key.as_str()).collect();
    rep.skipped = items
        .iter()
        .filter(|i| {
            matches!(i.class, sv::Class::Agent | sv::Class::Record)
                && !acted_keys.contains(i.key.as_str())
        })
        .map(|i| Acted {
            key: i.key.clone(),
            ok: false,
            detail: if dry_run {
                "dry run".into()
            } else if ctx.cfg.mode == sv::Mode::Report {
                "report mode".into()
            } else {
                "not reached this pass".into()
            },
        })
        .collect();
    rep.items = items;
    if !dry_run {
        save_state(&ctx.state_dir, &state)?;
        append_wake(
            &ctx.state_dir,
            &json!({
                "at": chrono::Utc::now().to_rfc3339(), "pass": rep.pass, "trigger": rep.trigger,
                "project": rep.project, "items": rep.items, "actions": rep.acted, "skipped": rep.skipped, "steps": rep.steps,
                "errors": rep.errors, "spent_today_usd": rep.spent_today_usd,
                "flagged_runs": readings.flagged_runs, "budget_alert": readings.budget_alert,
            }),
        )?;
    }
    Ok(rep)
}

fn print_report(r: &PassReport) {
    if r.busy {
        println!(
            "{} another pass is running; this one did nothing",
            "\u{2b21} supervise".cyan().bold()
        );
        return;
    }
    println!(
        "{} pass {} ({}), ${:.2} of ${} today",
        "\u{2b21} supervise".cyan().bold(),
        r.pass,
        r.trigger,
        r.spent_today_usd,
        r.budget_usd_per_day
            .map_or("—".into(), |b| format!("{b:.2}"))
    );
    for a in r.acted.iter().chain(&r.steps) {
        let mark = if a.ok {
            "\u{2713}".green()
        } else {
            "\u{2717}".red()
        };
        println!("  {mark} {}: {}", a.key, a.detail);
    }
    for i in &r.items {
        let tag = match i.class {
            sv::Class::Agent | sv::Class::Record => continue,
            sv::Class::Person => "you",
            sv::Class::Parked => "parked",
            sv::Class::Held => "held",
            sv::Class::Waiting => "waiting",
        };
        let cmd = match &i.action {
            sv::Action::Report { command } => format!(" → {command}"),
            _ => String::new(),
        };
        println!("  · [{tag}] {}: {}{cmd}", i.key, i.why);
    }
    for e in &r.errors {
        println!("  {} {e}", "!".yellow());
    }
}

// ── serve ────────────────────────────────────────────────────────────────────

/// Requests for a pass (SIGUSR1, `hexa supervise wake`) made while no pass ran.
static WAKE: AtomicU64 = AtomicU64::new(0);
/// A request arrived while a pass ran: it is folded into one pass after it.
static WOKEN_DURING: AtomicBool = AtomicBool::new(false);
/// Whether a pass is running; the signal handler reads it to fold a request.
static PASS_RUNNING: AtomicBool = AtomicBool::new(false);
static RELOAD: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
/// The write end of the self-pipe a signal writes to, so the main loop wakes at once.
static SIGNAL_FD: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

extern "C" fn on_signal(sig: libc::c_int) {
    match sig {
        libc::SIGUSR1 => {
            if PASS_RUNNING.load(Ordering::SeqCst) {
                WOKEN_DURING.store(true, Ordering::SeqCst);
            } else {
                WAKE.fetch_add(1, Ordering::SeqCst);
            }
        }
        libc::SIGHUP => RELOAD.store(true, Ordering::SeqCst),
        _ => STOP.store(true, Ordering::SeqCst),
    }
    let fd = SIGNAL_FD.load(Ordering::SeqCst);
    if fd >= 0 {
        // SAFETY: write(2) is async-signal-safe; a full pipe only drops the byte.
        unsafe {
            libc::write(fd, b"x".as_ptr().cast(), 1);
        }
    }
}

/// Install the handlers; returns the read end of the self-pipe.
fn install_signals() -> i32 {
    let mut fds = [-1i32; 2];
    // pipe(2) and fcntl(2), not pipe2: pipe2 is Linux-only, and the release
    // builds for macOS too.
    // SAFETY: pipe(2) fills the two descriptors; fcntl(2) then makes each
    // non-blocking and close-on-exec.
    let piped = unsafe {
        libc::pipe(fds.as_mut_ptr()) == 0
            && fds.iter().all(|&fd| {
                libc::fcntl(
                    fd,
                    libc::F_SETFL,
                    libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK,
                ) == 0
                    && libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) == 0
            })
    };
    if piped {
        SIGNAL_FD.store(fds[1], Ordering::SeqCst);
    }
    let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    // SAFETY: the handler only stores to atomics and writes to a pipe, both async-signal-safe.
    unsafe {
        for s in [libc::SIGUSR1, libc::SIGHUP, libc::SIGTERM, libc::SIGINT] {
            libc::signal(s, handler);
        }
    }
    if piped {
        fds[0]
    } else {
        -1
    }
}

/// Sleep until a signal arrives or `timeout` passes, then drain the pipe.
fn wait_for_signal(fd: i32, timeout: Duration) {
    if fd < 0 {
        std::thread::sleep(timeout);
        return;
    }
    let mut p = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: one pollfd for a descriptor this process owns; then non-blocking reads.
    unsafe {
        libc::poll(&mut p, 1, ms);
        let mut buf = [0u8; 64];
        while libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) > 0 {}
    }
}

/// Tell systemd something (`READY=1`, `WATCHDOG=1`, `STATUS=…`). Without
/// `$NOTIFY_SOCKET` it is not under systemd, and this does nothing.
fn sd_notify(msg: &str) {
    let Ok(path) = std::env::var("NOTIFY_SOCKET") else {
        return;
    };
    let Ok(sock) = std::os::unix::net::UnixDatagram::unbound() else {
        return;
    };
    if let Some(name) = path.strip_prefix('@') {
        #[cfg(target_os = "linux")]
        {
            use std::os::linux::net::SocketAddrExt;
            if let Ok(addr) = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes()) {
                let _ = sock.send_to_addr(msg.as_bytes(), &addr);
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = name;
    } else {
        let _ = sock.send_to(msg.as_bytes(), &path);
    }
}

/// What the remote's refs are now: a change wakes a pass.
fn remote_fingerprint(ctx: &Ctx) -> String {
    git(
        &ctx.root,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            &format!("refs/remotes/{}", ctx.rn()),
        ],
    )
    .text
}

/// What the checkout's own branches and record are now. The supervisor's own
/// branches are left out: its pushes are not news to it.
fn local_fingerprint(ctx: &Ctx) -> String {
    let refs: String = git(
        &ctx.root,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            "refs/heads",
        ],
    )
    .text
    .lines()
    .filter(|l| !l.starts_with("refs/heads/supervise/"))
    .collect::<Vec<_>>()
    .join("\n");
    let head = git(&ctx.root, &["rev-parse", "HEAD"]).text;
    let mut files: Vec<String> = ["docs/adrs", "docs/specs", "docs/workplans"]
        .iter()
        .flat_map(|d| {
            std::fs::read_dir(ctx.root.join(d))
                .into_iter()
                .flatten()
                .flatten()
        })
        .filter_map(|e| {
            Some(format!(
                "{:?}{:?}",
                e.path(),
                e.metadata().ok()?.modified().ok()?
            ))
        })
        .collect();
    files.sort();
    format!("{refs}\n{head}\n{}", files.join(","))
}

/// A local change starts a pass only after this long with no further change (§2).
const QUIET: Duration = Duration::from_secs(30);

/// One project as `serve` watches it.
struct Watched {
    ctx: Ctx,
    local_fp: String,
    remote_fp: String,
    /// When the last local change not yet read by a pass was seen.
    changed_at: Option<Instant>,
}

/// Every project's first read, before `serve` says it is ready: the record must
/// be readable, or systemd hears nothing and the failure is reported (§6).
fn first_read(w: &Watched) -> anyhow::Result<()> {
    let o = hexa(
        &w.ctx,
        &w.ctx.root,
        &["adr", "board", "--json"],
        Duration::from_secs(300),
    );
    if let Err(why) = read_board(&o, &w.ctx.root) {
        anyhow::bail!(
            "the ADR record of {} could not be read: {why}",
            w.ctx.root.display()
        );
    }
    Ok(())
}

fn serve(projects: &[PathBuf], max_passes: Option<u64>) -> anyhow::Result<()> {
    let signal_fd = install_signals();
    let multi = projects.len() > 1;
    let mut watched = Vec::new();
    let named: Vec<Option<&Path>> = if projects.is_empty() {
        vec![None]
    } else {
        projects.iter().map(|p| Some(p.as_path())).collect()
    };
    for p in named {
        let ctx = context_for(p, multi)?;
        std::fs::create_dir_all(&ctx.state_dir)?;
        watched.push(Watched {
            local_fp: local_fingerprint(&ctx),
            remote_fp: remote_fingerprint(&ctx),
            ctx,
            changed_at: None,
        });
    }
    for w in &watched {
        first_read(w)?;
    }
    let pid_dir = state_dir();
    std::fs::create_dir_all(&pid_dir)?;
    std::fs::write(pid_dir.join("pid"), std::process::id().to_string())?;
    for w in watched.iter().filter(|w| w.ctx.state_dir != pid_dir) {
        let _ = std::fs::write(w.ctx.state_dir.join("pid"), std::process::id().to_string());
    }
    sd_notify("READY=1\nSTATUS=waiting for the first pass");
    eprintln!("hexa supervise: serving (pid {})", std::process::id());

    // Half the watchdog interval systemd gave, or every 2 seconds: a ping is one
    // datagram, and nothing at all without NOTIFY_SOCKET.
    let ping_every = std::env::var("WATCHDOG_USEC")
        .ok()
        .and_then(|u| u.parse::<u64>().ok())
        .map_or(Duration::from_secs(2), |u| {
            Duration::from_micros(u / 2).max(Duration::from_millis(100))
        });
    let watched = Arc::new(std::sync::Mutex::new(watched));
    let running = &PASS_RUNNING;
    // Requests beyond the one that starts a pass, made before it could start, are folded too.
    let mut fold_next = false;
    let mut worker: Option<std::thread::JoinHandle<()>> = None;
    let mut next_pass = Instant::now();
    let mut next_fetch = Instant::now();
    let mut next_ping = Instant::now();
    let mut next_look = Instant::now();
    let mut passes = 0u64;
    let mut trigger = String::from("start");
    let deadline_secs = watched
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|w| w.ctx.cfg.run_deadline_secs)
        .max()
        .unwrap_or(2700);
    loop {
        let healthy = !running.load(Ordering::SeqCst)
            || now_secs().saturating_sub(HEARTBEAT.load(Ordering::Relaxed)) < deadline_secs + 60;
        if healthy && Instant::now() >= next_ping {
            sd_notify("WATCHDOG=1");
            next_ping = Instant::now() + ping_every;
        }
        if STOP.load(Ordering::SeqCst) {
            break;
        }
        if !running.load(Ordering::SeqCst) && RELOAD.swap(false, Ordering::SeqCst) {
            let mut ws = watched.lock().unwrap_or_else(|e| e.into_inner());
            for w in ws.iter_mut() {
                match read_config(&w.ctx.root) {
                    Ok(cfg) => w.ctx.cfg = cfg,
                    Err(e) => eprintln!("hexa supervise: kept the old config: {e:#}"),
                }
            }
            sd_notify("STATUS=config reloaded");
        }
        let idle = !running.load(Ordering::SeqCst);
        if idle {
            if let Some(w) = worker.take() {
                let _ = w.join();
                passes += 1;
                if max_passes.is_some_and(|m| passes >= m) {
                    break;
                }
            }
            // A request asks for a pass now; the requests are taken when it starts.
            if fold_next || WOKEN_DURING.load(Ordering::SeqCst) || WAKE.load(Ordering::SeqCst) > 0 {
                next_pass = Instant::now();
                trigger = "SIGUSR1".into();
            }
            let mut ws = watched.lock().unwrap_or_else(|e| e.into_inner());
            if Instant::now() >= next_look {
                next_look = Instant::now() + Duration::from_secs(1);
                for w in ws.iter_mut() {
                    let fp = local_fingerprint(&w.ctx);
                    if fp != w.local_fp {
                        w.local_fp = fp;
                        w.changed_at = Some(Instant::now());
                    }
                }
            }
            if Instant::now() >= next_fetch {
                let every = ws
                    .iter()
                    .map(|w| w.ctx.cfg.fetch_interval_secs)
                    .min()
                    .unwrap_or(600)
                    .max(30);
                next_fetch = Instant::now() + Duration::from_secs(every);
                for w in ws.iter_mut() {
                    if w.ctx.remote.is_some() {
                        let _ = git(&w.ctx.root, &["fetch", "-q", w.ctx.rn()]);
                    }
                    let fp = remote_fingerprint(&w.ctx);
                    if fp != w.remote_fp {
                        w.remote_fp = fp;
                        next_pass = Instant::now();
                        trigger = "remote change".into();
                    }
                }
            }
            if ws
                .iter()
                .any(|w| w.changed_at.is_some_and(|t| t.elapsed() >= QUIET))
                && Instant::now() < next_pass
            {
                next_pass = Instant::now();
                trigger = "local change".into();
            }
            if Instant::now() >= next_pass {
                let interval = ws
                    .iter()
                    .map(|w| w.ctx.cfg.interval_secs)
                    .min()
                    .unwrap_or(3600)
                    .max(60);
                next_pass = Instant::now() + Duration::from_secs(interval);
                // This pass reads everything as it is now: earlier changes are its.
                for w in ws.iter_mut() {
                    w.changed_at = None;
                }
                drop(ws);
                // The first request starts a pass; every later one, during it or
                // before it could start, is one pass after it. Requests are taken
                // only once the pass counts as running, so none falls between.
                let folded =
                    std::mem::take(&mut fold_next) | WOKEN_DURING.swap(false, Ordering::SeqCst);
                running.store(true, Ordering::SeqCst);
                let requests = WAKE.swap(0, Ordering::SeqCst);
                fold_next = !folded && requests > 1;
                HEARTBEAT.store(now_secs(), Ordering::Relaxed);
                let (watched2, running2, why) = (
                    Arc::clone(&watched),
                    &PASS_RUNNING,
                    std::mem::replace(&mut trigger, "interval".into()),
                );
                worker = Some(std::thread::spawn(move || {
                    let ws = watched2.lock().unwrap_or_else(|e| e.into_inner());
                    sd_notify(&format!("STATUS=pass running ({why})"));
                    for w in ws.iter() {
                        let _ = std::env::set_current_dir(&w.ctx.root);
                        match pass(&w.ctx, &why, false) {
                            Ok(r) => {
                                print_report(&r);
                                sd_notify(&format!(
                                    "STATUS=last pass {}: {} acted, {} item(s)",
                                    r.pass,
                                    r.acted.len(),
                                    r.items.len()
                                ));
                            }
                            Err(e) => {
                                eprintln!(
                                    "hexa supervise: the pass of {} failed: {e:#}",
                                    w.ctx.root.display()
                                );
                                sd_notify(&format!("STATUS=last pass failed: {e}"));
                            }
                        }
                    }
                    running2.store(false, Ordering::SeqCst);
                    let fd = SIGNAL_FD.load(Ordering::SeqCst);
                    if fd >= 0 {
                        // SAFETY: one byte to this process's own pipe, to wake the main loop.
                        unsafe {
                            libc::write(fd, b"x".as_ptr().cast(), 1);
                        }
                    }
                }));
            }
        }
        let until_ping = next_ping.saturating_duration_since(Instant::now());
        wait_for_signal(signal_fd, until_ping.min(Duration::from_millis(500)));
    }
    sd_notify("STOPPING=1");
    if let Some(w) = worker.take() {
        let _ = w.join();
    }
    let _ = std::fs::remove_file(pid_dir.join("pid"));
    for w in watched.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        let _ = std::fs::remove_file(w.ctx.state_dir.join("pid"));
    }
    eprintln!("hexa supervise: stopped");
    Ok(())
}

// ── status, wake, install ───────────────────────────────────────────────────

fn status(json_out: bool, unpark: Option<String>) -> anyhow::Result<()> {
    let dir = state_dir();
    let mut st = load_state(&dir)?;
    if let Some(key) = unpark {
        let _lock = PassLock::try_take(&dir)?
            .ok_or_else(|| anyhow::anyhow!("a pass is running; try again when it ends"))?;
        let undeclined = key
            .strip_suffix(":declined")
            .is_some_and(|adr| st.declined.remove(adr));
        if st.history.attempts.remove(&key).is_none() && !undeclined {
            anyhow::bail!("{key} is not parked, failing or declined");
        }
        st.history.reported.remove(&key);
        save_state(&dir, &st)?;
        println!("{key} will be tried on the next pass");
        return Ok(());
    }
    let last = std::fs::read_to_string(dir.join("wakes.jsonl"))
        .ok()
        .and_then(|t| {
            t.lines()
                .rev()
                .find(|l| l.contains("\"pass\""))
                .map(str::to_string)
        });
    let pid = std::fs::read_to_string(dir.join("pid"))
        .ok()
        .map(|s| s.trim().to_string());
    let parked: Vec<(&String, &sv::Attempts)> = st.history.attempts.iter().collect();
    // Running means the pid in the file is a live process; the files say the rest.
    let running = pid
        .as_deref()
        .and_then(|p| p.parse::<i32>().ok())
        // SAFETY: kill(2) with signal 0 only asks whether the process exists.
        .is_some_and(|p| unsafe { libc::kill(p, 0) } == 0);
    let last: Option<Value> = last.and_then(|l| serde_json::from_str::<Value>(&l).ok());
    if json_out {
        let at = last
            .as_ref()
            .and_then(|l| l.get("at"))
            .cloned()
            .unwrap_or(Value::Null);
        // Per ADR: what is left, who it waits on, its pull request, when last touched.
        let mut adrs: BTreeMap<String, Value> = BTreeMap::new();
        for it in last
            .as_ref()
            .and_then(|l| l.get("items"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(adr) = it.get("adr").and_then(Value::as_str) else {
                continue;
            };
            let class = it.get("class").and_then(Value::as_str).unwrap_or("");
            let waits_on = match class {
                "person" | "parked" => "you",
                "held" => "another task",
                "waiting" => "the supervisor, after a back-off",
                _ => "the supervisor",
            };
            let pr = st
                .branches
                .get(&sv::branch_for(adr))
                .map(|t| json!({ "number": t.number, "url": t.url }));
            let e = adrs.entry(adr.to_string()).or_insert_with(|| {
                json!({ "adr": adr, "left": [], "waits_on": waits_on, "pull_request": pr, "last_touched": at })
            });
            if let Some(left) = e.get_mut("left").and_then(Value::as_array_mut) {
                left.push(json!({ "key": it.get("key"), "class": class, "why": it.get("why") }));
            }
            if waits_on == "you" {
                e["waits_on"] = json!("you");
            }
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "adrs": adrs.into_values().collect::<Vec<_>>(),
                "service": { "running": running, "pid": pid, "state": if running { "running" } else { "not running" } },
                "state_dir": dir.display().to_string(), "pass": st.history.pass,
                "attempts": st.history.attempts, "branches": st.branches,
                "last": last,
            }))?
        );
        return Ok(());
    }
    println!(
        "{} pass {} · state in {}",
        "\u{2b21} supervise".cyan().bold(),
        st.history.pass,
        dir.display()
    );
    println!(
        "  serving: {}",
        match (&pid, running) {
            (Some(p), true) => format!("pid {p}"),
            (Some(p), false) => format!("no (pid {p} in the file is not running)"),
            (None, _) => "no".into(),
        }
    );
    for (k, a) in parked {
        println!(
            "  {} {k}: {} failure(s); last: {}",
            "!".yellow(),
            a.count,
            a.last_error
        );
    }
    for (b, t) in &st.branches {
        println!(
            "  {b}: {} {}",
            t.number
                .map_or("no pull request".into(), |n| format!("#{n}")),
            t.url.clone().unwrap_or_default()
        );
    }
    Ok(())
}

fn wake() -> anyhow::Result<()> {
    let dir = state_dir();
    let pid: i32 = std::fs::read_to_string(dir.join("pid"))
        .map_err(|_| {
            anyhow::anyhow!(
                "no supervisor is serving (no pid file in {})",
                dir.display()
            )
        })?
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("the pid file in {} does not hold a number", dir.display()))?;
    // SAFETY: kill(2) with a pid read from the supervisor's own pid file.
    if unsafe { libc::kill(pid, libc::SIGUSR1) } != 0 {
        anyhow::bail!("pid {pid} is not running; the pid file is stale");
    }
    println!("asked pid {pid} for a pass");
    Ok(())
}

fn unit_path() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config")
        });
    base.join("systemd/user").join(UNIT_NAME)
}

fn install(enable: bool, dry_run: bool) -> anyhow::Result<()> {
    let ctx = context_for(None, false)?;
    let unit = sv::unit_file(&ctx.exe.to_string_lossy(), &ctx.root.to_string_lossy());
    let path = unit_path();
    if dry_run {
        println!("# would write {}\n{unit}", path.display());
        return Ok(());
    }
    std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
    std::fs::write(&path, &unit)?;
    println!("wrote {}", path.display());
    if enable {
        for args in [
            &["--user", "daemon-reload"][..],
            &["--user", "enable", "--now", UNIT_NAME][..],
        ] {
            let o = run_in(
                &ctx.root,
                Command::new("systemctl").args(args),
                Duration::from_secs(60),
            );
            if !o.ok {
                anyhow::bail!("systemctl {}: {}", args.join(" "), o.text.trim());
            }
        }
        println!("started {UNIT_NAME}; `journalctl --user -u {UNIT_NAME} -f` follows it");
    } else {
        println!("start it with: systemctl --user daemon-reload && systemctl --user enable --now {UNIT_NAME}");
    }
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "<user>".into());
    println!("to keep it running while you are logged out: loginctl enable-linger {user}");
    Ok(())
}

fn uninstall(dry_run: bool) -> anyhow::Result<()> {
    let path = unit_path();
    if dry_run {
        println!("would stop {UNIT_NAME} and remove {}", path.display());
        return Ok(());
    }
    let _ = Command::new("systemctl")
        .args(["--user", "disable", "--now", UNIT_NAME])
        .status();
    match std::fs::remove_file(&path) {
        Ok(()) => println!("removed {}", path.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            println!("{} was not installed", path.display())
        }
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

pub async fn run(action: SuperviseAction) -> anyhow::Result<()> {
    // The forge's HTTP client keeps its own runtime: everything here runs off the async one.
    let r = tokio::task::spawn_blocking(move || run_blocking(action))
        .await
        .map_err(|e| anyhow::anyhow!("the supervisor stopped: {e}"))?;
    let Err(e) = r else { return Ok(()) };
    // Every failure is one JSON object a caller can act on (§1).
    let (code, hint, field, retryable, exit, person) = match e.downcast_ref::<SvError>() {
        Some(s) => (
            s.code,
            s.hint.clone(),
            s.field,
            s.retryable,
            s.exit,
            s.person.clone(),
        ),
        None => ("supervise_failed", String::new(), None, false, 1, None),
    };
    let mut v = json!({
        "ok": false, "code": code, "message": format!("{e:#}"), "hint": hint, "field": field, "retryable": retryable,
    });
    if let Some(p) = person {
        v["person"] = serde_json::to_value(p).unwrap_or(Value::Null);
    }
    eprintln!("Error: {e:#}");
    eprintln!("{v}");
    std::process::exit(exit);
}

fn run_blocking(action: SuperviseAction) -> anyhow::Result<()> {
    match action {
        SuperviseAction::Run {
            projects,
            json: as_json,
            dry_run,
        } => {
            let multi = projects.len() > 1;
            let named: Vec<Option<&Path>> = if projects.is_empty() {
                vec![None]
            } else {
                projects.iter().map(|p| Some(p.as_path())).collect()
            };
            let mut failed = false;
            for p in named {
                let ctx = context_for(p, multi)?;
                let r = pass(&ctx, if dry_run { "dry-run" } else { "run" }, dry_run)?;
                if as_json {
                    println!("{}", serde_json::to_string(&r)?);
                } else {
                    print_report(&r);
                }
                failed |= r.acted.iter().any(|a| !a.ok);
            }
            if failed {
                std::process::exit(2);
            }
            Ok(())
        }
        SuperviseAction::Serve {
            projects,
            max_passes,
        } => serve(&projects, max_passes),
        SuperviseAction::Status { json, unpark } => status(json, unpark),
        SuperviseAction::Wake => wake(),
        SuperviseAction::Install { enable, dry_run } => install(enable, dry_run),
        SuperviseAction::Uninstall { dry_run } => uninstall(dry_run),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_the_last_gate_sections_first_command() {
        assert_eq!(
            gate_of("## Gate\n\n`false`\n\n## Gate (again)\n\n`cargo test` then `x`\n").as_deref(),
            Some("cargo test")
        );
        assert_eq!(
            gate_of("**Gates**, shown failing against `19b3487`:\n- `make check`").as_deref(),
            Some("make check")
        );
        assert_eq!(gate_of("nothing"), None);
    }

    #[test]
    fn a_built_line_goes_under_the_status() {
        let t = insert_built_line(
            "# A\n\n**Status:** Accepted\n\nBody\n",
            "**Built:** all on 2026-11-28.",
        );
        assert!(
            t.contains("**Status:** Accepted\n\n**Built:** all on 2026-11-28.\n\nBody"),
            "{t}"
        );
        let t = insert_built_line(
            "**Status:** Accepted\n**Date:** x\n\nBody\n",
            "**Built:** a.",
        );
        assert!(t.contains("**Date:** x\n\n**Built:** a.\n\nBody"), "{t}");
    }

    #[test]
    fn legacy_is_before_the_spec_rule() {
        assert!(is_legacy("ADR-2609121400"));
        assert!(!is_legacy("ADR-2610221540"));
        assert!(!is_legacy(&format!("ADR-{}", "2611282245")));
    }
}
