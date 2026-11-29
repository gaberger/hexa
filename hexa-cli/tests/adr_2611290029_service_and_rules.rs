//! ADR-2611290029, the service and the rules: `hexa supervise install` and
//! the user unit (§7), READY, the watchdog and a graceful stop (§7), the
//! default config (§7), managed mode's token and settings (§10), and the
//! agent rules that name the supervisor as the one exception (§12).
//!
//! Written from the accepted spec and the ADR, not from the implementation.
//! Fixture ADR ids are assembled at run time: the citation checker scans
//! source, and a literal id here would claim a decision exists.

use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hexa_core::ports::supervisor::{Config, Delegation, Mode};
use serde_json::{json, Value};

const OK: &str = "echo 'test result: ok. 1 passed; 0 failed'";
const TOKEN: &str = "tok-supervise-0123456789abcdef";
const MARK: &str = "managed-was-here";

fn hexa() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_hexa"))
}

fn id(n: u32) -> String {
    format!("ADR-{}", 2701010000 + n)
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// A case this machine cannot run: reported here, a failure under `HEXA_NO_SKIP`.
fn skip(why: &str) {
    if std::env::var_os("HEXA_NO_SKIP").is_some() {
        panic!("not proven here: {why}");
    }
    eprintln!("skipping: {why}");
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

fn sh(dir: &Path, cmd: &str, args: &[&str]) -> String {
    let o = Command::new(cmd)
        .args(args)
        .current_dir(dir)
        .output()
        .expect(cmd);
    assert!(
        o.status.success(),
        "{cmd} {args:?} in {}: {}{}",
        dir.display(),
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn git(dir: &Path, args: &[&str]) -> String {
    sh(dir, "git", args)
}

fn write_exe(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Every file under `d`, recursively.
fn files_under(d: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(d) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(files_under(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

/// The text of every readable file under `d`.
fn text_under(d: &Path) -> String {
    files_under(d)
        .iter()
        .filter_map(|p| std::fs::read(p).ok())
        .map(|b| String::from_utf8_lossy(&b).to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

// ── The throwaway project ───────────────────────────────────────────────────

/// A project with one accepted ADR whose spec is accepted and sealed, whose
/// workplan has one open step naming `notes.txt`: work the supervisor
/// dispatches. A bare repository is its remote; the model is a stub that
/// appends a line to `calls` each time it is asked, and sleeps first while
/// the file `slow` exists.
struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    work: PathBuf,
}

fn adr_text(n: u32, gate: &str) -> String {
    let i = id(n);
    format!(
        "---\nid: {i}\nstatus: accepted\ndate: 2026-11-20\n---\n# {i}: Decision {n}\n\n**Status:** Accepted\n**Date:** 2026-11-20\n**Drivers:** gary, 2026-11-28: \"please build decision {n} now\".\n\n## Decision\n\n1. **The thing.** It does the thing.\n\n## Gate\n\n`{gate}`\n"
    )
}

fn spec_json(n: u32) -> String {
    let i = id(n);
    serde_json::to_string_pretty(&json!({
        "adr": i, "feature": format!("f{n}"), "description": "d",
        "specs": [
            {"id": "S01", "decision": ["§1"], "kind": "example", "description": "it works", "given": "g", "when": "w", "then": "t", "test": format!("tests/t{n}.rs::s01_works")},
            {"id": "S02", "decision": ["§1"], "kind": "negative", "description": "it refuses", "given": "g", "when": "w", "then": "t", "test": format!("tests/t{n}.rs::s02_refuses")},
        ]
    }))
    .unwrap()
}

impl Fx {
    /// `gate` is given the fixture's root and returns the ADR's gate command.
    /// With `seed` false the project has no ADR at all.
    fn new(supervise: Value, seed: bool, gate: &dyn Fn(&Path) -> String) -> Fx {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        std::fs::create_dir_all(root.join("home/.hexa")).unwrap();
        std::fs::create_dir_all(root.join("state")).unwrap();
        write_exe(
            &root.join("stub.sh"),
            &format!(
                "#!/bin/sh\ncat >/dev/null\necho call >> '{calls}'\nif [ -f '{slow}' ]; then sleep 40; fi\nprintf 'MODE: append\\n```\\nworld\\n```\\n'\n",
                calls = root.join("calls").display(),
                slow = root.join("slow").display(),
            ),
        );
        let bare = root.join("remote.git");
        git(
            &root,
            &[
                "init",
                "-q",
                "--bare",
                "-b",
                "main",
                &bare.to_string_lossy(),
            ],
        );
        let work = root.join("work");
        git(
            &root,
            &["init", "-q", "-b", "main", &work.to_string_lossy()],
        );
        git(&work, &["config", "user.name", "person"]);
        git(&work, &["config", "user.email", "person@example.com"]);
        for d in [
            "docs/adrs",
            "docs/specs",
            "docs/workplans",
            "tests",
            ".hexa",
        ] {
            std::fs::create_dir_all(work.join(d)).unwrap();
        }
        std::fs::write(
            work.join("Cargo.toml"),
            "[package]\nname = \"fx\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(work.join("notes.txt"), "hello\n").unwrap();
        std::fs::write(work.join("founding-goals.md"), "# Goals\n").unwrap();
        std::fs::write(work.join(".gitignore"), "/target\n").unwrap();
        std::fs::write(work.join("docs/adrs/.keep"), "").unwrap();
        let n = 3;
        if seed {
            let i = id(n);
            std::fs::write(
                work.join(format!("docs/adrs/{i}-decision.md")),
                adr_text(n, &gate(&root)),
            )
            .unwrap();
            std::fs::write(work.join(format!("docs/specs/{i}.json")), spec_json(n)).unwrap();
            std::fs::write(
                work.join(format!("tests/t{n}.rs")),
                "#[test]\nfn s01_works() {}\n#[test]\nfn s02_refuses() {}\n",
            )
            .unwrap();
            std::fs::write(
                work.join(format!("docs/workplans/wp{n}.json")),
                json!({"id": format!("wp{n}"), "adr": i, "status": "active", "steps": [{"id": "s1", "description": "build it", "files": ["notes.txt"], "status": "pending"}]}).to_string(),
            )
            .unwrap();
        }
        std::fs::write(
            work.join(".hexa/project.json"),
            serde_json::to_string_pretty(&json!({"supervise": supervise, "gate": {"full": OK}}))
                .unwrap(),
        )
        .unwrap();
        git(&work, &["add", "-A"]);
        git(&work, &["commit", "-qm", "seed"]);
        let fx = Fx {
            _tmp: tmp,
            root,
            work: work.clone(),
        };
        if seed {
            let i = id(n);
            let o = fx
                .cmd(&["spec", "accept", &i, "--by", "person"])
                .output()
                .unwrap();
            assert!(o.status.success(), "spec accept: {}", out_text(&o));
            let o = fx.cmd(&["spec", "seal", &i]).output().unwrap();
            assert!(o.status.success(), "spec seal: {}", out_text(&o));
            git(&work, &["add", "-A"]);
            git(
                &work,
                &["commit", "-qm", "accept and seal", "--allow-empty"],
            );
        }
        git(&work, &["remote", "add", "origin", &bare.to_string_lossy()]);
        git(&work, &["push", "-q", "origin", "main"]);
        git(&work, &["remote", "set-head", "origin", "main"]);
        fx
    }

    fn state(&self) -> PathBuf {
        self.root.join("state")
    }

    fn key(&self) -> String {
        format!("{}:dispatch", id(3))
    }

    /// `hexa` in the work tree, isolated from this machine's settings.
    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(hexa());
        c.args(args)
            .current_dir(&self.work)
            .env("HOME", self.root.join("home"))
            .env("HEXA_HOME", self.root.join("home/.hexa"))
            .env("HEXA_SUPERVISE_STATE", self.state())
            .env("HEXA_COMPLETION_COMMAND", self.root.join("stub.sh"))
            .env("CARGO_TARGET_DIR", self.root.join("target"))
            .env("NO_COLOR", "1")
            .env("GIT_AUTHOR_NAME", "person")
            .env("GIT_AUTHOR_EMAIL", "person@example.com")
            .env("GIT_COMMITTER_NAME", "person")
            .env("GIT_COMMITTER_EMAIL", "person@example.com")
            .stdin(Stdio::null());
        for v in [
            "NOTIFY_SOCKET",
            "WATCHDOG_USEC",
            "WATCHDOG_PID",
            "XDG_CONFIG_HOME",
            "CREDENTIALS_DIRECTORY",
            "STATE_DIRECTORY",
            "HEXA_STATE_DIR",
            "HEXA_MANAGED",
            "HEXA_MANAGED_URL",
            "HEXA_MANAGED_TIERS",
            "HEXA_MANAGED_TOKEN_FD",
            "HEXA_MANAGED_DEADLINE",
            "HEXA_MANAGED_DELEGATE",
        ] {
            c.env_remove(v);
        }
        c
    }

    /// The model calls the stub has answered (or started to).
    fn calls(&self) -> usize {
        std::fs::read_to_string(self.root.join("calls"))
            .unwrap_or_default()
            .lines()
            .count()
    }

    fn wakes(&self) -> String {
        std::fs::read_to_string(self.state().join("wakes.jsonl")).unwrap_or_default()
    }
}

fn out_text(o: &std::process::Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

/// The last JSON object a `supervise run --json` printed.
fn report(o: &std::process::Output) -> Value {
    let out = out_text(o);
    let line = out
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('{'))
        .unwrap_or_else(|| panic!("no JSON report:\n{out}"));
    serde_json::from_str(line.trim()).unwrap_or_else(|e| panic!("{e}: {line}"))
}

fn acted<'a>(r: &'a Value, key: &str) -> Option<&'a Value> {
    r["acted"].as_array()?.iter().find(|i| i["key"] == key)
}

fn item<'a>(r: &'a Value, key: &str) -> Option<&'a Value> {
    r["items"].as_array()?.iter().find(|i| i["key"] == key)
}

/// One record the gate wrote: how often the edit's marker is in notes.txt,
/// the environment it ran in, and where its open descriptors point.
struct GateRecord {
    marked: u32,
    env: Vec<(String, String)>,
    text: String,
}

impl GateRecord {
    fn var(&self, k: &str) -> Option<&str> {
        self.env
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
    }
}

/// A gate that records its own view, then passes once `marker` is in notes.txt.
fn recording_gate(log: &Path, marker: &str) -> String {
    format!(
        "{{ echo \"=== $(grep -c {marker} notes.txt)\"; env; ls -l /proc/self/fd; }} >> '{}' 2>&1; grep -q {marker} notes.txt && {OK}",
        log.display()
    )
}

fn gate_records(log: &Path) -> Vec<GateRecord> {
    let text = std::fs::read_to_string(log).unwrap_or_default();
    let mut out = Vec::new();
    for chunk in text.split("=== ").skip(1) {
        let mut lines = chunk.lines();
        let marked = lines
            .next()
            .and_then(|l| l.trim().parse().ok())
            .unwrap_or(0);
        let env = chunk
            .lines()
            .skip(1)
            .filter_map(|l| l.split_once('='))
            .filter(|(k, _)| {
                !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        out.push(GateRecord {
            marked,
            env,
            text: chunk.to_string(),
        });
    }
    out
}

/// Untracked or ignored files under `.hexa/` in a checkout.
fn hexa_dir_untracked(dir: &Path) -> Vec<String> {
    let o = Command::new("git")
        .args([
            "status",
            "--porcelain",
            "--ignored",
            "--untracked-files=all",
            "--",
            ".hexa",
        ])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

fn worktrees(main: &Path) -> Vec<PathBuf> {
    git(main, &["worktree", "list", "--porcelain"])
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .map(PathBuf::from)
        .collect()
}

// ── systemd's side of the conversation ─────────────────────────────────────

/// Every datagram sent to a bound notify socket, with when it arrived.
struct Notify {
    path: PathBuf,
    got: Arc<Mutex<Vec<(Instant, String)>>>,
    stop: Arc<AtomicBool>,
}

impl Notify {
    fn new(path: PathBuf) -> Notify {
        let sock = UnixDatagram::bind(&path).unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let got = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (g, s) = (Arc::clone(&got), Arc::clone(&stop));
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while !s.load(Ordering::SeqCst) {
                if let Ok(n) = sock.recv(&mut buf) {
                    let m = String::from_utf8_lossy(&buf[..n]).to_string();
                    g.lock().unwrap().push((Instant::now(), m));
                }
            }
        });
        Notify { path, got, stop }
    }

    /// When each line starting with `want` arrived.
    fn times(&self, want: &str) -> Vec<Instant> {
        self.got
            .lock()
            .unwrap()
            .iter()
            .flat_map(|(t, m)| {
                m.lines()
                    .filter(|l| l.starts_with(want))
                    .map(|_| *t)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn text(&self) -> String {
        self.got
            .lock()
            .unwrap()
            .iter()
            .map(|(_, m)| m.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Drop for Notify {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

/// A child killed if the test ends while it runs.
struct Running(Child);

impl Running {
    fn pid(&self) -> i32 {
        self.0.id() as i32
    }

    fn signal(&self, sig: i32) {
        // SAFETY: kill(2) on a child this test spawned.
        unsafe { libc::kill(self.pid(), sig) };
    }

    fn wait_exit(&mut self, secs: u64) -> Option<ExitStatus> {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if let Ok(Some(s)) = self.0.try_wait() {
                return Some(s);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        None
    }

    fn stop(&mut self) {
        self.signal(libc::SIGTERM);
        if self.wait_exit(60).is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for(secs: u64, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

fn base_config() -> Value {
    json!({
        "do_args": ["--fast", "--model", "stub"],
        "max_gates_per_wake": 20,
        "push": false,
        "open_pr": false,
        "interval_secs": 3600,
        "fetch_interval_secs": 3600
    })
}

// ── §7: install and the user unit ───────────────────────────────────────────

/// A directory of fake `systemctl` and `loginctl` that record each call.
fn fake_tools(root: &Path) -> (PathBuf, PathBuf) {
    let bin = root.join("fakebin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = root.join("tool-calls");
    for tool in ["systemctl", "loginctl"] {
        write_exe(
            &bin.join(tool),
            &format!(
                "#!/bin/sh\necho \"{tool} $*\" >> '{}'\nexit 0\n",
                log.display()
            ),
        );
    }
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    (PathBuf::from(path), log)
}

fn service_section(unit: &str) -> Vec<String> {
    let mut in_service = false;
    let mut out = Vec::new();
    for l in unit.lines().map(str::trim) {
        if l.starts_with('[') {
            in_service = l == "[Service]";
            continue;
        }
        if in_service && !l.is_empty() && !l.starts_with('#') {
            out.push(l.to_string());
        }
    }
    out
}

#[test]
fn s39_install_writes_a_notify_typed_watched_restarting_user_unit() {
    let fx = Fx::new(base_config(), false, &|_| String::new());
    let o = fx.cmd(&["supervise", "install"]).output().unwrap();
    let out = out_text(&o);
    assert!(o.status.success(), "install: {out}");
    let unit_path = fx
        .root
        .join("home/.config/systemd/user/hexa-supervise.service");
    let unit = std::fs::read_to_string(&unit_path)
        .unwrap_or_else(|e| panic!("{}: {e}\n{out}", unit_path.display()));
    let service = service_section(&unit);
    for want in [
        "Type=notify",
        "Restart=always",
        "WatchdogSec=5min",
        "RuntimeMaxSec=1d",
        "KillMode=mixed",
        "StateDirectory=hexa-supervise",
    ] {
        assert!(
            service.iter().any(|l| l == want),
            "[Service] has no `{want}`:\n{unit}"
        );
    }
    let exec = service
        .iter()
        .find_map(|l| l.strip_prefix("ExecStart="))
        .unwrap_or_else(|| panic!("no ExecStart:\n{unit}"));
    let prog = exec
        .strip_suffix(" supervise serve")
        .unwrap_or_else(|| panic!("ExecStart is not `<hexa> supervise serve`: {exec}"));
    assert_eq!(
        Path::new(prog).file_name().and_then(|f| f.to_str()),
        Some("hexa"),
        "ExecStart runs hexa: {exec}"
    );
    assert!(
        prog.starts_with('/') || prog.starts_with("%h/"),
        "ExecStart names hexa by an absolute path: {exec}"
    );

    // The lines that enable it are printed.
    assert!(
        out.lines().any(|l| l.contains("systemctl --user")
            && l.contains("enable")
            && l.contains("hexa-supervise")),
        "the systemctl line that enables the unit is printed:\n{out}"
    );
    let linger = out
        .split("loginctl enable-linger ")
        .nth(1)
        .unwrap_or_else(|| panic!("no `loginctl enable-linger <user>` line:\n{out}"));
    let user: String = linger
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '"' && *c != '\\' && *c != ',')
        .collect();
    assert!(
        !user.is_empty() && !user.starts_with('-'),
        "enable-linger names a user:\n{out}"
    );
}

#[test]
fn s40_install_runs_nothing_without_enable() {
    let fx = Fx::new(base_config(), false, &|_| String::new());
    let (path, log) = fake_tools(&fx.root);
    let o = fx
        .cmd(&["supervise", "install"])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert!(o.status.success(), "install: {}", out_text(&o));
    assert!(
        fx.root
            .join("home/.config/systemd/user/hexa-supervise.service")
            .exists(),
        "install wrote the unit: {}",
        out_text(&o)
    );
    let calls = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(
        calls.is_empty(),
        "install without --enable ran systemctl or loginctl: {calls}"
    );

    // The fakes do intercept: with --enable, systemctl is run, and is seen.
    let fx2 = Fx::new(base_config(), false, &|_| String::new());
    let (path2, log2) = fake_tools(&fx2.root);
    let o = fx2
        .cmd(&["supervise", "install", "--enable"])
        .env("PATH", &path2)
        .output()
        .unwrap();
    assert!(o.status.success(), "install --enable: {}", out_text(&o));
    let calls2 = std::fs::read_to_string(&log2).unwrap_or_default();
    assert!(
        calls2.lines().any(|l| l.starts_with("systemctl ")),
        "with --enable systemctl runs (the fake would have seen it): {calls2:?}"
    );
}

// ── §7: ready, the watchdog and a graceful stop ─────────────────────────────

#[test]
fn s41_ready_after_the_first_read_watchdog_from_the_main_loop_graceful_stop() {
    let mut cfg = base_config();
    cfg["max_attempts"] = json!(1);
    let fx = Fx::new(cfg, true, &|_| format!("grep -q world notes.txt && {OK}"));
    // The model answers slowly: the run is in flight while the test watches.
    std::fs::write(fx.root.join("slow"), "").unwrap();
    let notify = Notify::new(fx.root.join("notify.sock"));
    let child = fx
        .cmd(&["supervise", "serve"])
        .env("NOTIFY_SOCKET", &notify.path)
        .env("WATCHDOG_USEC", "4000000")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut serve = Running(child);

    assert!(
        wait_for(180, || fx.calls() >= 1),
        "a run starts and asks the model; notify: {}\nwakes: {}",
        notify.text(),
        fx.wakes()
    );
    let in_flight = Instant::now();
    let ready = notify.times("READY=1");
    assert_eq!(
        ready.len(),
        1,
        "READY=1 is sent once the first read succeeded, before the run: {}",
        notify.text()
    );
    std::thread::sleep(Duration::from_secs(12));
    assert!(
        serve.0.try_wait().unwrap().is_none(),
        "serve is still up while its run is in flight"
    );
    let pings = notify
        .times("WATCHDOG=1")
        .into_iter()
        .filter(|t| *t > in_flight)
        .count();
    assert!(
        pings >= 2,
        "WATCHDOG=1 keeps coming while the run is in flight ({pings} in 12s): {}",
        notify.text()
    );

    serve.signal(libc::SIGTERM);
    let status = serve
        .wait_exit(150)
        .unwrap_or_else(|| panic!("serve did not exit after SIGTERM: {}", notify.text()));
    assert!(
        status.code().is_some(),
        "serve exits on its own after SIGTERM, not by a signal: {status:?}"
    );
    assert_eq!(
        notify.times("READY=1").len(),
        1,
        "READY=1 is sent once: {}",
        notify.text()
    );
    assert_eq!(
        fx.calls(),
        1,
        "after SIGTERM no new step is taken (no further model call)"
    );
    let state = text_under(&fx.state());
    assert!(
        state.contains("interrupted"),
        "the stopped attempt is recorded as interrupted: {state}"
    );

    // Not a failure: with max_attempts 1 a failed attempt would park the item.
    std::fs::remove_file(fx.root.join("slow")).unwrap();
    let o = fx.cmd(&["supervise", "run", "--json"]).output().unwrap();
    let r = report(&o);
    assert!(
        acted(&r, &fx.key()).is_some(),
        "the interrupted attempt counted no failure: the item is tried again: {r}"
    );
    let parked = item(&r, &fx.key())
        .map(|i| i.to_string().contains("parked"))
        .unwrap_or(false);
    assert!(!parked, "the item is not parked: {r}");
}

#[test]
fn s42_not_ready_if_the_first_read_fails() {
    // Positive evidence first: a healthy project says READY.
    let fx = Fx::new(base_config(), false, &|_| String::new());
    {
        let notify = Notify::new(fx.root.join("notify-ok.sock"));
        let child = fx
            .cmd(&["supervise", "serve"])
            .env("NOTIFY_SOCKET", &notify.path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut serve = Running(child);
        assert!(
            wait_for(60, || !notify.times("READY=1").is_empty()),
            "a readable project is READY: {}",
            notify.text()
        );
        serve.stop();
    }

    // The record cannot be read: its ADR directory is not a directory, or its git is broken.
    let broken_adrs = fx;
    std::fs::remove_dir_all(broken_adrs.work.join("docs/adrs")).unwrap();
    std::fs::write(broken_adrs.work.join("docs/adrs"), "not a directory\n").unwrap();
    let broken_git = Fx::new(base_config(), false, &|_| String::new());
    std::fs::write(broken_git.work.join(".git/HEAD"), "not a ref at all\n").unwrap();

    for (what, fx) in [
        ("docs/adrs unreadable", &broken_adrs),
        ("git unreadable", &broken_git),
    ] {
        let state = fx.root.join(format!("state-{}", what.len()));
        let notify = Notify::new(fx.root.join(format!("notify-{}.sock", what.len())));
        let errf = fx.root.join(format!("serve-{}.err", what.len()));
        let child = fx
            .cmd(&["supervise", "serve"])
            .env("HEXA_SUPERVISE_STATE", &state)
            .env("NOTIFY_SOCKET", &notify.path)
            .stdout(Stdio::from(
                std::fs::File::create(fx.root.join("serve.out")).unwrap(),
            ))
            .stderr(Stdio::from(std::fs::File::create(&errf).unwrap()))
            .spawn()
            .unwrap();
        let mut serve = Running(child);
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end && serve.0.try_wait().unwrap().is_none() {
            std::thread::sleep(Duration::from_millis(200));
        }
        assert!(
            notify.times("READY=1").is_empty(),
            "{what}: READY=1 must not be sent: {}",
            notify.text()
        );
        serve.stop();
        let reported = format!(
            "{}\n{}\n{}\n{}",
            std::fs::read_to_string(&errf).unwrap_or_default(),
            std::fs::read_to_string(fx.root.join("serve.out")).unwrap_or_default(),
            notify.text(),
            std::fs::read_to_string(state.join("wakes.jsonl")).unwrap_or_default()
        )
        .to_lowercase();
        assert!(
            ["fail", "error", "cannot", "could not", "unreadable"]
                .iter()
                .any(|w| reported.contains(w)),
            "{what}: the failure is reported: {reported}"
        );
    }
}

// ── §7: the default config ──────────────────────────────────────────────────

#[test]
fn s43_an_absent_supervise_section_is_the_default_config() {
    // `.hexa/project.json` with no `supervise` section: the section reads as empty.
    let project = json!({"gate": {"full": OK}, "inference": {}});
    let section = project
        .get("supervise")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let c: Config = serde_json::from_value(section).expect("an absent section parses");
    assert_eq!(c.mode, Mode::Dispatch, "dispatch mode");
    assert!(c.push, "push on");
    assert!(c.open_pr, "open_pr on");
    assert_eq!(c.budget_usd_per_day, Some(100.0), "a $100/day budget");
    assert_eq!(c.max_attempts, 3);
    assert_eq!(c.stale_warn_days, 21);
    assert_eq!(c.branch_grace_days, 7);
    assert_eq!(c.merge_min_approvals, 0, "0 approvals");
    let every_on = Delegation {
        merge: true,
        complete_adr: true,
        accept_adr: true,
        accept_spec: true,
        amend_sealed_test: true,
        delete_own_branch: true,
    };
    assert_eq!(c.delegate, every_on, "every switch on");
    assert_eq!(c, Config::default(), "the absent section is the default");

    // Only `delegate.merge_own_prs: false`: only merging is off.
    let c: Config =
        serde_json::from_value(json!({"delegate": {"merge_own_prs": false}})).expect("parses");
    assert_eq!(
        c.delegate,
        Delegation {
            merge: false,
            ..every_on.clone()
        },
        "merge_own_prs: false turns merging off and nothing else"
    );
    assert_eq!(
        Config {
            delegate: every_on,
            ..c.clone()
        },
        Config::default(),
        "every other setting keeps its default"
    );
}

// ── §10: managed mode ───────────────────────────────────────────────────────

#[derive(Clone, Debug)]
struct Seen {
    path: String,
    headers: Vec<(String, String)>,
}

/// A loopback stand-in for the harness's model proxy: answers every request
/// with an edit that appends `MARK`, and records what it was sent.
struct Proxy {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Proxy {
    fn start() -> Proxy {
        use std::io::{BufRead, BufReader, Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = Arc::clone(&seen);
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let s = Arc::clone(&s);
                std::thread::spawn(move || {
                    let mut r = BufReader::new(c.try_clone().unwrap());
                    let mut first = String::new();
                    if r.read_line(&mut first).is_err() {
                        return;
                    }
                    let mut headers = Vec::new();
                    let mut len = 0usize;
                    loop {
                        let mut l = String::new();
                        if r.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" {
                            break;
                        }
                        if let Some((k, v)) = l.trim_end().split_once(':') {
                            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_string());
                            if k == "content-length" {
                                len = v.parse().unwrap_or(0);
                            }
                            headers.push((k, v));
                        }
                    }
                    let mut b = vec![0u8; len];
                    let _ = r.read_exact(&mut b);
                    let path = first.split(' ').nth(1).unwrap_or("").to_string();
                    s.lock().unwrap().push(Seen { path, headers });
                    let text = format!("MODE: append\n```\n{MARK}\n```\n");
                    let body = json!({
                        "id": "msg_1", "type": "message", "role": "assistant", "model": "m-two",
                        "content": [{"type": "text", "text": text}],
                        "stop_reason": "end_turn", "stop_sequence": null,
                        "usage": {"input_tokens": 10, "output_tokens": 3}
                    })
                    .to_string();
                    let mut c = c;
                    let _ = write!(
                        c,
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        Proxy { port, seen }
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

fn tiers() -> String {
    let one = r#"{"model":"m-two","api":"anthropic"}"#;
    format!(r#"{{"t1":{one},"t2":{one},"t2.5":{one},"t3":{one},"react":{one}}}"#)
}

/// What systemd gives the unit: `LoadCredential=hexa-managed-token:<path>`
/// lands as `$CREDENTIALS_DIRECTORY/hexa-managed-token`, and `StateDirectory=`
/// as `$STATE_DIRECTORY`.
fn credentials(root: &Path) -> PathBuf {
    let creds = root.join("credentials");
    std::fs::create_dir_all(&creds).unwrap();
    std::fs::write(creds.join("hexa-managed-token"), format!("{TOKEN}\n")).unwrap();
    creds
}

fn managed(c: &mut Command, fx: &Fx, creds: &Path) {
    c.env("HEXA_MANAGED", "1")
        .env("HEXA_MANAGED_TIERS", tiers())
        .env("CREDENTIALS_DIRECTORY", creds)
        .env("STATE_DIRECTORY", fx.state())
        .env_remove("HEXA_COMPLETION_COMMAND");
}

#[test]
fn s53_under_managed_mode_the_token_is_passed_on_a_file_descriptor() {
    let proxy = Proxy::start();
    let mut cfg = base_config();
    cfg["do_args"] = json!(["--fast"]);
    let fx = Fx::new(cfg, true, &|root| {
        recording_gate(&root.join("gate.log"), MARK)
    });
    let creds = credentials(&fx.root);
    let before: Vec<String> = hexa_dir_untracked(&fx.work);

    let t0 = now();
    let mut c = fx.cmd(&["supervise", "run", "--json"]);
    managed(&mut c, &fx, &creds);
    c.env("HEXA_MANAGED_URL", proxy.url());
    let o = c.output().unwrap();
    let t1 = now();
    let r = report(&o);
    let run = acted(&r, &fx.key()).unwrap_or_else(|| panic!("no run started: {r}"));
    assert_eq!(run["ok"], true, "the managed run succeeds: {run}\n{r}");

    // The token reached the run: every model call carries it, and went to the managed URL.
    let seen = proxy.seen();
    assert!(
        !seen.is_empty(),
        "the run called the managed URL: {}",
        out_text(&o)
    );
    for s in &seen {
        let auth = s.headers.iter().any(|(k, v)| {
            (k == "x-api-key" && v == TOKEN)
                || (k == "authorization" && v == &format!("Bearer {TOKEN}"))
        });
        assert!(auth, "a model call without the token: {s:?}");
        assert!(
            s.path.starts_with("/v1/"),
            "a model call to the managed URL's API: {s:?}"
        );
    }

    // The run's own view, from its gate: state in the StateDirectory, the run's deadline.
    let records = gate_records(&fx.root.join("gate.log"));
    let after_edit: Vec<&GateRecord> = records.iter().filter(|g| g.marked > 0).collect();
    assert!(
        !after_edit.is_empty(),
        "the run's gate ran after its edit: {} records",
        records.len()
    );
    let state = std::fs::canonicalize(fx.state()).unwrap();
    for g in &after_edit {
        let sd = g
            .var("HEXA_STATE_DIR")
            .unwrap_or_else(|| panic!("the run has no HEXA_STATE_DIR:\n{}", g.text));
        assert_eq!(
            std::fs::canonicalize(sd).unwrap_or_else(|_| PathBuf::from(sd)),
            state,
            "HEXA_STATE_DIR is the unit's StateDirectory"
        );
        let deadline: u64 = g
            .var("HEXA_MANAGED_DEADLINE")
            .unwrap_or_else(|| panic!("the run has no HEXA_MANAGED_DEADLINE:\n{}", g.text))
            .parse()
            .expect("HEXA_MANAGED_DEADLINE is Unix seconds");
        assert!(
            deadline + 120 >= t0 + 2700 && deadline <= t1 + 2700 + 120,
            "HEXA_MANAGED_DEADLINE is the run deadline (45 min by default): {deadline}, run between {t0} and {t1}"
        );
    }
    // The token is never in an environment, and its descriptor reaches no child.
    let token_file = creds.join("hexa-managed-token");
    for g in &records {
        assert!(!g.text.contains(TOKEN), "the token leaked:\n{}", g.text);
        assert!(
            !g.text.contains(&token_file.to_string_lossy().to_string()),
            "a child inherited the credential file:\n{}",
            g.text
        );
    }
    assert!(!out_text(&o).contains(TOKEN), "the token is never printed");

    // No `.hexa/` from the run in any checkout.
    assert_eq!(
        hexa_dir_untracked(&fx.work),
        before,
        "the main checkout gained files under .hexa/"
    );
    for w in worktrees(&fx.work) {
        if std::fs::canonicalize(&w).ok() == std::fs::canonicalize(&fx.work).ok() {
            continue;
        }
        assert!(
            hexa_dir_untracked(&w).is_empty(),
            "the run created .hexa/ in {}: {:?}",
            w.display(),
            hexa_dir_untracked(&w)
        );
    }
}

#[test]
fn s54_bad_managed_settings_stop_it_before_any_model_call_and_the_token_stays_out() {
    for (what, url) in [
        ("missing", None),
        ("malformed", Some("ftp://127.0.0.1:9/v1?x=1")),
    ] {
        let fx = Fx::new(base_config(), true, &|root| {
            recording_gate(&root.join("gate.log"), "world")
        });
        let creds = credentials(&fx.root);
        let mut c = fx.cmd(&["supervise", "serve"]);
        managed(&mut c, &fx, &creds);
        // Were it to call a model outside managed mode, the stub would see it.
        c.env("HEXA_COMPLETION_COMMAND", fx.root.join("stub.sh"));
        if let Some(u) = url {
            c.env("HEXA_MANAGED_URL", u);
        }
        let outf = fx.root.join("serve.out");
        let child = c
            .stdout(Stdio::from(std::fs::File::create(&outf).unwrap()))
            .stderr(Stdio::from(
                std::fs::File::create(fx.root.join("serve.err")).unwrap(),
            ))
            .spawn()
            .unwrap();
        let mut serve = Running(child);
        let status = serve.wait_exit(60);
        let printed = format!(
            "{}{}",
            std::fs::read_to_string(&outf).unwrap_or_default(),
            std::fs::read_to_string(fx.root.join("serve.err")).unwrap_or_default()
        );
        let status = status.unwrap_or_else(|| {
            panic!("{what} HEXA_MANAGED_URL: the service kept running: {printed}")
        });
        assert_eq!(
            status.code(),
            Some(64),
            "{what} HEXA_MANAGED_URL: exit 64: {printed}"
        );
        assert_eq!(fx.calls(), 0, "{what}: no model call was made");
        assert!(!printed.contains(TOKEN), "{what}: the token was printed");
        let records = gate_records(&fx.root.join("gate.log"));
        assert!(
            records.iter().all(|g| !g.text.contains(TOKEN)),
            "{what}: the token reached a child's environment"
        );
        assert!(
            !text_under(&fx.state()).contains(TOKEN),
            "{what}: the token was written to the state directory"
        );

        // The unit written in the same setting never holds the token.
        let mut c = fx.cmd(&["supervise", "install"]);
        managed(&mut c, &fx, &creds);
        if let Some(u) = url {
            c.env("HEXA_MANAGED_URL", u);
        }
        let o = c.output().unwrap();
        assert!(o.status.success(), "install: {}", out_text(&o));
        let unit = std::fs::read_to_string(
            fx.root
                .join("home/.config/systemd/user/hexa-supervise.service"),
        )
        .unwrap();
        assert!(!unit.contains(TOKEN), "the unit holds the token:\n{unit}");
        assert!(!out_text(&o).contains(TOKEN), "install printed the token");
    }
}

#[test]
fn s55_outside_managed_mode_none_of_this_applies() {
    let fx = Fx::new(base_config(), true, &|root| {
        recording_gate(&root.join("gate.log"), "world")
    });
    // A credential is lying about; without HEXA_MANAGED it means nothing.
    let creds = credentials(&fx.root);
    let o = fx
        .cmd(&["supervise", "run", "--json"])
        .env("CREDENTIALS_DIRECTORY", &creds)
        .output()
        .unwrap();
    let r = report(&o);
    let run = acted(&r, &fx.key()).unwrap_or_else(|| panic!("no run started: {r}"));
    assert_eq!(run["ok"], true, "the run succeeds: {run}\n{r}");
    assert!(
        fx.calls() >= 1,
        "the run read its inference settings as any run does (the completion command answered)"
    );
    let records = gate_records(&fx.root.join("gate.log"));
    assert!(
        records.iter().any(|g| g.marked > 0),
        "the run's gate ran after its edit"
    );
    let token_file = creds.join("hexa-managed-token");
    for g in &records {
        for v in [
            "HEXA_MANAGED",
            "HEXA_MANAGED_TOKEN_FD",
            "HEXA_MANAGED_URL",
            "HEXA_MANAGED_TIERS",
            "HEXA_MANAGED_DEADLINE",
            "HEXA_STATE_DIR",
        ] {
            assert!(
                g.var(v).is_none(),
                "{v} was passed outside managed mode:\n{}",
                g.text
            );
        }
        assert!(!g.text.contains(TOKEN), "the token was passed:\n{}", g.text);
        assert!(
            !g.text.contains(&token_file.to_string_lossy().to_string()),
            "a credential descriptor was passed:\n{}",
            g.text
        );
    }
}

// ── §12: the agent rules ────────────────────────────────────────────────────

/// Blocks of text separated by blank lines, lower-cased, whitespace collapsed.
fn paragraphs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for l in text.lines() {
        if l.trim().is_empty() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(' ');
            cur.push_str(l.trim());
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.into_iter()
        .map(|p| {
            p.to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn behind_a_switch(p: &str) -> bool {
    ["switch", "delegat", "accept_spec", "amend_sealed"]
        .iter()
        .any(|w| p.contains(w))
}

fn accept_exception(p: &str) -> bool {
    p.contains("supervisor")
        && p.contains("accept")
        && (p.contains("spec") || p.contains("scenario"))
        && behind_a_switch(p)
}

fn amend_exception(p: &str) -> bool {
    p.contains("supervisor") && p.contains("sealed") && p.contains("amend") && behind_a_switch(p)
}

fn daemon_exception(p: &str) -> bool {
    p.contains("daemon")
        && p.contains("depend")
        && p.contains("supervisor")
        && (p.contains("opt-in") || p.contains("opt in"))
}

/// The `hexa spec` help line: the doc comment on the `Spec` command.
fn spec_help_line() -> String {
    let main = std::fs::read_to_string(repo_root().join("hexa-cli/src/main.rs")).unwrap();
    let lines: Vec<&str> = main.lines().collect();
    let at = lines
        .iter()
        .position(|l| l.trim_start().starts_with("Spec {"))
        .expect("main.rs has the `Spec` command");
    let mut doc = Vec::new();
    for l in lines[..at].iter().rev() {
        let t = l.trim_start();
        if let Some(d) = t.strip_prefix("///") {
            doc.push(d.trim().to_string());
        } else if t.starts_with("#[") {
            continue;
        } else {
            break;
        }
    }
    doc.reverse();
    let help = doc.join(" ");
    assert!(!help.is_empty(), "the `Spec` command has a help line");
    help
}

#[test]
fn s61_the_agent_rules_name_the_supervisor_as_the_one_exception() {
    let root = repo_root();
    // What each file carries, per the ADR's list of the lines that change.
    struct Rule {
        file: &'static str,
        accept: bool,
        amend: bool,
        daemon: bool,
    }
    let rules = [
        Rule {
            file: "CLAUDE.md",
            accept: true,
            amend: true,
            daemon: true,
        },
        Rule {
            file: "AGENTS.md",
            accept: true,
            amend: false,
            daemon: true,
        },
        Rule {
            file: "hexa-cli/assets/templates/claude-md-hexa-section.md",
            accept: true,
            amend: false,
            daemon: true,
        },
        Rule {
            file: "hexa-cli/assets/skills/hexa-workflow/SKILL.md",
            accept: true,
            amend: false,
            daemon: false,
        },
        Rule {
            file: ".claude/skills/hexa-workflow/SKILL.md",
            accept: true,
            amend: false,
            daemon: false,
        },
        Rule {
            file: "README.md",
            accept: true,
            amend: true,
            daemon: true,
        },
        Rule {
            file: "ARCHITECTURE.md",
            accept: false,
            amend: false,
            daemon: true,
        },
    ];
    // The absolute statements the ADR quotes: wherever one stands, the
    // supervisor is named beside it as the exception.
    let absolutes = [
        "an agent never accepts a spec",
        "an agent never does",
        "no daemon",
        "every verb runs in-process and exits",
    ];
    let mut missing = Vec::new();
    for r in &rules {
        let text = std::fs::read_to_string(root.join(r.file))
            .unwrap_or_else(|e| panic!("{}: {e}", r.file));
        let ps = paragraphs(&text);
        if r.accept && !ps.iter().any(|p| accept_exception(p)) {
            missing.push(format!(
                "{}: only the supervisor, behind its switch, accepts a spec",
                r.file
            ));
        }
        if r.amend && !ps.iter().any(|p| amend_exception(p)) {
            missing.push(format!(
                "{}: only the supervisor, behind its switch, amends a sealed test",
                r.file
            ));
        }
        if r.daemon && !ps.iter().any(|p| daemon_exception(p)) {
            missing.push(format!(
                "{}: no daemon other verbs depend on, apart from one opt-in supervisor",
                r.file
            ));
        }
        for p in &ps {
            for a in absolutes {
                if p.contains(a) && !p.contains("supervisor") {
                    missing.push(format!(
                        "{}: `{a}` stands without the supervisor named: {p}",
                        r.file
                    ));
                }
            }
        }
    }
    let help = spec_help_line().to_lowercase();
    if !accept_exception(&help) {
        missing.push(format!(
            "hexa-cli/src/main.rs `hexa spec` help: only the supervisor, behind its switch, accepts a spec: {help}"
        ));
    }
    assert!(missing.is_empty(), "\n{}", missing.join("\n"));
}

#[test]
fn s62_accepted_adrs_and_the_founding_goals_are_not_edited() {
    let root = repo_root();
    let old = std::fs::read_dir(root.join("docs/adrs"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .find(|n| n.starts_with("ADR-2610221540-") && n.ends_with(".md"))
        .expect("the ADR-2610221540 file is still there");
    let protected = [format!("docs/adrs/{old}"), "founding-goals.md".to_string()];
    for p in &protected {
        assert!(root.join(p).is_file(), "{p} is still there");
    }
    let this = std::fs::read_dir(root.join("docs/adrs"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .find(|n| n.starts_with("ADR-2611290029-") && n.ends_with(".md"))
        .expect("this ADR's file");

    let git_ok = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&root)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !git_ok {
        skip("the repository's git history is not available");
    } else {
        // Every commit of this change (each touching this ADR or the supervisor's
        // domain) leaves both files alone.
        let commits = git(
            &root,
            &[
                "log",
                "--format=%H",
                "--",
                &format!("docs/adrs/{this}"),
                "hexa-core/src/domain/supervisor.rs",
                "hexa-core/src/ports/supervisor.rs",
            ],
        );
        let commits: Vec<&str> = commits.lines().filter(|l| !l.is_empty()).collect();
        assert!(!commits.is_empty(), "the change's commits are found");
        for c in &commits {
            let names = git(&root, &["show", "--name-only", "--format=", c]);
            for p in &protected {
                assert!(
                    !names.lines().any(|n| n == p),
                    "commit {c} of this change edits {p}"
                );
            }
        }
        // Against the base the pull request merges into, both files are unchanged.
        for base in ["origin/main", "main"] {
            let resolves = Command::new("git")
                .args(["rev-parse", "--verify", "-q", base])
                .current_dir(&root)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if !resolves {
                continue;
            }
            let mb = git(&root, &["merge-base", "HEAD", base]);
            let mut args = vec!["diff", "--name-only", mb.as_str(), "HEAD", "--"];
            args.extend(protected.iter().map(String::as_str));
            let changed = git(&root, &args);
            assert!(
                changed.is_empty(),
                "the pull request's diff against {base} edits: {changed}"
            );
            break;
        }
    }

    // The rule still holds for every agent but the supervisor.
    for f in [
        "CLAUDE.md",
        "AGENTS.md",
        "hexa-cli/assets/templates/claude-md-hexa-section.md",
        "hexa-cli/assets/skills/hexa-workflow/SKILL.md",
        ".claude/skills/hexa-workflow/SKILL.md",
    ] {
        let text = std::fs::read_to_string(root.join(f)).unwrap();
        assert!(
            paragraphs(&text).iter().any(|p| p.contains("never")
                && p.contains("accept")
                && p.contains("spec")
                && p.contains("supervisor")),
            "{f}: the rule that any agent other than the supervisor never accepts a spec"
        );
    }
}
