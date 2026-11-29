//! `hexa supervise serve` as systemd runs it (proposal 2611282245): the unit
//! it installs passes `systemd-analyze verify`, it says READY and pings the
//! watchdog over `$NOTIFY_SOCKET`, SIGUSR1 wakes a pass, SIGHUP reloads its
//! config, SIGTERM stops it cleanly, and a kill -9 followed by a restart keeps
//! its state. systemd itself is not running here, so this is everything short
//! of systemd starting, restarting and watchdog-killing the process.

use std::os::unix::net::UnixDatagram;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn hexa() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_hexa"))
}

/// A case this machine cannot run: reported here, a failure under `HEXA_NO_SKIP`.
fn skip(why: &str) {
    if std::env::var_os("HEXA_NO_SKIP").is_some() {
        panic!("not proven here: {why}");
    }
    eprintln!("skipping: {why}");
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

struct Proj {
    tmp: tempfile::TempDir,
}

impl Proj {
    fn new() -> Proj {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().join("work");
        std::fs::create_dir_all(w.join("docs/adrs")).unwrap();
        std::fs::create_dir_all(w.join(".hexa")).unwrap();
        std::fs::create_dir_all(tmp.path().join("home/.hexa")).unwrap();
        git(tmp.path(), &["init", "-q", "-b", "main", "work"]);
        std::fs::write(w.join("README.md"), "x\n").unwrap();
        std::fs::write(
            w.join(".hexa/project.json"),
            r#"{"supervise":{"interval_secs":3600,"fetch_interval_secs":3600}}"#,
        )
        .unwrap();
        git(&w, &["add", "-A"]);
        git(
            &w,
            &[
                "-c",
                "user.name=p",
                "-c",
                "user.email=p@example.com",
                "commit",
                "-qm",
                "init",
            ],
        );
        Proj { tmp }
    }

    fn work(&self) -> PathBuf {
        self.tmp.path().join("work")
    }

    fn state(&self) -> PathBuf {
        self.tmp.path().join("state")
    }

    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(hexa());
        c.args(args)
            .current_dir(self.work())
            .env("HOME", self.tmp.path().join("home"))
            .env("HEXA_HOME", self.tmp.path().join("home/.hexa"))
            .env("HEXA_SUPERVISE_STATE", self.state())
            .env("NO_COLOR", "1");
        c
    }

    fn serve(&self, sock: &Path) -> Child {
        self.cmd(&["supervise", "serve"])
            .env("NOTIFY_SOCKET", sock)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    }

    fn passes(&self) -> Vec<serde_json::Value> {
        std::fs::read_to_string(self.state().join("wakes.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|v| v.get("pass").is_some())
            .collect()
    }
}

/// Every datagram until `want` arrives or `secs` pass.
fn until(sock: &UnixDatagram, want: &str, secs: u64) -> Vec<String> {
    let mut got = Vec::new();
    let end = Instant::now() + Duration::from_secs(secs);
    let mut buf = [0u8; 4096];
    while Instant::now() < end {
        if let Ok(n) = sock.recv(&mut buf) {
            let m = String::from_utf8_lossy(&buf[..n]).to_string();
            let hit = m.lines().any(|l| l.starts_with(want));
            got.push(m);
            if hit {
                return got;
            }
        }
    }
    panic!("no {want} within {secs}s; got {got:?}");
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

fn signal(child: &Child, sig: i32) {
    // SAFETY: kill(2) on a child this test spawned.
    unsafe { libc::kill(child.id() as i32, sig) };
}

#[test]
fn the_installed_unit_passes_systemd_analyze_verify() {
    let p = Proj::new();
    let cfg = p.tmp.path().join("config");
    let out = p
        .cmd(&["supervise", "install"])
        .env("XDG_CONFIG_HOME", &cfg)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let unit = cfg.join("systemd/user/hexa-supervise.service");
    let text = std::fs::read_to_string(&unit).unwrap();
    assert!(
        text.contains(&format!("ExecStart={} supervise serve", hexa().display())),
        "{text}"
    );
    if Command::new("systemd-analyze")
        .arg("--version")
        .output()
        .is_err()
    {
        skip("systemd-analyze is not installed");
        return;
    }
    let v = Command::new("systemd-analyze")
        .args(["verify", &unit.to_string_lossy()])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&v.stderr);
    // verify warns and still exits 0 on a bad key: a line naming the unit is a finding.
    let findings: Vec<&str> = err
        .lines()
        .filter(|l| l.contains("hexa-supervise.service"))
        .collect();
    assert!(
        v.status.success() && findings.is_empty(),
        "systemd-analyze verify:\n{err}"
    );
}

#[test]
fn serve_says_ready_pings_the_watchdog_wakes_on_sigusr1_reloads_on_sighup_and_stops_on_sigterm() {
    let p = Proj::new();
    let sock_path = p.tmp.path().join("notify.sock");
    let sock = UnixDatagram::bind(&sock_path).unwrap();
    sock.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let mut child = p.serve(&sock_path);

    until(&sock, "READY=1", 20);
    until(&sock, "WATCHDOG=1", 5);
    assert!(
        wait_for(30, || p.passes().len() == 1),
        "the first pass runs at start: {:?}",
        p.passes()
    );
    assert_eq!(p.passes()[0]["trigger"], "start");
    let pid: u32 = std::fs::read_to_string(p.state().join("pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert_eq!(pid, child.id(), "the pid file names the serving process");

    // `hexa supervise wake` sends SIGUSR1: a pass now, not at the interval.
    let w = p.cmd(&["supervise", "wake"]).output().unwrap();
    assert!(w.status.success(), "{}", String::from_utf8_lossy(&w.stderr));
    assert!(
        wait_for(30, || p.passes().len() == 2),
        "SIGUSR1 wakes a pass: {:?}",
        p.passes()
    );
    assert_eq!(p.passes()[1]["trigger"], "SIGUSR1");

    signal(&child, libc::SIGHUP);
    until(&sock, "STATUS=config reloaded", 10);
    // Still pinging after both.
    until(&sock, "WATCHDOG=1", 5);

    signal(&child, libc::SIGTERM);
    until(&sock, "STOPPING=1", 10);
    let status = child.wait().unwrap();
    assert!(status.success(), "a clean stop exits 0: {status:?}");
    assert!(!p.state().join("pid").exists(), "the pid file goes with it");
}

#[test]
fn a_kill_9_and_a_restart_keep_the_state_and_free_the_lock() {
    let p = Proj::new();
    let sock_path = p.tmp.path().join("notify.sock");
    let sock = UnixDatagram::bind(&sock_path).unwrap();
    sock.set_read_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    let mut first = p.serve(&sock_path);
    until(&sock, "READY=1", 20);
    assert!(wait_for(30, || p.passes().len() == 1), "{:?}", p.passes());
    // What systemd's watchdog does to a process that stops answering.
    signal(&first, libc::SIGKILL);
    let _ = first.wait();
    assert!(
        p.state().join("pid").exists(),
        "a killed process leaves its pid file behind"
    );

    // Restart=always starts it again: the stale pid file and the dead process's lock are no obstacle.
    let mut second = p.serve(&sock_path);
    until(&sock, "READY=1", 20);
    assert!(wait_for(30, || p.passes().len() == 2), "{:?}", p.passes());
    assert_eq!(
        p.passes()[1]["pass"],
        2,
        "the pass count carries over: the state survived"
    );
    signal(&second, libc::SIGTERM);
    assert!(second.wait().unwrap().success());

    // A one-off pass while nothing serves takes the lock too.
    let o = p.cmd(&["supervise", "run", "--json"]).output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    let v: serde_json::Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
    assert_eq!(v["busy"], false);
    assert_eq!(v["pass"], 3);
}
