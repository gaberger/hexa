#![allow(unused, clippy::all)]
mod part_1 {
    #![allow(dead_code, unused_imports, clippy::all)]

    use std::collections::BTreeSet;
    use std::fs;
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::io::AsRawFd;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::time::{Duration, Instant};

    use hexa_core::ports::supervisor::{
        classify, Action, AdrReading, Class, Config, History, Readings, SpecState, Workplan,
    };
    use serde_json::Value;

    const BIN: &str = env!("CARGO_BIN_EXE_hexa");

    // ── Sandbox ──────────────────────────────────────────────────────────────────

    struct Sandbox {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        project: PathBuf,
        state: PathBuf,
        home: PathBuf,
        bin: PathBuf,
        runtime: PathBuf,
        systemctl_marker: PathBuf,
    }

    fn date_days_ago(days: i64) -> String {
        (chrono::Local::now().date_naive() - chrono::Duration::days(days))
            .format("%Y-%m-%d")
            .to_string()
    }

    fn adr_text(id: &str, status: &str, date: &str) -> String {
        format!(
            "# {id}: Sandbox decision {id}\n\n\
         **Status:** {status}\n\
         **Date:** {date}\n\
         **Drivers:** the owner, {date}: \"please build the sandbox thing\"\n\n\
         ## Context\n\nA sandbox ADR for the supervisor tests.\n\n\
         ## Decision\n\n1. **Do the thing.** The thing is done.\n\n\
         ## Gate\n\n`true`\n"
        )
    }

    impl Sandbox {
        /// `adrs`: (id, status, age in days)
        fn new(adrs: &[(&str, &str, i64)]) -> Self {
            let tmp = tempfile::tempdir().expect("tempdir");
            let root = tmp.path().to_path_buf();
            let project = root.join("project");
            let state = root.join("state");
            let home = root.join("home");
            let bin = root.join("bin");
            let runtime = root.join("run");
            for d in [&project, &state, &home, &bin, &runtime] {
                fs::create_dir_all(d).unwrap();
            }
            fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700)).unwrap();
            fs::create_dir_all(home.join(".config")).unwrap();

            let systemctl_marker = root.join("systemctl-was-run");
            let fake = bin.join("systemctl");
            fs::write(
                &fake,
                format!(
                    "#!/bin/sh\necho \"$@\" >> '{}'\nexit 0\n",
                    systemctl_marker.display()
                ),
            )
            .unwrap();
            fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();

            let sb = Sandbox {
                _tmp: tmp,
                root,
                project,
                state,
                home,
                bin,
                runtime,
                systemctl_marker,
            };

            sb.git(&["init", "-q", "-b", "main"]);
            fs::create_dir_all(sb.project.join(".hexa")).unwrap();
            fs::create_dir_all(sb.project.join("docs/adrs")).unwrap();
            fs::write(
                sb.project.join(".hexa/project.json"),
                serde_json::to_string_pretty(&serde_json::json!({
                    "name": "sandbox",
                    "supervise": {
                        "mode": "report",
                        "push": false,
                        "open_pr": false,
                        "interval": "1h",
                        "interval_secs": 3600,
                        "fetch_interval": "1h",
                        "fetch_interval_secs": 3600,
                        "stale_warn_days": 21
                    }
                }))
                .unwrap(),
            )
            .unwrap();
            fs::write(sb.project.join("README.md"), "sandbox\n").unwrap();
            for (id, status, age) in adrs {
                sb.write_adr(id, status, *age);
            }
            sb.commit_all("initial");
            sb
        }

        fn write_adr(&self, id: &str, status: &str, age_days: i64) {
            let path = self.project.join(format!("docs/adrs/{id}-sandbox.md"));
            fs::write(path, adr_text(id, status, &date_days_ago(age_days))).unwrap();
        }

        fn git(&self, args: &[&str]) {
            let st = Command::new("git")
                .args([
                    "-c",
                    "user.name=Sandbox",
                    "-c",
                    "user.email=sandbox@example.invalid",
                ])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(&self.project)
                .env("HOME", &self.home)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .expect("git");
            assert!(st.success(), "git {args:?} failed");
        }

        fn commit_all(&self, msg: &str) {
            self.git(&["add", "-A"]);
            self.git(&["commit", "-q", "--allow-empty", "-m", msg]);
        }

        fn command(&self, args: &[&str]) -> Command {
            let mut c = Command::new(BIN);
            c.args(args)
                .current_dir(&self.project)
                .env("HOME", &self.home)
                .env("XDG_CONFIG_HOME", self.home.join(".config"))
                .env("XDG_STATE_HOME", self.home.join(".local/state"))
                .env("XDG_DATA_HOME", self.home.join(".local/share"))
                .env("XDG_CACHE_HOME", self.home.join(".cache"))
                .env("XDG_RUNTIME_DIR", &self.runtime)
                .env("HEXA_HOME", self.home.join(".hexa"))
                .env("HEXA_SUPERVISE_STATE", &self.state)
                .env("NO_COLOR", "1")
                .env("GIT_AUTHOR_NAME", "Sandbox")
                .env("GIT_AUTHOR_EMAIL", "sandbox@example.invalid")
                .env("GIT_COMMITTER_NAME", "Sandbox")
                .env("GIT_COMMITTER_EMAIL", "sandbox@example.invalid")
                .env(
                    "PATH",
                    format!(
                        "{}:{}",
                        self.bin.display(),
                        std::env::var("PATH").unwrap_or_default()
                    ),
                )
                .env_remove("NOTIFY_SOCKET")
                .env_remove("WATCHDOG_USEC")
                .env_remove("WATCHDOG_PID")
                .env_remove("HEXA_MANAGED")
                .stdin(Stdio::null());
            c
        }

        fn wakes_path(&self) -> Option<PathBuf> {
            let preferred = self.state.join("wakes.jsonl");
            if preferred.is_file() {
                return Some(preferred);
            }
            find_file(&self.root, &|name| name == "wakes.jsonl")
        }

        fn wakes(&self) -> Vec<Value> {
            let Some(p) = self.wakes_path() else {
                return Vec::new();
            };
            fs::read_to_string(p)
                .unwrap_or_default()
                .lines()
                .filter(|l| !l.trim().is_empty())
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect()
        }

        fn serve(&self) -> Serve {
            let child = self
                .command(&["supervise", "serve"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn hexa supervise serve");
            Serve { child }
        }
    }

    fn find_file(dir: &Path, pred: &dyn Fn(&str) -> bool) -> Option<PathBuf> {
        let entries = fs::read_dir(dir).ok()?;
        let mut dirs = Vec::new();
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if name != ".git" {
                    dirs.push(p);
                }
            } else if pred(&name) {
                return Some(p);
            }
        }
        dirs.into_iter().find_map(|d| find_file(&d, pred))
    }

    struct Serve {
        child: Child,
    }

    impl Serve {
        fn pid(&self) -> libc::pid_t {
            self.child.id() as libc::pid_t
        }
        fn signal(&self, sig: libc::c_int) {
            unsafe {
                libc::kill(self.pid(), sig);
            }
        }
        fn alive(&mut self) -> bool {
            matches!(self.child.try_wait(), Ok(None))
        }
        fn kill9(&mut self) {
            self.signal(libc::SIGKILL);
            let _ = self.child.wait();
        }
        fn stop(&mut self) {
            self.signal(libc::SIGTERM);
            let deadline = Instant::now() + Duration::from_secs(30);
            while Instant::now() < deadline {
                if !self.alive() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            self.kill9();
        }
    }

    impl Drop for Serve {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    struct Out {
        status: Option<ExitStatus>,
        stdout: String,
        stderr: String,
    }

    fn run_with_timeout(mut cmd: Command, timeout: Duration) -> Out {
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn hexa");
        let mut so = child.stdout.take().unwrap();
        let mut se = child.stderr.take().unwrap();
        let t1 = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = so.read_to_string(&mut s);
            s
        });
        let t2 = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = se.read_to_string(&mut s);
            s
        });
        let deadline = Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break None,
            }
        };
        Out {
            status,
            stdout: t1.join().unwrap_or_default(),
            stderr: t2.join().unwrap_or_default(),
        }
    }

    fn wait_until(timeout: Duration, mut f: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        f()
    }

    fn json_values(s: &str) -> Vec<Value> {
        if let Ok(v) = serde_json::from_str::<Value>(s.trim()) {
            return vec![v];
        }
        s.lines()
            .map(str::trim)
            .filter(|l| l.starts_with('{') || l.starts_with('['))
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    fn collect_items(v: &Value, out: &mut BTreeSet<(String, String)>) {
        match v {
            Value::Object(m) => {
                if let (Some(Value::String(k)), Some(Value::String(c))) =
                    (m.get("key"), m.get("class"))
                {
                    out.insert((k.clone(), c.to_lowercase()));
                }
                for x in m.values() {
                    collect_items(x, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| collect_items(x, out)),
            _ => {}
        }
    }

    fn items_of(vs: &[Value]) -> BTreeSet<(String, String)> {
        let mut out = BTreeSet::new();
        vs.iter().for_each(|v| collect_items(v, &mut out));
        out
    }

    fn find_object_with_keys<'a>(
        v: &'a Value,
        keys: &[&str],
    ) -> Option<&'a serde_json::Map<String, Value>> {
        match v {
            Value::Object(m) => {
                if keys.iter().all(|k| m.contains_key(*k)) {
                    return Some(m);
                }
                m.values().find_map(|x| find_object_with_keys(x, keys))
            }
            Value::Array(a) => a.iter().find_map(|x| find_object_with_keys(x, keys)),
            _ => None,
        }
    }

    fn reports_not_running(v: &Value) -> bool {
        match v {
            Value::Object(m) => m.iter().any(|(k, x)| {
                let k = k.to_lowercase();
                let direct = (k.contains("running") || k.contains("alive") || k == "up")
                    && x == &Value::Bool(false);
                let worded =
                    (k.contains("service") || k.contains("state") || k.contains("running"))
                        && x.as_str().is_some_and(|s| {
                            let s = s.to_lowercase();
                            s.contains("not running")
                                || s.contains("stopped")
                                || s.contains("inactive")
                                || s == "down"
                        });
                direct || worded || reports_not_running(x)
            }),
            Value::Array(a) => a.iter().any(reports_not_running),
            _ => false,
        }
    }

    fn object_mentioning<'a>(v: &'a Value, id: &str) -> Option<&'a serde_json::Map<String, Value>> {
        match v {
            Value::Object(m) => {
                if m.values().any(|x| x.as_str() == Some(id)) {
                    return Some(m);
                }
                m.values().find_map(|x| object_mentioning(x, id))
            }
            Value::Array(a) => a.iter().find_map(|x| object_mentioning(x, id)),
            _ => None,
        }
    }

    const ADR_FRESH: &str = "ADR-2611010001";
    const ADR_OLD: &str = "ADR-2611010002";

    fn standard_sandbox() -> Sandbox {
        Sandbox::new(&[(ADR_FRESH, "Proposed", 1), (ADR_OLD, "Proposed", 25)])
    }

    fn one_pass(sb: &Sandbox) -> Out {
        let out = run_with_timeout(
            sb.command(&["supervise", "run", "--json"]),
            Duration::from_secs(180),
        );
        assert!(out.status.is_some(), "supervise run did not finish");
        out
    }

    // ── Scenarios ────────────────────────────────────────────────────────────────

    /// S01: status reads the state files whether or not the service is running, and says which
    #[test]
    fn s01_status_reads_state_files_with_service_stopped() {
        let sb = standard_sandbox();
        {
            let mut serve = sb.serve();
            assert!(
                wait_until(Duration::from_secs(90), || !sb.wakes().is_empty()),
                "serve wrote no wakes.jsonl"
            );
            serve.stop();
        }
        let out = run_with_timeout(
            sb.command(&["supervise", "status", "--json"]),
            Duration::from_secs(60),
        );
        assert!(out.status.is_some(), "status did not exit");
        let st = out.status.unwrap();
        assert!(st.success(), "status exit {st:?}: {}", out.stderr);
        let vs = json_values(&out.stdout);
        assert!(!vs.is_empty(), "status printed no JSON: {}", out.stdout);
        let all = Value::Array(vs);
        assert!(
            reports_not_running(&all),
            "status does not say the service is not running: {all}"
        );
        let entry = object_mentioning(&all, ADR_FRESH);
        assert!(
            entry.is_some(),
            "status names no entry for {ADR_FRESH}: {all}"
        );
        let entry = entry.unwrap();
        let keys: Vec<String> = entry.keys().map(|k| k.to_lowercase()).collect();
        assert!(
            keys.iter().any(|k| k.contains("wait")),
            "no waits-on field: {keys:?}"
        );
        assert!(
            keys.iter().any(|k| k.contains("pr") || k.contains("pull")),
            "no pull request field: {keys:?}"
        );
        assert!(
            keys.iter()
                .any(|k| k.contains("touch") || k.contains("last")),
            "no last-touched field: {keys:?}"
        );
        assert!(
            keys.iter()
                .any(|k| k.contains("left") || k.contains("item") || k.contains("remaining")),
            "no what-is-left field: {keys:?}"
        );
    }

    /// S02: run and serve share one pass
    #[test]
    fn s02_run_and_serve_share_one_pass() {
        let a = standard_sandbox();
        let b = standard_sandbox();

        let out = one_pass(&a);
        assert!(out.status.unwrap().success(), "run failed: {}", out.stderr);
        let mut run_items = items_of(&json_values(&out.stdout));
        if run_items.is_empty() {
            run_items = items_of(&a.wakes());
        }
        assert!(
            !run_items.is_empty(),
            "run reported no items: {}",
            out.stdout
        );

        let mut serve = b.serve();
        assert!(
            wait_until(Duration::from_secs(90), || !b.wakes().is_empty()),
            "serve made no pass"
        );
        serve.stop();
        let wakes = b.wakes();
        assert!(!wakes.is_empty(), "serve recorded no pass");
        let serve_items = items_of(&wakes[..1]);
        assert_eq!(
            run_items, serve_items,
            "run and serve classified differently"
        );
    }

    /// S03: no other verb depends on the supervisor
    #[test]
    fn s03_no_other_verb_depends_on_the_supervisor() {
        let sb = standard_sandbox();
        let verbs: [&[&str]; 4] = [
            &["adr", "board", "--json"],
            &["finish", "--json"],
            &["loop", "resume"],
            &["spec", "check"],
        ];
        let run_all = |sb: &Sandbox| -> Vec<(Option<i32>, String)> {
            verbs
                .iter()
                .map(|v| {
                    let out = run_with_timeout(sb.command(v), Duration::from_secs(60));
                    assert!(out.status.is_some(), "`hexa {}` did not exit", v.join(" "));
                    (out.status.unwrap().code(), out.stdout)
                })
                .collect()
        };

        let not_installed = run_all(&sb);

        let mut serve = sb.serve();
        assert!(
            wait_until(Duration::from_secs(90), || !sb.wakes().is_empty()),
            "serve made no pass"
        );
        assert!(serve.alive(), "serve is not running");
        let running = run_all(&sb);
        assert!(serve.alive(), "serve stopped while the verbs ran");
        serve.stop();
        let stopped = run_all(&sb);

        for (i, v) in verbs.iter().enumerate() {
            assert_eq!(
                not_installed[i].0,
                running[i].0,
                "`hexa {}` exit differs with serve up",
                v.join(" ")
            );
            assert_eq!(
                not_installed[i].0,
                stopped[i].0,
                "`hexa {}` exit differs with serve stopped",
                v.join(" ")
            );
        }
        let board = |s: &str| json_values(s);
        assert_eq!(
            board(&not_installed[0].1),
            board(&running[0].1),
            "board differs with serve up"
        );
        assert_eq!(
            board(&not_installed[0].1),
            board(&stopped[0].1),
            "board differs with serve stopped"
        );
    }

    /// S04: dry-run writes nothing, and errors are structured
    #[test]
    fn s04_dry_run_writes_nothing_and_errors_are_structured() {
        let sb = standard_sandbox();
        let out = run_with_timeout(
            sb.command(&["supervise", "install", "--dry-run"]),
            Duration::from_secs(60),
        );
        assert!(out.status.is_some(), "install --dry-run did not exit");
        assert!(
            out.status.unwrap().success(),
            "install --dry-run failed: {}",
            out.stderr
        );
        let unit_dir = sb.home.join(".config/systemd");
        assert!(
            find_file(&unit_dir, &|_| true).is_none(),
            "install --dry-run wrote a file under {}",
            unit_dir.display()
        );
        assert!(
            find_file(&sb.home, &|n| n.starts_with("hexa-supervise")).is_none(),
            "install --dry-run wrote a unit file"
        );
        assert!(
            !sb.systemctl_marker.exists(),
            "install --dry-run ran systemctl"
        );

        let out = run_with_timeout(
            sb.command(&["supervise", "run", "--project", "/does/not/exist"]),
            Duration::from_secs(60),
        );
        assert!(out.status.is_some(), "run did not exit");
        assert!(
            !out.status.unwrap().success(),
            "run on a missing project exited 0"
        );
        let mut vs = json_values(&out.stdout);
        vs.extend(json_values(&out.stderr));
        let all = Value::Array(vs);
        let err = find_object_with_keys(&all, &["code", "hint", "field", "retryable"]);
        assert!(
            err.is_some(),
            "no structured error; stdout: {} stderr: {}",
            out.stdout,
            out.stderr
        );
        let err = err.unwrap();
        assert!(
            err["retryable"].is_boolean(),
            "retryable is not a boolean: {:?}",
            err
        );
        assert!(err["code"].is_string(), "code is not a string: {:?}", err);
    }

    /// S05: a burst of local changes is one pass after the quiet period
    #[test]
    fn s05_burst_of_local_changes_is_one_pass_after_quiet_period() {
        let sb = standard_sandbox();
        let _serve = sb.serve();
        assert!(
            wait_until(Duration::from_secs(90), || !sb.wakes().is_empty()),
            "serve made no first pass"
        );
        std::thread::sleep(Duration::from_secs(35));
        let base = sb.wakes().len();

        for i in 0..5 {
            fs::write(sb.project.join("burst.txt"), format!("commit {i}\n")).unwrap();
            sb.commit_all(&format!("burst {i}"));
            if i < 4 {
                std::thread::sleep(Duration::from_secs(2));
            }
        }
        let last = Instant::now();

        std::thread::sleep(Duration::from_secs(20));
        assert_eq!(
            sb.wakes().len(),
            base,
            "a pass started before the 30-second quiet period"
        );

        let deadline = last + Duration::from_secs(70);
        assert!(
            wait_until(deadline.saturating_duration_since(Instant::now()), || sb
                .wakes()
                .len()
                > base),
            "no pass followed the burst of commits"
        );
        std::thread::sleep(Duration::from_secs(10));
        assert_eq!(
            sb.wakes().len(),
            base + 1,
            "the burst caused more than one pass"
        );
    }

    /// S06: a wake during a pass is folded into one later pass
    #[test]
    fn s06_wake_during_pass_is_folded() {
        let ids: Vec<String> = (0..25).map(|i| format!("ADR-26110200{i:02}")).collect();
        let spec: Vec<(&str, &str, i64)> =
            ids.iter().map(|id| (id.as_str(), "Proposed", 2)).collect();
        let sb = Sandbox::new(&spec);
        let serve = sb.serve();
        assert!(
            wait_until(Duration::from_secs(90), || !sb.wakes().is_empty()),
            "serve made no first pass"
        );
        std::thread::sleep(Duration::from_secs(5));
        let base = sb.wakes().len();

        serve.signal(libc::SIGUSR1); // starts the pass in progress
        serve.signal(libc::SIGUSR1);
        for _ in 0..2 {
            let out = run_with_timeout(sb.command(&["supervise", "wake"]), Duration::from_secs(30));
            assert!(out.status.is_some(), "wake did not exit");
            assert!(out.status.unwrap().success(), "wake failed: {}", out.stderr);
        }

        std::thread::sleep(Duration::from_secs(30));
        let n = sb.wakes().len();
        assert_eq!(
            n,
            base + 2,
            "expected the pass in progress and exactly one folded pass"
        );
    }

    /// S07: a manual run never overlaps a pass that serve holds
    #[test]
    fn s07_manual_run_never_overlaps_a_held_lock() {
        let sb = standard_sandbox();
        let first = one_pass(&sb);
        assert!(
            first.status.unwrap().success(),
            "first run failed: {}",
            first.stderr
        );
        let lock = find_file(&sb.root, &|n| n.contains("lock") && n != "Cargo.lock");
        assert!(lock.is_some(), "no pass lock file in the state directory");
        let lock = lock.unwrap();
        let before = sb.wakes().len();
        let state_before: Vec<(PathBuf, Vec<u8>)> = fs::read_dir(&sb.state)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().is_file() && e.path() != lock)
                    .map(|e| (e.path(), fs::read(e.path()).unwrap_or_default()))
                    .collect()
            })
            .unwrap_or_default();

        let f = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock)
            .expect("open lock");
        let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        assert_eq!(rc, 0, "could not take the pass lock");

        let _ = run_with_timeout(
            sb.command(&["supervise", "run", "--json"]),
            Duration::from_secs(20),
        );
        assert_eq!(
            sb.wakes().len(),
            before,
            "a pass ran while the lock was held"
        );
        for (p, bytes) in &state_before {
            if p.file_name().is_some_and(|n| n != "wakes.jsonl") {
                assert_eq!(
                    &fs::read(p).unwrap_or_default(),
                    bytes,
                    "{} was written under the lock",
                    p.display()
                );
            }
        }

        unsafe {
            libc::flock(f.as_raw_fd(), libc::LOCK_UN);
        }
        drop(f);
        let out = one_pass(&sb);
        assert!(
            out.status.unwrap().success(),
            "run after release failed: {}",
            out.stderr
        );
        assert_eq!(
            sb.wakes().len(),
            before + 1,
            "run did not pass once the lock was free"
        );
    }

    /// S08: no cache: an edit between passes is seen even with no event
    #[test]
    fn s08_no_cache_an_edit_between_passes_is_seen() {
        let sb = Sandbox::new(&[(ADR_FRESH, "Proposed", 1)]);
        let serve = sb.serve();
        assert!(
            wait_until(Duration::from_secs(90), || !sb.wakes().is_empty()),
            "serve made no first pass"
        );
        let wakes = sb.wakes();
        let first = items_of(&wakes[wakes.len() - 1..]);
        assert!(
            first.iter().any(|(k, _)| k == &format!("{ADR_FRESH}:spec")),
            "first pass did not ask for a spec: {first:?}"
        );

        fs::create_dir_all(sb.project.join("docs/specs")).unwrap();
        let spec = serde_json::json!({
            "adr": ADR_FRESH,
            "scenarios": [
                {"id": "S01", "decision": ["§1"], "kind": "example",
                 "description": "the thing is done", "given": "a sandbox",
                 "when": "the thing runs", "then": "it is done"},
                {"id": "S02", "decision": ["§1"], "kind": "negative",
                 "description": "the thing refuses nonsense", "given": "a sandbox",
                 "when": "nonsense is asked", "then": "it refuses"}
            ]
        });
        fs::write(
            sb.project.join(format!("docs/specs/{ADR_FRESH}.json")),
            serde_json::to_string_pretty(&spec).unwrap(),
        )
        .unwrap();
        sb.commit_all("draft spec");
        let count = sb.wakes().len();

        // Within the 30-second quiet period: this pass comes from the request, not a watch.
        serve.signal(libc::SIGUSR1);
        assert!(
            wait_until(Duration::from_secs(20), || sb.wakes().len() > count),
            "no pass after the request"
        );
        let wakes = sb.wakes();
        let next = items_of(&wakes[count..count + 1]);
        assert!(
            !next.iter().any(|(k, _)| k == &format!("{ADR_FRESH}:spec")),
            "the pass used the old spec state: {next:?}"
        );
        assert!(
            next.iter()
                .any(|(k, _)| k == &format!("{ADR_FRESH}:accept-spec")),
            "the pass did not classify from the drafted spec: {next:?}"
        );
    }

    /// S09: a restart loses nothing
    #[test]
    fn s09_a_restart_loses_nothing() {
        let sb = standard_sandbox();
        {
            let mut serve = sb.serve();
            assert!(
                wait_until(Duration::from_secs(90), || !sb.wakes().is_empty()),
                "serve made no first pass"
            );
            std::thread::sleep(Duration::from_secs(2));
            serve.kill9();
        }
        let before = sb.wakes();
        assert!(!before.is_empty(), "no pass recorded before the kill");
        let items_before = items_of(&before[before.len() - 1..]);
        assert!(!items_before.is_empty(), "first pass recorded no items");

        let mut serve = sb.serve();
        assert!(
            wait_until(Duration::from_secs(90), || sb.wakes().len() > before.len()),
            "restarted serve made no pass"
        );
        serve.stop();
        let after = sb.wakes();
        assert!(
            after.len() > before.len(),
            "wakes.jsonl lost lines across the restart"
        );
        let items_after = items_of(&after[before.len()..before.len() + 1]);
        assert_eq!(items_before, items_after, "the restart changed the items");
    }

    /// S10: a Proposed ADR is reported before CI goes red
    #[test]
    fn s10_proposed_adr_reported_before_ci_goes_red() {
        let id = "ADR-2611030001";
        let reading = AdrReading {
            id: id.into(),
            status: "proposed".into(),
            age_days: 22,
            units_total: 1,
            unbuilt: vec!["F1".into()],
            gate: None,
            gate_passes: None,
            spec: SpecState::None,
            legacy: false,
            held_by: None,
            owner_quote: Some("please build the sandbox thing".into()),
            supervisor_authored: false,
            edit_file: None,
            sealed_drift: vec![],
            unlanded: false,
            declined: false,
            workplan: Workplan::Missing,
            suite: None,
            suite_passes: None,
        };
        let cfg = Config {
            stale_warn_days: 21,
            ..Config::default()
        };
        let readings = Readings {
            adrs: vec![reading],
            ..Default::default()
        };
        let items = classify(&readings, &History::default(), &cfg);
        let stale = items.iter().find(|i| i.key == format!("{id}:stale"));
        assert!(stale.is_some(), "no stale item: {items:?}");
        let stale = stale.unwrap();
        assert_eq!(stale.class, Class::Person);
        assert!(stale.why.contains("22 days"), "{}", stale.why);
        assert!(stale.why.contains("30"), "{}", stale.why);
        assert_eq!(
            stale.action,
            Action::Report {
                command: format!("hexa spec draft {id}")
            }
        );

        // The same through a pass of the binary.
        let sb = Sandbox::new(&[(id, "Proposed", 22)]);
        let out = one_pass(&sb);
        assert!(out.status.unwrap().success(), "run failed: {}", out.stderr);
        let mut found = items_of(&json_values(&out.stdout));
        found.extend(items_of(&sb.wakes()));
        assert!(
            found.contains(&(format!("{id}:stale"), "person".to_string())),
            "the pass did not report the stale proposal: {found:?}"
        );
    }
}

mod part_2 {
    #![allow(dead_code, unused_imports, clippy::all)]

    use hexa_core::domain::supervisor::{
        branch_for, classify, is_own_branch, may_push, Action, AdrReading, Ci, Class, Config,
        History, Item, PrReading, Readings, SpecState, Workplan,
    };
    use std::collections::HashSet;
    use std::path::Path;
    use std::process::Command;

    // ── helpers ──────────────────────────────────────────────────────────────────

    fn adr(id: &str, status: &str) -> AdrReading {
        AdrReading {
            id: id.into(),
            status: status.into(),
            age_days: 1,
            units_total: 1,
            unbuilt: vec!["F1".into()],
            gate: Some("cargo test --test gate".into()),
            gate_passes: Some(false),
            spec: SpecState::Sealed,
            legacy: false,
            held_by: None,
            owner_quote: Some("please build the thing".into()),
            supervisor_authored: false,
            edit_file: Some("src/lib.rs".into()),
            sealed_drift: vec![],
            unlanded: false,
            declined: false,
            workplan: Workplan::Done,
            suite: Some("cargo test --workspace".into()),
            suite_passes: Some(true),
        }
    }

    fn pr(n: u64, adr: &str) -> PrReading {
        PrReading {
            number: n,
            branch: branch_for(adr),
            adr: Some(adr.into()),
            open: true,
            merged: false,
            ci: Ci::Green,
            mergeable: true,
            changes_requested: false,
            approvals: 0,
            head_matches: true,
            head_sha: "abc123".into(),
            closed_days: None,
        }
    }

    fn items_for<'a>(items: &'a [Item], id: &str) -> Vec<&'a Item> {
        items
            .iter()
            .filter(|i| i.adr.as_deref() == Some(id))
            .collect()
    }

    fn git(dir: &Path, args: &[&str]) {
        let st = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .status()
            .expect("git runs");
        assert!(st.success(), "git {args:?} failed");
    }

    fn init_repo(dir: &Path) {
        git(dir, &["init", "-q", "-b", "main"]);
        std::fs::create_dir_all(dir.join(".hexa")).unwrap();
        std::fs::write(
            dir.join(".hexa/project.json"),
            r#"{"supervise":{"mode":"report","push":false,"open_pr":false}}"#,
        )
        .unwrap();
    }

    fn run_pass(dir: &Path, state: &Path, home: &Path) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(["supervise", "run", "--project"])
            .arg(dir)
            .args(["--dry-run", "--json"])
            .current_dir(dir)
            .env("HEXA_SUPERVISE_STATE", state)
            .env("HOME", home)
            .env("NO_COLOR", "1")
            .output()
            .expect("hexa runs")
    }

    fn collect_items(v: &serde_json::Value, out: &mut Vec<serde_json::Value>) {
        match v {
            serde_json::Value::Object(m) => {
                for (k, val) in m {
                    if k == "items" {
                        if let Some(a) = val.as_array() {
                            out.extend(a.iter().cloned());
                        }
                    }
                    collect_items(val, out);
                }
            }
            serde_json::Value::Array(a) => a.iter().for_each(|x| collect_items(x, out)),
            _ => {}
        }
    }

    // ── scenarios ────────────────────────────────────────────────────────────────

    /// S11: an unreadable source fails the pass and is never 'nothing to do'
    #[test]
    fn s11_unreadable_board_fails_the_pass() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = tmp.path().join("proj");
        let state = tmp.path().join("state");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        init_repo(&proj);
        // docs/adrs is a file, not a directory: the board cannot be read.
        std::fs::create_dir_all(proj.join("docs")).unwrap();
        std::fs::write(proj.join("docs/adrs"), "not a directory\n").unwrap();
        git(&proj, &["add", "-A"]);
        git(&proj, &["commit", "-q", "-m", "init"]);

        let out = run_pass(&proj, &state, tmp.path());
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        let all = format!("{stdout}\n{stderr}");

        assert!(!out.status.success(), "the pass must fail:\n{all}");
        assert!(
            all.to_lowercase().contains("board"),
            "the failure must name the board as the source:\n{all}"
        );
        let lower = all.to_lowercase();
        assert!(
            !lower.contains("nothing to do"),
            "never 'nothing to do':\n{all}"
        );
        assert!(!lower.contains("\"clean\":true") && !lower.contains("\"clean\": true"));
        for line in stdout.lines() {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                let mut items = Vec::new();
                collect_items(&v, &mut items);
                assert!(
                    items.is_empty(),
                    "no items classified on a failed pass: {v}"
                );
            }
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&stdout) {
            let mut items = Vec::new();
            collect_items(&v, &mut items);
            assert!(
                items.is_empty(),
                "no items classified on a failed pass: {v}"
            );
        }
    }

    /// S12: an absent optional source is not a failure
    #[test]
    fn s12_absent_workplans_is_not_a_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = tmp.path().join("proj");
        let state = tmp.path().join("state");
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        init_repo(&proj);
        std::fs::create_dir_all(proj.join("docs/adrs")).unwrap();
        std::fs::write(
        proj.join("docs/adrs/ADR-2611290001-example.md"),
        "# ADR-2611290001: Example\n\n**Status:** Completed\n**Date:** 2026-11-29\n\n## Context\n\nx\n\n## Decision\n\ny\n",
    )
    .unwrap();
        assert!(!proj.join("docs/workplans").exists());
        git(&proj, &["add", "-A"]);
        git(&proj, &["commit", "-q", "-m", "init"]);

        let out = run_pass(&proj, &state, tmp.path());
        let all = format!(
            "{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "the pass must complete:\n{all}");
        let lower = all.to_lowercase();
        assert!(
            !(lower.contains("reconcile") && (lower.contains("error") || lower.contains("fail"))),
            "plan reconcile must not be read or fail the pass:\n{all}"
        );
    }

    /// S13: classify is a pure function
    #[test]
    fn s13_classify_is_pure() {
        let mut held = adr("ADR-3", "accepted");
        held.held_by = Some("session-7".into());
        let mut passing = adr("ADR-2", "accepted");
        passing.gate_passes = Some(true);
        let mut proposed = adr("ADR-4", "proposed");
        proposed.spec = SpecState::None;
        proposed.age_days = 25;
        let r = Readings {
            adrs: vec![
                adr("ADR-1", "accepted"),
                passing,
                held,
                proposed,
                adr("ADR-5", "completed"),
            ],
            prs: vec![pr(7, "ADR-9")],
            spent_today_usd: 3.0,
            project_budget_usd_per_day: Some(50.0),
            ..Default::default()
        };
        let mut h = History {
            pass: 5,
            ..Default::default()
        };
        h.failed("ADR-1:dispatch", "gate red");
        let cfg = Config::default();

        let a = classify(&r.clone(), &h.clone(), &cfg.clone());
        let b = classify(&r, &h, &cfg);
        assert_eq!(a, b);
        assert!(!a.is_empty());
        // Inputs are not mutated.
        let c = classify(&r, &h, &cfg);
        assert_eq!(a, c);
    }

    /// S14: an ADR with a sealed spec and a failing gate is an agent item
    #[test]
    fn s14_sealed_failing_gate_is_agent_item() {
        let r = Readings {
            adrs: vec![adr("ADR-1", "accepted")],
            ..Default::default()
        };
        let items = classify(&r, &History::default(), &Config::default());
        let mine = items_for(&items, "ADR-1");
        assert_eq!(mine.len(), 1, "{items:?}");
        let it = mine[0];
        assert_eq!(it.class, Class::Agent);
        match &it.action {
            Action::Dispatch {
                adr, file, gate, ..
            } => {
                assert_eq!(adr, "ADR-1");
                assert_eq!(file, "src/lib.rs");
                assert_eq!(gate, "cargo test --test gate");
            }
            other => panic!("expected Dispatch, got {other:?}"),
        }
    }

    /// S15: the record lagging the code is a record item
    #[test]
    fn s15_passing_gate_unmarked_units_is_record_item() {
        let mut a = adr("ADR-1", "accepted");
        a.gate_passes = Some(true);
        a.unbuilt = vec!["F1".into(), "F2".into()];
        a.units_total = 2;
        let r = Readings {
            adrs: vec![a],
            ..Default::default()
        };
        let items = classify(&r, &History::default(), &Config::default());
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].class, Class::Record);
        match &items[0].action {
            Action::MarkBuilt { adr, units } => {
                assert_eq!(adr, "ADR-1");
                assert_eq!(units, &vec!["F1".to_string(), "F2".to_string()]);
            }
            other => panic!("expected MarkBuilt, got {other:?}"),
        }
    }

    /// S16: held work is left alone and names its holder
    #[test]
    fn s16_held_work_is_left_alone() {
        let mut a = adr("ADR-1", "accepted");
        a.held_by = Some("session-7".into());
        let r = Readings {
            adrs: vec![a],
            ..Default::default()
        };
        let items = classify(&r, &History::default(), &Config::default());
        let mine = items_for(&items, "ADR-1");
        assert_eq!(mine.len(), 1, "{items:?}");
        assert_eq!(mine[0].class, Class::Held);
        assert_eq!(mine[0].action, Action::None);
        assert!(mine[0].why.contains("session-7"));
        assert!(!items
            .iter()
            .any(|i| matches!(i.action, Action::Dispatch { .. })));
    }

    /// S17: finished ADRs produce no items
    #[test]
    fn s17_finished_adrs_produce_no_items() {
        let mut done = adr("ADR-1", "completed");
        done.gate_passes = Some(false);
        let sup = adr("ADR-2", "superseded");
        let r = Readings {
            adrs: vec![done, sup],
            ..Default::default()
        };
        let items = classify(&r, &History::default(), &Config::default());
        assert!(items.is_empty(), "{items:?}");
    }

    /// S18: a parked item leaves parked only by unpark or changed readings
    #[test]
    fn s18_parked_stays_parked_until_cleared() {
        let cfg = Config::default();
        let r = Readings {
            adrs: vec![adr("ADR-1", "accepted")],
            ..Default::default()
        };
        let key = "ADR-1:dispatch";
        let mut h = History {
            pass: 1,
            ..Default::default()
        };
        for p in 1..=cfg.max_attempts as u64 {
            h.pass = p * 10;
            h.failed(key, "gate red");
        }
        for later in [h.pass + 1, h.pass + 100, h.pass + 10_000] {
            h.pass = later;
            let items = classify(&r, &h, &cfg);
            let it = items.iter().find(|i| i.key == key).expect("item present");
            assert_eq!(it.class, Class::Parked);
            assert!(!matches!(it.action, Action::Dispatch { .. }), "not tried");
            assert!(it.why.contains("gate red"));
        }
        // Unpark (or changed readings) clears the history for that item.
        h.clear(key);
        let items = classify(&r, &h, &cfg);
        let it = items.iter().find(|i| i.key == key).expect("item present");
        assert_eq!(it.class, Class::Agent);
        assert!(matches!(it.action, Action::Dispatch { .. }));
    }

    /// S19: each unfinished item has exactly one class
    #[test]
    fn s19_each_item_has_one_class_and_unique_keys() {
        let mut passing = adr("ADR-2", "accepted");
        passing.gate_passes = Some(true);
        let mut held = adr("ADR-3", "accepted");
        held.held_by = Some("session-7".into());
        let mut stale = adr("ADR-4", "proposed");
        stale.spec = SpecState::None;
        stale.age_days = 40;
        let mut drafted = adr("ADR-5", "proposed");
        drafted.spec = SpecState::Drafted {
            complete: true,
            committed: true,
        };
        let mut done = adr("ADR-6", "accepted");
        done.unbuilt.clear();
        done.gate_passes = Some(true);
        let mut unread = adr("ADR-7", "accepted");
        unread.gate_passes = None;
        let mut red_pr = pr(2, "ADR-8");
        red_pr.ci = Ci::Red;
        let mut closed = pr(3, "ADR-9");
        closed.open = false;
        closed.closed_days = Some(30);
        let mut pending = pr(4, "ADR-10");
        pending.ci = Ci::Pending;

        let r = Readings {
            adrs: vec![
                adr("ADR-1", "accepted"),
                passing,
                held,
                stale,
                drafted,
                done,
                unread,
            ],
            prs: vec![pr(1, "ADR-11"), red_pr, closed, pending],
            ..Default::default()
        };
        for cfg in [
            Config::default(),
            Config {
                budget_usd_per_day: None,
                ..Config::default()
            },
            Config {
                mode: hexa_core::domain::supervisor::Mode::Report,
                ..Config::default()
            },
        ] {
            let mut h = History {
                pass: 2,
                ..Default::default()
            };
            h.failed("ADR-1:dispatch", "boom");
            let items = classify(&r, &h, &cfg);
            assert!(!items.is_empty());
            let mut keys = HashSet::new();
            for it in &items {
                assert!(matches!(
                    it.class,
                    Class::Agent
                        | Class::Record
                        | Class::Person
                        | Class::Held
                        | Class::Parked
                        | Class::Waiting
                ));
                assert!(keys.insert(it.key.clone()), "duplicate key {}", it.key);
            }
        }
    }

    /// S20: agent work happens on its own branch and ends in one pull request per ADR
    #[test]
    fn s20_agent_work_on_own_branch_one_pr_per_adr() {
        let cfg = Config::default();
        assert!(cfg.push && cfg.open_pr);
        let r = Readings {
            adrs: vec![adr("ADR-X", "accepted")],
            ..Default::default()
        };
        let items = classify(&r, &History::default(), &cfg);
        let agent: Vec<_> = items.iter().filter(|i| i.class == Class::Agent).collect();
        assert_eq!(agent.len(), 1);
        match &agent[0].action {
            Action::Dispatch { adr, .. } => assert_eq!(adr, "ADR-X"),
            other => panic!("expected Dispatch, got {other:?}"),
        }

        let branch = branch_for("ADR-X");
        assert_eq!(branch, "supervise/ADR-X");
        assert!(is_own_branch(&branch));
        assert!(
            may_push(&branch, "main", false).is_ok(),
            "its own branch is pushed"
        );
        assert!(
            may_push("main", "main", false).is_err(),
            "never the default branch"
        );
        assert!(
            may_push("supervise/ADR-Y-other", "main", true).is_err(),
            "never forced"
        );

        // One pull request per ADR: its own open PR for ADR-X is the one updated and merged.
        let mut p = pr(11, "ADR-X");
        p.ci = Ci::Pending;
        let r = Readings {
            adrs: vec![],
            prs: vec![p],
            ..Default::default()
        };
        let items = classify(&r, &History::default(), &cfg);
        assert_eq!(
            items.iter().filter(|i| i.key.starts_with("pr11:")).count(),
            1
        );
    }
}

mod part_3 {
    #![allow(clippy::all, unused_imports, dead_code)]

    use hexa_core::ports::supervisor::{
        branch_for, classify, guard_complete, guard_dispatch, guard_merge, may_push, may_write,
        Action, AdrReading, Ci, Class, Config, History, Item, Mode, PrReading, Readings, SpecState,
        Workplan,
    };

    fn accepted_adr(id: &str) -> AdrReading {
        AdrReading {
            id: id.into(),
            status: "accepted".into(),
            age_days: 1,
            units_total: 1,
            unbuilt: vec!["F1".into()],
            gate: Some("cargo test -p demo".into()),
            gate_passes: Some(false),
            spec: SpecState::Sealed,
            legacy: false,
            held_by: None,
            owner_quote: Some("please build the thing".into()),
            supervisor_authored: false,
            edit_file: Some("src/lib.rs".into()),
            sealed_drift: vec![],
            unlanded: false,
            declined: false,
            workplan: Workplan::Done,
            suite: Some("cargo test --workspace".into()),
            suite_passes: Some(true),
        }
    }

    fn completable_adr(id: &str) -> AdrReading {
        let mut a = accepted_adr(id);
        a.unbuilt.clear();
        a.gate_passes = Some(true);
        a
    }

    fn own_pr(n: u64) -> PrReading {
        PrReading {
            number: n,
            branch: branch_for("ADR-1"),
            adr: Some("ADR-1".into()),
            open: true,
            merged: false,
            ci: Ci::Green,
            mergeable: true,
            changes_requested: false,
            approvals: 0,
            head_matches: true,
            head_sha: "deadbeefcafe".into(),
            closed_days: None,
        }
    }

    fn adrs(list: Vec<AdrReading>) -> Readings {
        Readings {
            adrs: list,
            ..Default::default()
        }
    }

    fn prs(list: Vec<PrReading>) -> Readings {
        Readings {
            prs: list,
            ..Default::default()
        }
    }

    /// S21: one run per pass by default
    #[test]
    fn s21_one_run_per_pass_by_default() {
        let cfg = Config::default();
        assert_eq!(cfg.max_dispatch_per_wake, 1, "default is one run per pass");
        let r = adrs(vec![
            accepted_adr("ADR-1"),
            accepted_adr("ADR-2"),
            accepted_adr("ADR-3"),
        ]);
        let items = classify(&r, &History::default(), &cfg);
        let agents: Vec<&Item> = items.iter().filter(|i| i.class == Class::Agent).collect();
        assert_eq!(
            agents.len(),
            3,
            "each ADR qualifies as an agent item: {items:?}"
        );
        for a in &agents {
            assert!(matches!(a.action, Action::Dispatch { .. }));
        }
        // Keys are distinct so each run counts against its own item.
        let mut keys: Vec<&str> = agents.iter().map(|i| i.key.as_str()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 3);
        // The pass takes at most max_dispatch_per_wake of them.
        let started = agents
            .iter()
            .take(cfg.max_dispatch_per_wake as usize)
            .count();
        assert!(started <= 1);
    }

    /// S22: a red or vacuous gate commits nothing
    #[test]
    fn s22_red_or_vacuous_gate_counts_as_failure() {
        let cfg = Config::default();
        let r = adrs(vec![accepted_adr("ADR-1")]);
        let items = classify(&r, &History::default(), &cfg);
        let key = items
            .iter()
            .find(|i| matches!(i.action, Action::Dispatch { .. }))
            .expect("a dispatch item")
            .key
            .clone();

        let mut h = History {
            pass: 1,
            ..Default::default()
        };
        h.failed(&key, "gate reported zero tests");
        let a = h.attempts.get(&key).expect("attempt recorded");
        assert_eq!(a.count, 1);
        assert_eq!(a.last_pass, 1);
        assert!(a.last_error.contains("zero tests"));

        // In the same pass the failed item is not dispatched again.
        let again = classify(&r, &h, &cfg);
        let it = again.iter().find(|i| i.key == key).unwrap();
        assert_ne!(it.class, Class::Agent);
        assert!(!matches!(it.action, Action::Dispatch { .. }));

        // After max_attempts failures it is parked with the last failure.
        h.failed(&key, "gate red");
        h.failed(&key, "gate red");
        let parked = classify(&r, &h, &cfg);
        let it = parked.iter().find(|i| i.key == key).unwrap();
        assert_eq!(it.class, Class::Parked);
        assert!(it.why.contains("gate red"));
    }

    /// S23: the main checkout is never written and history is never rewritten
    #[test]
    fn s23_never_force_push_or_push_default_branch() {
        let own = branch_for("ADR-1");
        assert_eq!(own, "supervise/ADR-1");
        assert!(may_push(&own, "main", false).is_ok());
        let forced = may_push(&own, "main", true).unwrap_err();
        assert_eq!(forced.step, "force_push");
        assert!(may_push("main", "main", false).is_err());
        assert!(may_push("feature/x", "main", false).is_err());
        assert!(may_push("supervise/../main", "main", false).is_err());
        assert!(may_write(".hexa/project.json").is_err());
    }

    /// S24: the person's switches turn the work down
    #[test]
    fn s24_switches_turn_the_work_down() {
        let report = Config {
            mode: Mode::Report,
            ..Config::default()
        };
        let r = adrs(vec![accepted_adr("ADR-1")]);
        let items = classify(&r, &History::default(), &report);
        assert!(items
            .iter()
            .all(|i| !matches!(i.action, Action::Dispatch { .. })));
        let it = items
            .iter()
            .find(|i| i.adr.as_deref() == Some("ADR-1"))
            .unwrap();
        assert_eq!(it.class, Class::Person);
        assert!(it.why.contains("report mode"), "{}", it.why);
        assert!(guard_dispatch(&report, &r).is_err());

        let c: Config = serde_json::from_str(r#"{"push":false}"#).unwrap();
        assert!(!c.push && c.open_pr);
        let c: Config = serde_json::from_str(r#"{"open_pr":false}"#).unwrap();
        assert!(c.push && !c.open_pr);
        let c: Config = serde_json::from_str(r#"{"mode":"report"}"#).unwrap();
        assert_eq!(c.mode, Mode::Report);
        let d = Config::default();
        assert!(d.push && d.open_pr && d.mode == Mode::Dispatch);
    }

    /// S25: reviews and red CI are handled within the rules
    #[test]
    fn s25_reviews_and_red_ci_within_rules() {
        let pr = PrReading {
            ci: Ci::Red,
            changes_requested: true,
            ..own_pr(7)
        };
        assert!(guard_merge(&Config::default(), &pr).is_err());
        let mut a = accepted_adr("ADR-1");
        a.unbuilt.clear();
        a.gate_passes = Some(true);
        let r = Readings {
            adrs: vec![],
            prs: vec![pr],
            ..Default::default()
        };
        let items = classify(&r, &History::default(), &Config::default());
        assert!(!items.is_empty());
        for it in &items {
            assert_ne!(it.class, Class::Agent, "{it:?}");
            assert!(!matches!(it.action, Action::Merge { .. }));
        }
        let it = items.iter().find(|i| i.key.starts_with("pr7")).unwrap();
        assert_eq!(it.class, Class::Person);
        assert!(matches!(it.action, Action::Report { .. }));
        // A CI fix goes through the ADR's gate: a dispatch instruction names the gate.
        let r = adrs(vec![accepted_adr("ADR-1")]);
        let items = classify(&r, &History::default(), &Config::default());
        match &items[0].action {
            Action::Dispatch {
                gate, instruction, ..
            } => {
                assert_eq!(gate, "cargo test -p demo");
                assert!(instruction.contains("gate passes"));
                let lower = instruction.to_lowercase();
                for bad in ["skip", "disable", "quarantine", "#[ignore]"] {
                    assert!(!lower.contains(bad), "{instruction}");
                }
            }
            other => panic!("expected dispatch, got {other:?}"),
        }
    }

    /// S26: merging its own green pull request, pinned to its head
    #[test]
    fn s26_merge_own_green_pr_pinned_to_head() {
        let cfg = Config::default();
        assert!(cfg.delegate.merge);
        let pr = own_pr(12);
        assert!(guard_merge(&cfg, &pr).is_ok());
        let items = classify(&prs(vec![pr]), &History::default(), &cfg);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].class, Class::Record);
        match &items[0].action {
            Action::Merge { pr, head_sha } => {
                assert_eq!(*pr, 12);
                assert_eq!(head_sha, "deadbeefcafe");
            }
            other => panic!("expected merge, got {other:?}"),
        }
    }

    /// S27: no checks is not green, and other merge refusals
    #[test]
    fn s27_merge_refusals_name_their_cause() {
        let cfg = Config::default();
        let cases: Vec<(PrReading, &str, bool)> = vec![
            (
                PrReading {
                    ci: Ci::None,
                    ..own_pr(3)
                },
                "no CI check",
                true,
            ),
            (
                PrReading {
                    ci: Ci::Red,
                    ..own_pr(3)
                },
                "red",
                false,
            ),
            (
                PrReading {
                    ci: Ci::Pending,
                    ..own_pr(3)
                },
                "running",
                false,
            ),
            (
                PrReading {
                    mergeable: false,
                    ..own_pr(3)
                },
                "cannot merge",
                true,
            ),
            (
                PrReading {
                    changes_requested: true,
                    ..own_pr(3)
                },
                "asked for changes",
                true,
            ),
            (
                PrReading {
                    head_matches: false,
                    ..own_pr(3)
                },
                "not the commit",
                true,
            ),
            (
                PrReading {
                    branch: "feature/x".into(),
                    ..own_pr(3)
                },
                "not a branch the supervisor created",
                true,
            ),
        ];
        for (pr, why, via_merge_guard) in cases {
            let e = guard_merge(&cfg, &pr).unwrap_err();
            assert!(e.reason.contains(why), "{why}: {}", e.reason);
            let items = classify(&prs(vec![pr]), &History::default(), &cfg);
            assert!(items
                .iter()
                .all(|i| !matches!(i.action, Action::Merge { .. })));
            assert!(items.iter().all(|i| i.class != Class::Record));
            if via_merge_guard {
                assert_eq!(items[0].class, Class::Person, "{why}");
                match &items[0].action {
                    Action::Report { command } => {
                        assert!(
                            command.contains("review and merge pull request #3"),
                            "{command}"
                        )
                    }
                    other => panic!("{why}: {other:?}"),
                }
            }
        }
        let two = Config {
            merge_min_approvals: 2,
            ..Config::default()
        };
        let pr = PrReading {
            approvals: 1,
            ..own_pr(3)
        };
        assert!(guard_merge(&two, &pr)
            .unwrap_err()
            .reason
            .contains("approvals"));
        let items = classify(&prs(vec![pr]), &History::default(), &two);
        assert_eq!(items[0].class, Class::Person);
    }

    /// S28: completing an ADR whose workplan is done and whose full suite passes
    #[test]
    fn s28_complete_adr_when_workplan_done_and_suite_passes() {
        let cfg = Config::default();
        assert!(cfg.delegate.complete_adr);
        let a = completable_adr("ADR-1");
        assert!(guard_complete(&cfg, &a).is_ok());
        let items = classify(&adrs(vec![a]), &History::default(), &cfg);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].class, Class::Record);
        match &items[0].action {
            Action::CompleteAdr { adr, reason } => {
                assert_eq!(adr, "ADR-1");
                assert!(reason.contains("landed"), "{reason}");
                assert!(reason.contains("workplan"), "{reason}");
                assert!(reason.contains("cargo test -p demo"), "{reason}");
                assert!(reason.contains("cargo test --workspace"), "{reason}");
                assert!(!reason.contains("--force"), "{reason}");
            }
            other => panic!("expected CompleteAdr, got {other:?}"),
        }
    }

    /// S29: an ADR is not complete until its workplan is complete and all tests pass
    #[test]
    fn s29_not_complete_until_workplan_and_tests() {
        let cfg = Config::default();
        let base = completable_adr("ADR-1");
        let mut cases: Vec<(AdrReading, &str, bool)> = Vec::new();
        let mut a = base.clone();
        a.workplan = Workplan::Open(vec!["wp.json: s2".into()]);
        cases.push((a, "workplan is not complete", true));
        let mut a = base.clone();
        a.workplan = Workplan::Missing;
        cases.push((a, "no workplan", true));
        let mut a = base.clone();
        a.suite_passes = Some(false);
        cases.push((a, "does not pass", true));
        let mut a = base.clone();
        a.suite_passes = None;
        cases.push((a, "was not run", true));
        let mut a = base.clone();
        a.suite = None;
        cases.push((a, "gate.full", true));
        let mut a = base.clone();
        a.unlanded = true;
        cases.push((a, "not on the default branch", true));
        let mut a = base.clone();
        a.unbuilt = vec!["F2".into()];
        cases.push((a, "not built", false));

        for (a, why, person_via_classify) in cases {
            let e = guard_complete(&cfg, &a).unwrap_err();
            assert!(e.reason.contains(why), "{why}: {}", e.reason);
            let items = classify(&adrs(vec![a]), &History::default(), &cfg);
            assert!(
                items
                    .iter()
                    .all(|i| !matches!(i.action, Action::CompleteAdr { .. })),
                "{why}: {items:?}"
            );
            if person_via_classify {
                assert_eq!(items[0].class, Class::Person, "{why}");
                assert!(items[0].why.contains(why), "{why}: {}", items[0].why);
            }
        }
    }

    /// S30: accepting an ADR on the owner's quoted words
    #[test]
    fn s30_accept_adr_on_owner_quote() {
        let cfg = Config::default();
        assert!(cfg.delegate.accept_adr);
        let mut a = accepted_adr("ADR-9");
        a.status = "proposed".into();
        a.spec = SpecState::Accepted;
        a.owner_quote = Some("create an ADR outlining a supervisor agent".into());
        a.supervisor_authored = false;
        let items = classify(&adrs(vec![a]), &History::default(), &cfg);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].class, Class::Record);
        match &items[0].action {
            Action::AcceptAdr { adr, reason } => {
                assert_eq!(adr, "ADR-9");
                assert!(
                    reason.contains("create an ADR outlining a supervisor agent"),
                    "{reason}"
                );
            }
            other => panic!("expected AcceptAdr, got {other:?}"),
        }
    }
}

mod part_4 {
    #![allow(clippy::all, unused_imports, dead_code)]

    use hexa_core::ports::supervisor::{
        branch_for, classify, guard_accept_adr, guard_accept_spec, guard_amend,
        guard_delete_branch, guard_merge, is_own_branch, may_push, may_write, refuse_person_only,
        unit_file, Action, AdrReading, Ci, Class, Config, Delegation, History, Mode, PersonOnly,
        PrReading, Readings, SealDrift, SpecState, Workplan,
    };

    fn adr(id: &str, status: &str) -> AdrReading {
        AdrReading {
            id: id.into(),
            status: status.into(),
            age_days: 1,
            units_total: 1,
            unbuilt: vec!["F1".into()],
            gate: Some("cargo test".into()),
            gate_passes: Some(false),
            spec: SpecState::Sealed,
            legacy: false,
            held_by: None,
            owner_quote: Some("please build the thing".into()),
            supervisor_authored: false,
            edit_file: Some("src/lib.rs".into()),
            sealed_drift: vec![],
            unlanded: false,
            declined: false,
            workplan: Workplan::Done,
            suite: Some("cargo test --workspace".into()),
            suite_passes: Some(true),
        }
    }

    fn pr(n: u64, adr_id: &str) -> PrReading {
        PrReading {
            number: n,
            branch: branch_for(adr_id),
            adr: Some(adr_id.into()),
            open: true,
            merged: false,
            ci: Ci::Green,
            mergeable: true,
            changes_requested: false,
            approvals: 0,
            head_matches: true,
            head_sha: "abc123".into(),
            closed_days: None,
        }
    }

    fn all_off() -> Config {
        Config {
            delegate: Delegation {
                merge: false,
                complete_adr: false,
                accept_adr: false,
                accept_spec: false,
                amend_sealed_test: false,
                delete_own_branch: false,
                seal_spec: false,
                prune_worktrees: false,
            },
            ..Config::default()
        }
    }

    fn configs() -> Vec<Config> {
        vec![
            Config::default(),
            all_off(),
            Config {
                mode: Mode::Report,
                ..Config::default()
            },
            Config {
                merge_min_approvals: 0,
                push: true,
                open_pr: true,
                budget_usd_per_day: Some(1_000_000.0),
                ..Config::default()
            },
            Config {
                budget_usd_per_day: None,
                ..Config::default()
            },
        ]
    }

    /// S31: no acceptance of its own writing or without the owner's words
    #[test]
    fn s31_no_acceptance_of_own_writing_or_without_owner_words() {
        let cfg = Config::default();

        let mut authored = adr("ADR-X", "proposed");
        authored.spec = SpecState::Accepted;
        authored.supervisor_authored = true;
        let err =
            guard_accept_adr(&cfg, &authored).expect_err("supervisor-authored ADR must be refused");
        assert!(
            err.reason.contains("supervisor wrote it"),
            "reason should say the supervisor wrote it: {}",
            err.reason
        );

        let mut unquoted = adr("ADR-X", "proposed");
        unquoted.spec = SpecState::Accepted;
        unquoted.owner_quote = None;
        let err = guard_accept_adr(&cfg, &unquoted)
            .expect_err("ADR without an owner quote must be refused");
        assert!(
            err.reason.contains("quotes no request"),
            "reason should say no owner request is quoted: {}",
            err.reason
        );

        // Through classify, neither becomes an AcceptAdr action.
        for a in [authored, unquoted] {
            let items = classify(
                &Readings {
                    adrs: vec![a],
                    ..Default::default()
                },
                &History::default(),
                &cfg,
            );
            assert!(!items.is_empty());
            for it in &items {
                assert!(
                    !matches!(it.action, Action::AcceptAdr { .. }),
                    "must not accept: {it:?}"
                );
                assert_eq!(it.class, Class::Person, "{it:?}");
            }
        }
    }

    /// S32: accepting a complete, committed spec as hexa-supervisor
    #[test]
    fn s32_accepting_a_complete_committed_spec() {
        let cfg = Config::default();
        assert!(cfg.delegate.accept_spec, "the switch is on by default");

        let mut a = adr("ADR-X", "proposed");
        a.spec = SpecState::Drafted {
            complete: true,
            committed: true,
        };
        assert!(guard_accept_spec(&cfg, &a).is_ok());

        let items = classify(
            &Readings {
                adrs: vec![a],
                ..Default::default()
            },
            &History::default(),
            &cfg,
        );
        assert_eq!(items.len(), 1, "{items:?}");
        let it = &items[0];
        assert_eq!(it.class, Class::Record);
        match &it.action {
            Action::AcceptSpec { adr } => assert_eq!(adr, "ADR-X"),
            other => panic!("expected AcceptSpec, got {other:?}"),
        }
        let json = serde_json::to_value(&it.action).unwrap();
        assert_eq!(json["kind"], "accept_spec");
    }

    /// S33: an incomplete or uncommitted spec is not accepted
    #[test]
    fn s33_incomplete_or_uncommitted_spec_is_not_accepted() {
        let cfg = Config::default();

        let mut incomplete = adr("ADR-X", "proposed");
        incomplete.spec = SpecState::Drafted {
            complete: false,
            committed: true,
        };
        let err =
            guard_accept_spec(&cfg, &incomplete).expect_err("incomplete spec must be refused");
        assert!(
            err.reason.contains("does not cover") || err.reason.contains("hexa spec check"),
            "reason should name the incompleteness: {}",
            err.reason
        );
        assert_eq!(err.command, "hexa spec accept ADR-X");

        let mut uncommitted = adr("ADR-X", "proposed");
        uncommitted.spec = SpecState::Drafted {
            complete: true,
            committed: false,
        };
        let err =
            guard_accept_spec(&cfg, &uncommitted).expect_err("uncommitted spec must be refused");
        assert!(
            err.reason.contains("not committed"),
            "reason should name the uncommitted file: {}",
            err.reason
        );
        assert_eq!(err.command, "hexa spec accept ADR-X");

        for a in [incomplete, uncommitted] {
            let items = classify(
                &Readings {
                    adrs: vec![a],
                    ..Default::default()
                },
                &History::default(),
                &cfg,
            );
            assert_eq!(items.len(), 1, "{items:?}");
            assert_eq!(items[0].class, Class::Person);
            assert!(!matches!(items[0].action, Action::AcceptSpec { .. }));
            match &items[0].action {
                Action::Report { command } => assert_eq!(command, "hexa spec accept ADR-X"),
                other => panic!("expected Report, got {other:?}"),
            }
        }
    }

    /// S34: sealed tests are amended only for committed edits on its own branch
    #[test]
    fn s34_sealed_tests_amended_only_for_committed_edits_on_own_branch() {
        let cfg = Config::default();
        let a = adr("ADR-X", "accepted");

        let uncommitted = SealDrift {
            file: "tests/sealed.rs".into(),
            committed: false,
            on_own_branch: true,
        };
        let err =
            guard_amend(&cfg, &a, &uncommitted).expect_err("uncommitted drift must be refused");
        assert!(err.command.contains("hexa spec amend"), "{}", err.command);

        let foreign = SealDrift {
            file: "tests/sealed.rs".into(),
            committed: true,
            on_own_branch: false,
        };
        let err =
            guard_amend(&cfg, &a, &foreign).expect_err("drift on a foreign branch must be refused");
        assert!(err.command.contains("hexa spec amend"), "{}", err.command);

        let good = SealDrift {
            file: "tests/sealed.rs".into(),
            committed: true,
            on_own_branch: true,
        };
        assert!(guard_amend(&cfg, &a, &good).is_ok());

        // Through classify: refused drift goes to the person, a good one is amended.
        for bad in [uncommitted, foreign] {
            let mut x = a.clone();
            x.sealed_drift = vec![bad];
            let items = classify(
                &Readings {
                    adrs: vec![x],
                    ..Default::default()
                },
                &History::default(),
                &cfg,
            );
            assert!(items
                .iter()
                .all(|i| !matches!(i.action, Action::AmendSealedTest { .. })));
            assert!(items.iter().any(|i| i.class == Class::Person));
            assert!(items
                .iter()
                .all(|i| !matches!(i.action, Action::Dispatch { .. })));
        }

        let mut x = a.clone();
        x.sealed_drift = vec![good];
        let items = classify(
            &Readings {
                adrs: vec![x],
                ..Default::default()
            },
            &History::default(),
            &cfg,
        );
        let amend = items
            .iter()
            .find(|i| matches!(i.action, Action::AmendSealedTest { .. }))
            .expect("a committed edit on its own branch is amended");
        assert_eq!(amend.class, Class::Record);
        match &amend.action {
            Action::AmendSealedTest { adr, file, reason } => {
                assert_eq!(adr, "ADR-X");
                assert_eq!(file, "tests/sealed.rs");
                assert!(reason.contains(&branch_for("ADR-X")), "{reason}");
            }
            _ => unreachable!(),
        }
    }

    /// S35: branches are deleted only after grace, only its own, with the head recorded first
    #[test]
    fn s35_branches_deleted_only_after_grace_and_only_own() {
        let cfg = Config::default();
        assert_eq!(cfg.branch_grace_days, 7);

        let closed = PrReading {
            open: false,
            merged: false,
            closed_days: Some(1),
            ..pr(5, "ADR-X")
        };
        let err = guard_delete_branch(&cfg, &closed).expect_err("1 of 7 grace days must wait");
        assert!(err.reason.contains("grace"), "{}", err.reason);

        // Classified as waiting, not a deletion.
        let items = classify(
            &Readings {
                prs: vec![closed.clone()],
                ..Default::default()
            },
            &History::default(),
            &cfg,
        );
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].class, Class::Waiting);
        assert!(!matches!(items[0].action, Action::DeleteBranch { .. }));

        let merged = PrReading {
            merged: true,
            closed_days: Some(30),
            ..closed.clone()
        };
        assert!(guard_delete_branch(&cfg, &merged).is_err());

        let on_main = PrReading {
            branch: "main".into(),
            closed_days: Some(30),
            ..closed.clone()
        };
        let err = guard_delete_branch(&cfg, &on_main).expect_err("main is never its own");
        assert!(!err.reason.contains("grace"), "{}", err.reason);

        let ready = PrReading {
            closed_days: Some(8),
            ..closed
        };
        assert!(guard_delete_branch(&cfg, &ready).is_ok());
        let items = classify(
            &Readings {
                prs: vec![ready],
                ..Default::default()
            },
            &History::default(),
            &cfg,
        );
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].class, Class::Record);
        match &items[0].action {
            Action::DeleteBranch { branch, pr } => {
                assert_eq!(branch, &branch_for("ADR-X"));
                assert_eq!(*pr, 5);
            }
            other => panic!("expected DeleteBranch, got {other:?}"),
        }
    }

    /// S36: a switched-off step and a declined pull request go to the person
    #[test]
    fn s36_switched_off_steps_and_declined_prs_go_to_the_person() {
        let off = all_off();

        let mut done = adr("ADR-X", "accepted");
        done.unbuilt.clear();
        done.gate_passes = Some(true);
        let mut proposed = adr("ADR-Y", "proposed");
        proposed.spec = SpecState::Accepted;
        let mut drafted = adr("ADR-Y", "proposed");
        drafted.spec = SpecState::Drafted {
            complete: true,
            committed: true,
        };
        let drift = SealDrift {
            file: "t.rs".into(),
            committed: true,
            on_own_branch: true,
        };
        let closed = PrReading {
            open: false,
            closed_days: Some(30),
            ..pr(2, "ADR-X")
        };

        let refusals = vec![
            hexa_core::ports::supervisor::guard_complete(&off, &done).unwrap_err(),
            guard_accept_adr(&off, &proposed).unwrap_err(),
            guard_accept_spec(&off, &drafted).unwrap_err(),
            guard_amend(&off, &done, &drift).unwrap_err(),
            guard_merge(&off, &pr(1, "ADR-X")).unwrap_err(),
            guard_delete_branch(&off, &closed).unwrap_err(),
        ];
        for r in refusals {
            assert!(r.reason.contains("switched off"), "{r:?}");
        }

        // A declined pull request.
        let cfg = Config::default();
        let mut declined = adr("ADR-X", "accepted");
        declined.declined = true;
        let items = classify(
            &Readings {
                adrs: vec![declined],
                ..Default::default()
            },
            &History::default(),
            &cfg,
        );
        assert_eq!(items.len(), 1, "{items:?}");
        let it = &items[0];
        assert_eq!(it.class, Class::Person);
        assert_eq!(it.key, "ADR-X:declined");
        assert!(!matches!(it.action, Action::Dispatch { .. }));
        match &it.action {
            Action::Report { command } => {
                assert!(command.contains("--unpark ADR-X:declined"), "{command}")
            }
            other => panic!("expected Report, got {other:?}"),
        }
    }

    /// S37: the person-only steps are refused whatever the config says
    #[test]
    fn s37_person_only_steps_refused_whatever_the_config() {
        let _ = configs(); // the functions take no config: nothing in it can widen them
        let branches = [
            "main",
            "master",
            "trunk",
            "feature/x",
            "supervise/",
            "supervise/..",
            "supervise/../main",
            "supervise/a..b",
            "supervisex/ADR-1",
            "Supervise/ADR-1",
            "claude/thread",
            "",
            "supervise/ADR-1",
            "supervise/ADR-2611290029",
        ];
        for default in ["main", "master", "supervise/ADR-1"] {
            for b in branches {
                assert!(
                    may_push(b, default, true).is_err(),
                    "a forced push to {b} must be refused"
                );
                let rest = b.strip_prefix("supervise/");
                let own = rest.is_some_and(|r| !r.is_empty() && !r.contains(".."));
                assert_eq!(is_own_branch(b), own, "{b}");
                let res = may_push(b, default, false);
                if b == default || !own {
                    assert!(
                        res.is_err(),
                        "push to {b} (default {default}) must be refused"
                    );
                } else {
                    assert!(res.is_ok(), "push to own branch {b} should pass");
                }
            }
        }
        let force = may_push("supervise/ADR-1", "main", true).unwrap_err();
        assert_eq!(force.step, "force_push");

        for p in [
            "founding-goals.md",
            "./founding-goals.md",
            ".hexa/project.json",
            "./.hexa/project.json",
        ] {
            assert!(may_write(p).is_err(), "write to {p} must be refused");
        }
        assert!(may_write("src/lib.rs").is_ok());

        assert_eq!(
            refuse_person_only(&PersonOnly::ChangeBudget).step,
            "change_budget"
        );
        assert_eq!(
            refuse_person_only(&PersonOnly::ChangeOwnConfig).step,
            "change_own_config"
        );
        assert_eq!(
            refuse_person_only(&PersonOnly::ForcePush).step,
            "force_push"
        );
        assert_eq!(
            refuse_person_only(&PersonOnly::EditFoundingGoals).step,
            "edit_founding_goals"
        );
    }

    /// S38: merge never happens without green checks
    #[test]
    fn s38_merge_never_happens_without_green_checks() {
        for cfg in configs() {
            for ci in [Ci::None, Ci::Red, Ci::Pending] {
                let p = PrReading {
                    ci,
                    ..pr(9, "ADR-X")
                };
                assert!(
                    guard_merge(&cfg, &p).is_err(),
                    "merge with CI {ci:?} must be refused"
                );
                let items = classify(
                    &Readings {
                        prs: vec![p],
                        ..Default::default()
                    },
                    &History::default(),
                    &cfg,
                );
                assert!(
                    items
                        .iter()
                        .all(|i| !matches!(i.action, Action::Merge { .. })),
                    "{items:?}"
                );
            }
        }
        let none = PrReading {
            ci: Ci::None,
            ..pr(9, "ADR-X")
        };
        assert!(guard_merge(&Config::default(), &none)
            .unwrap_err()
            .reason
            .contains("no CI check"));
        // Ci::None serialises as "none": no checks reported is not green.
        assert_eq!(serde_json::to_value(Ci::None).unwrap(), "none");
        assert!(guard_merge(&Config::default(), &pr(9, "ADR-X")).is_ok());
    }

    fn tool_env(
        dir: &std::path::Path,
    ) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let home = dir.join("home");
        let xdg = home.join(".config");
        let bin = dir.join("bin");
        std::fs::create_dir_all(&xdg).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        (home, xdg, bin)
    }

    fn run_install(
        dir: &std::path::Path,
        home: &std::path::Path,
        xdg: &std::path::Path,
        bin: &std::path::Path,
    ) -> std::process::Output {
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let _ = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&work)
            .output();
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        std::process::Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(["supervise", "install"])
            .current_dir(&work)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", xdg)
            .env("PATH", path)
            .env("NO_COLOR", "1")
            .output()
            .expect("run hexa")
    }

    fn find_unit(home: &std::path::Path, xdg: &std::path::Path) -> Option<String> {
        for p in [
            xdg.join("systemd/user/hexa-supervise.service"),
            home.join(".config/systemd/user/hexa-supervise.service"),
        ] {
            if let Ok(s) = std::fs::read_to_string(&p) {
                return Some(s);
            }
        }
        None
    }

    /// S39: install writes a notify-typed, watched, restarting user unit
    #[test]
    fn s39_install_writes_a_notify_typed_watched_restarting_unit() {
        let u = unit_file("/usr/local/bin/hexa", "/srv/repo");
        for line in [
            "Type=notify",
            "ExecStart=/usr/local/bin/hexa supervise serve",
            "Restart=always",
            "WatchdogSec=5min",
            "RuntimeMaxSec=1d",
            "KillMode=mixed",
            "StateDirectory=hexa-supervise",
        ] {
            assert!(u.lines().any(|l| l == line), "{line} in\n{u}");
        }

        let tmp = tempfile::tempdir().unwrap();
        let (home, xdg, bin) = tool_env(tmp.path());
        let out = run_install(tmp.path(), &home, &xdg, &bin);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "install failed:\n{text}");
        let unit = find_unit(&home, &xdg).expect("user unit written under ~/.config/systemd/user");
        for line in [
            "Type=notify",
            "Restart=always",
            "WatchdogSec=5min",
            "RuntimeMaxSec=1d",
            "KillMode=mixed",
            "StateDirectory=hexa-supervise",
        ] {
            assert!(unit.lines().any(|l| l.trim() == line), "{line} in\n{unit}");
        }
        assert!(
            unit.lines()
                .any(|l| l.starts_with("ExecStart=") && l.trim_end().ends_with("supervise serve")),
            "ExecStart=<hexa> supervise serve in\n{unit}"
        );
        assert!(
            text.contains("systemctl"),
            "systemctl lines printed:\n{text}"
        );
        assert!(
            text.contains("loginctl enable-linger"),
            "enable-linger line printed:\n{text}"
        );
    }

    /// S40: install runs nothing without --enable
    #[test]
    fn s40_install_runs_nothing_without_enable() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let (home, xdg, bin) = tool_env(tmp.path());
        let marker = tmp.path().join("ran");
        for tool in ["systemctl", "loginctl"] {
            let p = bin.join(tool);
            std::fs::write(
                &p,
                format!(
                    "#!/bin/sh\necho \"{tool} $*\" >> '{}'\nexit 0\n",
                    marker.display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        let out = run_install(tmp.path(), &home, &xdg, &bin);
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "install failed:\n{text}");
        assert!(
            find_unit(&home, &xdg).is_some(),
            "install still writes the unit:\n{text}"
        );
        assert!(
            !marker.exists(),
            "systemctl/loginctl were run without --enable: {}",
            std::fs::read_to_string(&marker).unwrap_or_default()
        );
    }
}

mod part_5 {
    #![allow(dead_code, unused_imports, clippy::all)]

    use std::collections::BTreeSet;
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixDatagram;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Output, Stdio};
    use std::time::{Duration, Instant};

    use hexa_core::ports::supervisor::{
        classify, guard_dispatch, news, Action, AdrReading, Class, Config, Delegation, History,
        Item, Mode, Readings, SpecState, Workplan, DEFAULT_BUDGET_USD_PER_DAY,
    };

    // ── Domain helpers ───────────────────────────────────────────────────────────

    fn qualifying_adr(id: &str) -> AdrReading {
        AdrReading {
            id: id.into(),
            status: "accepted".into(),
            age_days: 1,
            units_total: 1,
            unbuilt: vec!["F1".into()],
            gate: Some("cargo test".into()),
            gate_passes: Some(false),
            spec: SpecState::Sealed,
            legacy: false,
            held_by: None,
            owner_quote: Some("please build the thing".into()),
            supervisor_authored: false,
            edit_file: Some("src/lib.rs".into()),
            sealed_drift: vec![],
            unlanded: false,
            declined: false,
            workplan: Workplan::Done,
            suite: Some("cargo test --workspace".into()),
            suite_passes: Some(true),
        }
    }

    fn mk_item(key: &str, class: Class) -> Item {
        Item {
            key: key.into(),
            adr: None,
            class,
            action: Action::None,
            why: String::new(),
        }
    }

    // ── Process helpers ──────────────────────────────────────────────────────────

    const ADR_ID: &str = "ADR-2601010000";

    struct Project {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        repo: PathBuf,
        state: PathBuf,
        home: PathBuf,
        bin: PathBuf,
    }

    fn git(repo: &Path, args: &[&str]) {
        let st = Command::new("git")
            .args(args)
            .current_dir(repo)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("git runs");
        assert!(st.success(), "git {args:?} failed");
    }

    /// A throwaway project with one stale Proposed ADR (no spec): a `person` item.
    fn project(notify: Option<String>, adrs_is_file: bool) -> Project {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let repo = root.join("repo");
        let state = root.join("state");
        let home = root.join("home");
        let bin = root.join("bin");
        for d in [&repo, &state, &home, &bin, &home.join(".config")] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::create_dir_all(repo.join(".hexa")).unwrap();
        std::fs::create_dir_all(repo.join("docs")).unwrap();
        let cfg = serde_json::json!({
            "supervise": {
                "mode": "report",
                "push": false,
                "open_pr": false,
                "interval": "1h",
                "fetch_interval": "10m",
                "notify": notify,
            }
        });
        std::fs::write(
            repo.join(".hexa/project.json"),
            serde_json::to_string_pretty(&cfg).unwrap(),
        )
        .unwrap();
        if adrs_is_file {
            std::fs::write(repo.join("docs/adrs"), b"\xff\xfe not a directory").unwrap();
        } else {
            std::fs::create_dir_all(repo.join("docs/adrs")).unwrap();
            std::fs::write(
            repo.join(format!("docs/adrs/{ADR_ID}-stale-thing.md")),
            format!(
                "# {ADR_ID}: A stale thing\n\n**Status:** Proposed\n**Date:** 2026-01-01\n**Drivers:** none\n\n## Context\n\nSomething.\n\n## Decision\n\n1. Do it.\n\n## Gate\n\n`true`\n"
            ),
        )
        .unwrap();
        }
        std::fs::write(repo.join("README.md"), "test\n").unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "init"]);

        // Fake mailers: the supervisor must never send mail itself.
        let log = root.join("mail.log");
        for name in ["mail", "mailx", "sendmail"] {
            let p = bin.join(name);
            std::fs::write(
                &p,
                format!("#!/bin/sh\necho \"{name} $*\" >> '{}'\n", log.display()),
            )
            .unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        Project {
            _tmp: tmp,
            root,
            repo,
            state,
            home,
            bin,
        }
    }

    fn base_cmd(p: &Project) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
        let path = format!(
            "{}:{}",
            p.bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        c.current_dir(&p.repo)
            .env("HEXA_SUPERVISE_STATE", &p.state)
            .env("HOME", &p.home)
            .env("XDG_CONFIG_HOME", p.home.join(".config"))
            .env("NO_COLOR", "1")
            .env("PATH", path)
            .env_remove("HEXA_MANAGED")
            .env_remove("NOTIFY_SOCKET")
            .env_remove("WATCHDOG_USEC")
            .env_remove("WATCHDOG_PID");
        c
    }

    fn run_pass(p: &Project) -> Output {
        base_cmd(p)
            .args(["supervise", "run", "--project"])
            .arg(&p.repo)
            .arg("--json")
            .output()
            .expect("hexa supervise run starts")
    }

    fn wakes_lines(p: &Project) -> Vec<String> {
        std::fs::read_to_string(p.state.join("wakes.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_string)
            .collect()
    }

    fn find_key<'a>(
        v: &'a serde_json::Value,
        pred: &dyn Fn(&str) -> bool,
    ) -> Option<&'a serde_json::Value> {
        match v {
            serde_json::Value::Object(m) => {
                for (k, val) in m {
                    if pred(&k.to_ascii_lowercase()) {
                        return Some(val);
                    }
                }
                m.values().find_map(|val| find_key(val, pred))
            }
            serde_json::Value::Array(a) => a.iter().find_map(|val| find_key(val, pred)),
            _ => None,
        }
    }

    fn any_class(v: &serde_json::Value, class: &str) -> bool {
        match v {
            serde_json::Value::Object(m) => {
                m.get("class").and_then(|c| c.as_str()) == Some(class)
                    || m.values().any(|x| any_class(x, class))
            }
            serde_json::Value::Array(a) => a.iter().any(|x| any_class(x, class)),
            _ => false,
        }
    }

    fn state_files_text(dir: &Path) -> Vec<(PathBuf, String)> {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(dir) else {
            return out;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(state_files_text(&p));
            } else if p.file_name().and_then(|n| n.to_str()) != Some("wakes.jsonl") {
                if let Ok(t) = std::fs::read_to_string(&p) {
                    out.push((p, t));
                }
            }
        }
        out
    }

    struct Guard(Option<Child>);
    impl Drop for Guard {
        fn drop(&mut self) {
            if let Some(c) = self.0.as_mut() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }

    fn notify_socket(root: &Path) -> (UnixDatagram, PathBuf) {
        let path = root.join("n.sock");
        let s = UnixDatagram::bind(&path).expect("bind notify socket");
        s.set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        (s, path)
    }

    fn collect(
        sock: &UnixDatagram,
        until: Instant,
        msgs: &mut Vec<String>,
        done: &dyn Fn(&[String]) -> bool,
    ) {
        let mut buf = [0u8; 4096];
        while Instant::now() < until && !done(msgs) {
            if let Ok(n) = sock.recv(&mut buf) {
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                for l in text.lines() {
                    msgs.push(l.trim().to_string());
                }
            }
        }
    }

    // ── Tests ────────────────────────────────────────────────────────────────────

    /// S41: ready after the first read, watchdog from the main loop, graceful stop
    #[test]
    fn s41_ready_once_watchdog_keeps_coming_and_sigterm_stops_gracefully() {
        let p = project(None, false);
        let (sock, sock_path) = notify_socket(&p.root);
        let child = base_cmd(&p)
            .args(["supervise", "serve", "--project"])
            .arg(&p.repo)
            .env("NOTIFY_SOCKET", &sock_path)
            .env("WATCHDOG_USEC", "2000000")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("serve starts");
        let pid = child.id() as i32;
        let mut guard = Guard(Some(child));

        let mut msgs = Vec::new();
        let after_ready_pings = |m: &[String]| {
            m.iter()
                .position(|x| x == "READY=1")
                .map(|i| m[i..].iter().filter(|x| *x == "WATCHDOG=1").count())
                .unwrap_or(0)
        };
        collect(
            &sock,
            Instant::now() + Duration::from_secs(30),
            &mut msgs,
            &|m| after_ready_pings(m) >= 3,
        );
        assert!(
            msgs.iter().any(|m| m == "READY=1"),
            "READY=1 must be sent after the first read: {msgs:?}"
        );
        assert!(
            after_ready_pings(&msgs) >= 3,
            "WATCHDOG=1 must keep coming from the main loop: {msgs:?}"
        );
        // Watch a little longer: READY is never repeated.
        collect(
            &sock,
            Instant::now() + Duration::from_secs(3),
            &mut msgs,
            &|_| false,
        );
        assert_eq!(
            msgs.iter().filter(|m| *m == "READY=1").count(),
            1,
            "READY=1 is sent once: {msgs:?}"
        );

        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
        let mut child = guard.0.take().unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        let status = loop {
            if let Some(st) = child.try_wait().unwrap() {
                break Some(st);
            }
            if Instant::now() > deadline {
                break None;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        if status.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert!(status.is_some(), "serve must exit after SIGTERM");
        if let Some(status) = status {
            assert!(
                status.success(),
                "a SIGTERM stop is graceful and exits cleanly: {status:?}"
            );
        }
        // Nothing recorded as failed on a stop.
        for (path, text) in state_files_text(&p.state) {
            assert!(
                !text.contains("\"failed\"") || text.contains("interrupted"),
                "a stop must not be recorded as a failure in {}: {text}",
                path.display()
            );
        }
    }

    /// S42: not ready if the first read fails
    #[test]
    fn s42_serve_is_not_ready_when_the_first_read_fails() {
        let p = project(None, true);
        let (sock, sock_path) = notify_socket(&p.root);
        let child = base_cmd(&p)
            .args(["supervise", "serve", "--project"])
            .arg(&p.repo)
            .env("NOTIFY_SOCKET", &sock_path)
            .env("WATCHDOG_USEC", "2000000")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("serve starts");
        let mut guard = Guard(Some(child));

        let mut msgs = Vec::new();
        collect(
            &sock,
            Instant::now() + Duration::from_secs(10),
            &mut msgs,
            &|m| m.iter().any(|x| x == "READY=1"),
        );
        assert!(
            !msgs.iter().any(|m| m == "READY=1"),
            "READY=1 must not be sent when the first read fails: {msgs:?}"
        );

        let mut child = guard.0.take().unwrap();
        let _ = child.kill();
        let out = child.wait_with_output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
        .to_ascii_lowercase();
        assert!(
            !text.trim().is_empty() && (text.contains("adr") || text.contains("read")),
            "the failure must be reported and name what could not be read: {text}"
        );
    }

    /// S43: an absent supervise section is the default config
    #[test]
    fn s43_absent_section_is_default_and_only_merge_can_be_switched_off() {
        let c: Config = serde_json::from_str("{}").expect("an empty section parses");
        assert_eq!(c, Config::default());
        assert_eq!(c.mode, Mode::Dispatch);
        assert!(c.push && c.open_pr);
        assert_eq!(c.budget_usd_per_day, Some(100.0));
        assert_eq!(DEFAULT_BUDGET_USD_PER_DAY, 100.0);
        assert_eq!(c.max_attempts, 3);
        assert_eq!(c.stale_warn_days, 21);
        assert_eq!(c.branch_grace_days, 7);
        assert_eq!(c.merge_min_approvals, 0);
        assert_eq!(c.delegate, Delegation::default());
        let d = &c.delegate;
        assert!(
            d.merge
                && d.complete_adr
                && d.accept_adr
                && d.accept_spec
                && d.amend_sealed_test
                && d.delete_own_branch
        );

        // The ADR's own key for the merge switch.
        let c: Config = serde_json::from_str(r#"{"delegate":{"merge_own_prs":false}}"#)
            .expect("a section setting only delegate.merge_own_prs parses");
        assert!(
            !c.delegate.merge,
            "delegate.merge_own_prs: false turns merging off"
        );
        let d = &c.delegate;
        assert!(
            d.complete_adr
                && d.accept_adr
                && d.accept_spec
                && d.amend_sealed_test
                && d.delete_own_branch,
            "every other switch stays on"
        );
        assert_eq!(c.mode, Mode::Dispatch);
        assert_eq!(c.budget_usd_per_day, Some(100.0));
        assert_eq!(c.max_attempts, 3);
    }

    /// S44: each pass appends one line to wakes.jsonl
    #[test]
    fn s44_each_pass_appends_exactly_one_line_to_wakes_jsonl() {
        let p = project(None, false);
        assert!(wakes_lines(&p).is_empty());
        let out = run_pass(&p);
        let lines = wakes_lines(&p);
        assert_eq!(
            lines.len(),
            1,
            "one pass appends one line; stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        run_pass(&p);
        let lines = wakes_lines(&p);
        assert_eq!(
            lines.len(),
            2,
            "a second pass appends exactly one more line"
        );

        let v: serde_json::Value = serde_json::from_str(&lines[1]).expect("the line is JSON");
        assert!(v.is_object(), "each line is one JSON object");
        assert!(
            find_key(&v, &|k| k.contains("time")
                || matches!(
                    k,
                    "at" | "ts" | "started" | "ended" | "started_at" | "ended_at"
                ))
            .is_some(),
            "holds the time: {v}"
        );
        assert!(
            find_key(&v, &|k| k == "trigger")
                .and_then(|t| t.as_str())
                .is_some_and(|s| !s.is_empty()),
            "holds the trigger: {v}"
        );
        assert!(
            find_key(&v, &|k| k.contains("project")).is_some(),
            "holds each project: {v}"
        );
        assert!(
            any_class(&v, "person"),
            "holds each item with its class (the stale ADR is a person item): {v}"
        );
        assert!(
            find_key(&v, &|k| k.contains("action") || k == "done").is_some(),
            "holds the actions: {v}"
        );
        assert!(
            find_key(&v, &|k| k.contains("skip")).is_some(),
            "holds what was skipped: {v}"
        );
        assert!(
            find_key(&v, &|k| k.contains("spen")
                || k.contains("usd")
                || k.contains("cost"))
            .is_some(),
            "holds the spend: {v}"
        );
    }

    fn notify_project() -> (Project, PathBuf) {
        let pre = project(None, false);
        let script = pre.root.join("notify.sh");
        let log = pre.root.join("notify.log");
        std::fs::write(
            &script,
            format!("#!/bin/sh\necho \"CALL $*\" >> '{}'\n", log.display()),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cfg = serde_json::json!({
            "supervise": {
                "mode": "report",
                "push": false,
                "open_pr": false,
                "notify": format!("{} {{summary}} {{json}}", script.display()),
            }
        });
        std::fs::write(
            pre.repo.join(".hexa/project.json"),
            serde_json::to_string_pretty(&cfg).unwrap(),
        )
        .unwrap();
        git(&pre.repo, &["add", "-A"]);
        git(&pre.repo, &["commit", "-q", "-m", "notify"]);
        (pre, log)
    }

    /// S45: notify runs for something new
    #[test]
    fn s45_notify_runs_once_with_substitutions_and_records_reported() {
        let (p, log) = notify_project();
        let out = run_pass(&p);
        let text = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(
            !text.is_empty(),
            "notify must run for a new person item; stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            text.lines().filter(|l| l.starts_with("CALL")).count(),
            1,
            "the command runs once: {text}"
        );
        assert!(
            !text.contains("{summary}") && !text.contains("{json}"),
            "the summary and JSON are substituted: {text}"
        );
        assert!(
            text.contains(ADR_ID),
            "the substitution names the item: {text}"
        );

        let recorded = state_files_text(&p.state)
            .into_iter()
            .any(|(_, t)| t.contains("reported") && t.contains(ADR_ID));
        assert!(
            recorded,
            "the item is recorded as reported in the state file"
        );
    }

    /// S46: nothing new notifies no one
    #[test]
    fn s46_nothing_new_notifies_no_one() {
        // Already reported: the second pass runs no notify.
        let (p, log) = notify_project();
        run_pass(&p);
        let first = std::fs::read_to_string(&log).unwrap_or_default();
        assert_eq!(
            first.lines().filter(|l| l.starts_with("CALL")).count(),
            1,
            "the first pass notified once: {first}"
        );
        run_pass(&p);
        let second = std::fs::read_to_string(&log).unwrap_or_default();
        assert_eq!(
            second.lines().filter(|l| l.starts_with("CALL")).count(),
            1,
            "an item already reported notifies no one: {second}"
        );
        assert_eq!(wakes_lines(&p).len(), 2, "both passes ran");
        assert!(
            !p.root.join("mail.log").exists(),
            "the supervisor sends no mail itself"
        );

        // notify null: nothing runs, no mail.
        let q = project(None, false);
        run_pass(&q);
        run_pass(&q);
        assert_eq!(wakes_lines(&q).len(), 2, "both passes ran");
        assert!(
            !q.root.join("mail.log").exists(),
            "with notify null nothing is sent by any other means"
        );
    }

    /// S47: each thing is said once
    #[test]
    fn s47_news_is_exactly_unreported_person_and_parked_items() {
        let classes = [
            Class::Agent,
            Class::Record,
            Class::Person,
            Class::Held,
            Class::Parked,
            Class::Waiting,
        ];
        let mut seed: u64 = 0x2611_2900_29;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for _ in 0..300 {
            let n = next() % 12;
            let items: Vec<Item> = (0..n)
                .map(|i| mk_item(&format!("k{i}"), classes[next() % classes.len()]))
                .collect();
            let mut h = History::default();
            for i in 0..n {
                if next() % 2 == 0 {
                    h.reported.insert(format!("k{i}"));
                }
            }
            if next() % 3 == 0 {
                h.reported.insert("unrelated".into());
            }
            let got: BTreeSet<String> = news(&items, &h).iter().map(|i| i.key.clone()).collect();
            let want: BTreeSet<String> = items
                .iter()
                .filter(|i| matches!(i.class, Class::Person | Class::Parked))
                .filter(|i| !h.reported.contains(&i.key))
                .map(|i| i.key.clone())
                .collect();
            assert_eq!(got, want, "items {items:?} reported {:?}", h.reported);
            for it in news(&items, &h) {
                assert!(
                    !matches!(
                        it.class,
                        Class::Agent | Class::Record | Class::Held | Class::Waiting
                    ),
                    "never agent, record, held or waiting: {it:?}"
                );
            }
        }
    }

    /// S48: dispatching under the cap
    #[test]
    fn s48_dispatch_under_the_cap_passes_with_a_45_minute_deadline() {
        let cfg = Config {
            budget_usd_per_day: Some(100.0),
            ..Config::default()
        };
        let r = Readings {
            adrs: vec![qualifying_adr("ADR-1")],
            spent_today_usd: 40.0,
            project_budget_usd_per_day: None,
            ..Default::default()
        };
        assert!(guard_dispatch(&cfg, &r).is_ok());
        assert_eq!(Config::default().run_deadline_secs, 45 * 60);
        let items = classify(&r, &History::default(), &cfg);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].class, Class::Agent);
        assert!(matches!(items[0].action, Action::Dispatch { .. }));
    }

    /// S49: no dispatch when spent, and the lower cap binds
    #[test]
    fn s49_spent_budget_or_lower_project_cap_blocks_dispatch() {
        let cfg = Config::default();
        for (spent, project) in [(100.0, None), (6.0, Some(5.0))] {
            let r = Readings {
                adrs: vec![qualifying_adr("ADR-1")],
                spent_today_usd: spent,
                project_budget_usd_per_day: project,
                ..Default::default()
            };
            assert!(guard_dispatch(&cfg, &r).is_err());
            let items = classify(&r, &History::default(), &cfg);
            assert!(
                !items
                    .iter()
                    .any(|i| matches!(i.action, Action::Dispatch { .. })),
                "no run starts: {items:?}"
            );
            let it = items
                .iter()
                .find(|i| i.adr.as_deref() == Some("ADR-1"))
                .expect("an item for the ADR");
            assert_eq!(it.class, Class::Person);
            assert!(
                it.why.contains("budget is spent"),
                "says today's budget is spent: {}",
                it.why
            );
        }
    }

    /// S50: no budget at all means report mode
    #[test]
    fn s50_no_budget_means_no_run_and_one_person_report() {
        let cfg = Config {
            budget_usd_per_day: None,
            ..Config::default()
        };
        let r = Readings {
            adrs: vec![qualifying_adr("ADR-1")],
            spent_today_usd: 0.0,
            project_budget_usd_per_day: None,
            ..Default::default()
        };
        assert!(guard_dispatch(&cfg, &r).is_err());
        let items = classify(&r, &History::default(), &cfg);
        assert!(
            !items
                .iter()
                .any(|i| matches!(i.action, Action::Dispatch { .. })),
            "no run starts: {items:?}"
        );
        let budget: Vec<&Item> = items
            .iter()
            .filter(|i| i.class == Class::Person && i.why.contains("budget"))
            .collect();
        assert_eq!(
            budget.len(),
            1,
            "the need for a budget is a person item: {items:?}"
        );

        let mut h = History::default();
        let first = news(&items, &h);
        assert_eq!(
            first.iter().filter(|i| i.why.contains("budget")).count(),
            1,
            "reported on the first pass"
        );
        for i in first {
            h.reported.insert(i.key.clone());
        }
        h.pass += 1;
        let again = classify(&r, &h, &cfg);
        assert!(
            news(&again, &h).iter().all(|i| !i.why.contains("budget")),
            "said once: not reported again on the next pass"
        );
    }
}

mod part_6 {
    #![allow(dead_code, unused_imports, clippy::all)]

    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};
    use std::time::{Duration, Instant};

    use hexa_core::ports::supervisor::{
        classify, guard_dispatch, news, unit_file, Action, AdrReading, Class, Config, History,
        Item, Mode, Readings, SpecState, Workplan,
    };

    // ── helpers ─────────────────────────────────────────────────────────────────

    fn adr(id: &str) -> AdrReading {
        AdrReading {
            id: id.into(),
            status: "accepted".into(),
            age_days: 1,
            units_total: 1,
            unbuilt: vec!["F1".into()],
            gate: Some("cargo test".into()),
            gate_passes: Some(false),
            spec: SpecState::Sealed,
            legacy: false,
            held_by: None,
            owner_quote: Some("please build the thing".into()),
            supervisor_authored: false,
            edit_file: Some("src/lib.rs".into()),
            sealed_drift: vec![],
            unlanded: false,
            declined: false,
            workplan: Workplan::Done,
            suite: Some("cargo test --workspace".into()),
            suite_passes: Some(true),
        }
    }

    fn readings(adrs: Vec<AdrReading>) -> Readings {
        Readings {
            adrs,
            ..Default::default()
        }
    }

    fn find<'a>(items: &'a [Item], key: &str) -> &'a Item {
        items
            .iter()
            .find(|i| i.key == key)
            .unwrap_or_else(|| panic!("no item {key} in {items:?}"))
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    struct Sandbox {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        repo: PathBuf,
        home: PathBuf,
        state: PathBuf,
    }

    fn sandbox(with_hexa: bool) -> Sandbox {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let repo = root.join("repo");
        let home = root.join("home");
        let state = root.join("state");
        std::fs::create_dir_all(repo.join("docs/adrs")).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(repo.join("README.md"), "x\n").unwrap();
        std::fs::write(repo.join("docs/adrs/.keep"), "").unwrap();
        if with_hexa {
            std::fs::create_dir_all(repo.join(".hexa")).unwrap();
            std::fs::write(
                repo.join(".hexa/project.json"),
                r#"{"supervise":{"mode":"report"}}"#,
            )
            .unwrap();
        }
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "init"]);
        Sandbox {
            _tmp: tmp,
            root,
            repo,
            home,
            state,
        }
    }

    fn base_cmd(sb: &Sandbox, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_hexa"));
        c.args(args)
            .current_dir(&sb.repo)
            .env("HOME", &sb.home)
            .env("HEXA_HOME", sb.home.join(".hexa"))
            .env("XDG_CONFIG_HOME", sb.home.join(".config"))
            .env("HEXA_SUPERVISE_STATE", &sb.state)
            .env("NO_COLOR", "1")
            .env_remove("HEXA_MANAGED")
            .env_remove("HEXA_MANAGED_URL")
            .env_remove("HEXA_MANAGED_TIERS")
            .env_remove("HEXA_MANAGED_TOKEN_FD")
            .env_remove("HEXA_MANAGED_DEADLINE")
            .env_remove("HEXA_STATE_DIR")
            .env_remove("CREDENTIALS_DIRECTORY")
            .env_remove("NOTIFY_SOCKET");
        c
    }

    fn text(o: &Output) -> String {
        format!(
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    }

    /// Run a command that should exit by itself; kill it after `secs`.
    fn run_bounded(mut c: Command, secs: u64) -> (Option<i32>, String) {
        let mut child = c
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("hexa starts");
        let start = Instant::now();
        loop {
            if let Some(_) = child.try_wait().unwrap() {
                let out = child.wait_with_output().unwrap();
                return (out.status.code(), text(&out));
            }
            if start.elapsed() > Duration::from_secs(secs) {
                let _ = child.kill();
                let out = child.wait_with_output().unwrap();
                return (None, text(&out));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    const TOKEN: &str = "tok-SUPERSECRET-0123456789abcdef";

    fn credentials(sb: &Sandbox) -> PathBuf {
        let dir = sb.root.join("creds");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("hexa-managed-token"), TOKEN).unwrap();
        dir
    }

    // ── scenarios ───────────────────────────────────────────────────────────────

    /// S51: a budget error ends the day's dispatching and a run never names a model
    #[test]
    fn s51_budget_error_ends_days_dispatching_and_no_model_named() {
        let cfg = Config::default();
        // A run that returned `code: "budget"` leaves today's spend at the cap.
        let cap = cfg.budget_usd_per_day.unwrap();
        for spent in [cap, cap + 0.01, cap * 3.0] {
            let r = Readings {
                adrs: vec![adr("ADR-1"), adr("ADR-2"), adr("ADR-3")],
                spent_today_usd: spent,
                ..Default::default()
            };
            assert!(guard_dispatch(&cfg, &r).is_err());
            let items = classify(&r, &History::default(), &cfg);
            assert!(
                items.iter().all(
                    |i| !matches!(i.action, Action::Dispatch { .. }) && i.class != Class::Agent
                ),
                "no run starts once the day's budget is spent: {items:?}"
            );
            assert!(items
                .iter()
                .any(|i| i.class == Class::Person && i.why.contains("budget")));
        }
        // The next day (spend reset) resumes dispatching.
        let r = readings(vec![adr("ADR-1")]);
        let items = classify(&r, &History::default(), &cfg);
        let d = items
            .iter()
            .find(|i| matches!(i.action, Action::Dispatch { .. }))
            .expect("dispatch resumes on a new day");
        // The supervisor names no model in what it dispatches.
        let json = serde_json::to_value(&d.action).unwrap();
        let obj = json.as_object().unwrap();
        assert!(
            !obj.contains_key("model") && !obj.contains_key("tier"),
            "{json}"
        );
        assert!(cfg.do_args.is_empty(), "default run args name no model");
        // Its spend is tagged under source `supervise`: `hexa spend` accepts that source.
        let sb = sandbox(true);
        let o = base_cmd(&sb, &["spend", "--source", "supervise", "--json"])
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "hexa spend --source supervise: {}",
            text(&o)
        );
    }

    /// S52: spend never exceeds what it was given
    #[test]
    fn s52_guard_dispatch_property() {
        let modes = [Mode::Report, Mode::Dispatch];
        let caps = [None, Some(0.0), Some(5.0), Some(100.0)];
        let project_caps = [None, Some(0.0), Some(3.0), Some(50.0), Some(500.0)];
        let spends = [0.0, 2.99, 3.0, 4.99, 5.0, 49.0, 50.0, 99.99, 100.0, 1000.0];
        for mode in modes {
            for cap in caps {
                for pcap in project_caps {
                    for spent in spends {
                        let cfg = Config {
                            mode,
                            budget_usd_per_day: cap,
                            ..Config::default()
                        };
                        let r = Readings {
                            spent_today_usd: spent,
                            project_budget_usd_per_day: pcap,
                            ..Default::default()
                        };
                        let expected = mode == Mode::Dispatch
                            && cap.is_some_and(|c| {
                                let limit = pcap.map_or(c, |p| p.min(c));
                                spent < limit
                            });
                        assert_eq!(
                            guard_dispatch(&cfg, &r).is_ok(),
                            expected,
                            "mode {mode:?} cap {cap:?} project {pcap:?} spent {spent}"
                        );
                    }
                }
            }
        }
    }

    /// S53: under managed mode the token is passed on a file descriptor
    #[test]
    fn s53_managed_mode_passes_token_on_fd_and_uses_state_dir() {
        let sb = sandbox(false);
        let creds = credentials(&sb);
        let run_state = sb.root.join("run-state");
        std::fs::create_dir_all(&run_state).unwrap();
        let mut c = base_cmd(&sb, &["supervise", "run", "--json"]);
        c.env("HEXA_MANAGED", "1")
            .env("CREDENTIALS_DIRECTORY", &creds)
            .env("HEXA_MANAGED_URL", "http://127.0.0.1:9/managed")
            .env("HEXA_MANAGED_TIERS", "fast,deep")
            .env("HEXA_STATE_DIR", &run_state);
        let (code, out) = run_bounded(c, 120);
        assert_eq!(code, Some(0), "managed pass with valid settings: {out}");
        assert!(!out.contains(TOKEN), "the token is never printed");
        assert!(
            !sb.repo.join(".hexa").exists(),
            "a managed run creates no .hexa/ in the checkout"
        );
        // The pass's report records how each run was given its managed settings.
        let report = out.to_lowercase();
        assert!(
            report.contains("hexa_managed_token_fd") || report.contains("managed"),
            "the pass reports it ran under managed mode: {out}"
        );
        // The unit carries the token only as a credential, never in Environment=.
        let u = unit_file("/usr/bin/hexa", "/srv/repo");
        assert!(!u.contains(TOKEN));
        assert!(!u
            .lines()
            .any(|l| l.starts_with("Environment=") && l.contains("TOKEN")));
    }

    /// S54: bad managed settings stop it before any model call, and the token stays out of the environment
    #[test]
    fn s54_bad_managed_settings_exit_64() {
        for url in [None, Some("not a url"), Some("")] {
            let sb = sandbox(true);
            let creds = credentials(&sb);
            let mut c = base_cmd(&sb, &["supervise", "serve"]);
            c.env("HEXA_MANAGED", "1")
                .env("CREDENTIALS_DIRECTORY", &creds)
                .env("HEXA_MANAGED_TIERS", "fast");
            if let Some(u) = url {
                c.env("HEXA_MANAGED_URL", u);
            }
            let (code, out) = run_bounded(c, 30);
            assert_eq!(code, Some(64), "url {url:?}: {out}");
            assert!(!out.contains(TOKEN), "the token is never printed");
            let wakes = sb.state.join("wakes.jsonl");
            if wakes.exists() {
                let w = std::fs::read_to_string(&wakes).unwrap();
                assert!(!w.contains(TOKEN));
            }
        }
        // The unit file written by install never carries the token.
        let sb = sandbox(true);
        let o = base_cmd(&sb, &["supervise", "install", "--dry-run"])
            .output()
            .unwrap();
        let t = text(&o);
        assert!(!t.contains(TOKEN));
        assert!(!t.contains("HEXA_MANAGED_TOKEN="), "{t}");
        let u = unit_file("/usr/bin/hexa", "/srv/repo");
        assert!(!u.contains("HEXA_MANAGED_TOKEN="));
    }

    /// S55: outside managed mode none of this applies
    #[test]
    fn s55_outside_managed_mode_nothing_managed_is_passed() {
        let sb = sandbox(true);
        let c = base_cmd(&sb, &["supervise", "run", "--json"]);
        let (code, out) = run_bounded(c, 120);
        assert_eq!(code, Some(0), "an unmanaged pass runs: {out}");
        assert!(!out.contains("HEXA_MANAGED_TOKEN_FD"), "{out}");
        assert!(!out.contains("HEXA_MANAGED_DEADLINE"), "{out}");
        assert!(!out.contains("CREDENTIALS_DIRECTORY"), "{out}");
        assert_ne!(code, Some(64));
    }

    /// S56: back off, then park
    #[test]
    fn s56_back_off_then_park() {
        let cfg = Config {
            max_attempts: 3,
            ..Config::default()
        };
        let r = readings(vec![adr("ADR-1")]);
        let key = "ADR-1:dispatch";
        let mut h = History {
            pass: 1,
            ..Default::default()
        };
        h.failed(key, "gate red at 1");
        h.pass = 2;
        h.failed(key, "gate red at 2");
        h.pass = 3;
        let items = classify(&r, &h, &cfg);
        let it = find(&items, key);
        assert_eq!(it.class, Class::Waiting, "pass 3 is inside the backoff");
        assert_eq!(it.action, Action::None);
        h.pass = 4;
        let items = classify(&r, &h, &cfg);
        let it = find(&items, key);
        assert_eq!(it.class, Class::Agent, "tried at pass 4");
        assert!(matches!(it.action, Action::Dispatch { .. }));
        h.failed(key, "gate red at 4: assertion failed");
        h.pass = 5;
        let items = classify(&r, &h, &cfg);
        let it = find(&items, key);
        assert_eq!(it.class, Class::Parked);
        assert!(
            it.why.contains("gate red at 4: assertion failed"),
            "{}",
            it.why
        );
        // Reported once.
        let n = news(&items, &h);
        assert_eq!(n.iter().filter(|i| i.key == key).count(), 1);
        h.reported.insert(key.to_string());
        h.pass = 6;
        let items = classify(&r, &h, &cfg);
        assert_eq!(find(&items, key).class, Class::Parked);
        assert!(news(&items, &h).iter().all(|i| i.key != key));
    }

    /// S57: environmental problems are not item failures
    #[test]
    fn s57_environmental_problems_are_not_item_failures() {
        let cfg = Config::default();
        // A lease held by another task: held, says by whom, never parked.
        let mut a = adr("ADR-1");
        a.held_by = Some("task-42 (session-7)".into());
        let mut h = History {
            pass: 10,
            ..Default::default()
        };
        h.failed("ADR-1:dispatch", "earlier failure");
        h.failed("ADR-1:dispatch", "earlier failure");
        let before = h.clone();
        let items = classify(&readings(vec![a]), &h, &cfg);
        assert_eq!(items.len(), 1, "{items:?}");
        assert_eq!(items[0].class, Class::Held);
        assert!(items[0].why.contains("task-42"));
        assert_eq!(h, before, "classify never counts an attempt");

        // A pass in a repository with no remote and no forge token neither fails
        // nor records an attempt against any item.
        let sb = sandbox(true);
        std::fs::write(sb.repo.join("README.md"), "dirty main checkout\n").unwrap();
        let c = base_cmd(&sb, &["supervise", "run", "--json"]);
        let (code, out) = run_bounded(c, 120);
        assert_eq!(
            code,
            Some(0),
            "environment problems do not fail the pass: {out}"
        );
        for entry in std::fs::read_dir(&sb.state).unwrap() {
            let p = entry.unwrap().path();
            if p.extension().and_then(|e| e.to_str()) == Some("json") {
                let v: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
                if let Some(att) = v.get("attempts").and_then(|a| a.as_object()) {
                    assert!(att.is_empty(), "no attempts counted: {v}");
                }
            }
        }
    }

    /// S58: an unreadable state file fails the pass, and three failures go to the person
    #[test]
    fn s58_unreadable_state_fails_and_three_go_to_person() {
        let sb = sandbox(true);
        for name in ["state.json", "history.json", "supervise.json"] {
            std::fs::write(sb.state.join(name), "{ this is not json").unwrap();
        }
        let head_before = Command::new("git")
            .args(["for-each-ref"])
            .current_dir(&sb.repo)
            .output()
            .unwrap()
            .stdout;
        let mut last = String::new();
        for pass in 1..=3 {
            let c = base_cmd(&sb, &["supervise", "run", "--json"]);
            let (code, out) = run_bounded(c, 120);
            assert!(
                matches!(code, Some(c) if c != 0),
                "pass {pass} must fail on an unreadable state file: {out}"
            );
            assert!(
                out.to_lowercase().contains("state"),
                "pass {pass} says why: {out}"
            );
            last = out;
        }
        let head_after = Command::new("git")
            .args(["for-each-ref"])
            .current_dir(&sb.repo)
            .output()
            .unwrap()
            .stdout;
        assert_eq!(head_before, head_after, "a failed pass does nothing else");
        let o = base_cmd(&sb, &["supervise", "status", "--json"])
            .output()
            .unwrap();
        let status = text(&o);
        assert!(
            status.contains("person") || last.contains("person"),
            "after three failed passes a person item reports it: {status}\n{last}"
        );
    }

    /// S59: a crash leaves an abandoned run that the next pass releases
    #[test]
    fn s59_abandoned_run_is_released_and_reported() {
        let sb = sandbox(true);
        let o = base_cmd(
            &sb,
            &["agent", "register", "--task", "supervise-x", "--lease", "docs/", "--owner", "supervisor", "--json"],
        )
        .output()
        .unwrap();
        assert!(
            o.status.success(),
            "register a supervisor task: {}",
            text(&o)
        );
        // The registering process has exited, so its pid is gone.
        let list = base_cmd(&sb, &["agent", "list", "--json"])
            .output()
            .unwrap();
        let before = text(&list);
        assert!(before.contains("supervisor"), "{before}");
        let c = base_cmd(&sb, &["supervise", "run", "--json"]);
        let (code, out) = run_bounded(c, 120);
        assert_eq!(code, Some(0), "{out}");
        assert!(
            out.contains("abandoned"),
            "the pass reports the abandoned run: {out}"
        );
        assert!(
            out.contains("release"),
            "the pass releases the abandoned task: {out}"
        );
        let list = base_cmd(&sb, &["agent", "list", "--json"])
            .output()
            .unwrap();
        let after = String::from_utf8_lossy(&list.stdout).to_string();
        assert!(
            !after.contains("\"claimed\"") && !after.contains("\"running\""),
            "no task is left claimed: {after}"
        );
    }

    /// S60: parking follows the attempt count
    #[test]
    fn s60_parking_follows_the_attempt_count() {
        let r = readings(vec![adr("ADR-1")]);
        let key = "ADR-1:dispatch";
        // No history: actionable.
        for max in 1..=5u32 {
            let cfg = Config {
                max_attempts: max,
                ..Config::default()
            };
            let items = classify(&r, &History::default(), &cfg);
            assert_eq!(find(&items, key).class, Class::Agent);
        }
        for max in 1..=5u32 {
            let cfg = Config {
                max_attempts: max,
                ..Config::default()
            };
            for count in 1..=7u32 {
                for last_pass in [0u64, 1, 5, 20] {
                    for elapsed in 0..=40u64 {
                        let mut h = History {
                            pass: last_pass,
                            ..Default::default()
                        };
                        for _ in 0..count {
                            h.failed(key, "boom");
                        }
                        h.pass = last_pass + elapsed;
                        let items = classify(&r, &h, &cfg);
                        let it = find(&items, key);
                        let wait = 1u64 << (count - 1);
                        let expected = if count >= max {
                            Class::Parked
                        } else if elapsed < wait {
                            Class::Waiting
                        } else {
                            Class::Agent
                        };
                        assert_eq!(
                            it.class, expected,
                            "max {max} count {count} last {last_pass} elapsed {elapsed}"
                        );
                    }
                }
            }
        }
        // A record item obeys the same rule.
        let mut a = adr("ADR-2");
        a.gate_passes = Some(true);
        let rr = readings(vec![a]);
        let cfg = Config {
            max_attempts: 2,
            ..Config::default()
        };
        let mut h = History {
            pass: 1,
            ..Default::default()
        };
        h.failed("ADR-2:built", "x");
        h.pass = 2;
        assert_eq!(
            find(&classify(&rr, &h, &cfg), "ADR-2:built").class,
            Class::Record
        );
        h.failed("ADR-2:built", "y");
        assert_eq!(
            find(&classify(&rr, &h, &cfg), "ADR-2:built").class,
            Class::Parked
        );
    }
}

mod part_7 {
    #![allow(dead_code)]

    use std::fs;
    use std::path::{Path, PathBuf};

    fn repo_root() -> PathBuf {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut dir: &Path = manifest.as_path();
        loop {
            if dir.join("CLAUDE.md").is_file() || dir.join("ARCHITECTURE.md").is_file() {
                return dir.to_path_buf();
            }
            match dir.parent() {
                Some(p) => dir = p,
                None => return manifest.parent().unwrap_or(&manifest).to_path_buf(),
            }
        }
    }

    fn read(rel: &str) -> String {
        let p = repo_root().join(rel);
        fs::read_to_string(&p).unwrap_or_else(|e| panic!("cannot read {}: {e}", p.display()))
    }

    fn lower_lines(text: &str) -> Vec<String> {
        text.lines().map(|l| l.to_lowercase()).collect()
    }

    /// Whether some line containing every word of `a` lies within `window` lines
    /// of a line containing every word of `b`.
    fn near(text: &str, a: &[&str], b: &[&str], window: usize) -> bool {
        let lines = lower_lines(text);
        let has = |l: &str, ws: &[&str]| ws.iter().all(|w| l.contains(w));
        for (i, l) in lines.iter().enumerate() {
            if !has(l, a) {
                continue;
            }
            let lo = i.saturating_sub(window);
            let hi = (i + window).min(lines.len().saturating_sub(1));
            if (lo..=hi).any(|j| has(&lines[j], b)) {
                return true;
            }
        }
        false
    }

    /// Every line saying "no daemon" must qualify it: one other verbs depend on,
    /// or the supervisor.
    fn daemon_lines_are_qualified(name: &str, text: &str) {
        for l in lower_lines(text) {
            if l.contains("no daemon") || l.contains("there is no daemon") {
                assert!(
                    l.contains("depend") || l.contains("supervisor"),
                    "{name}: an unqualified no-daemon line remains: {l}"
                );
            }
        }
    }

    /// Every line saying an agent never accepts a spec / edits a sealed test must
    /// name the supervisor as the exception.
    fn agent_never_lines_are_qualified(name: &str, text: &str) {
        for l in lower_lines(text) {
            let rule = (l.contains("agent never") || l.contains("no agent commit"))
                && (l.contains("accept") || l.contains("sealed") || l.contains("never does"));
            let short = l.trim() == "an agent never does." || l.contains("an agent never does");
            if rule || short {
                assert!(
                    l.contains("supervisor") || l.contains("other than"),
                    "{name}: an agent rule without the supervisor exception: {l}"
                );
            }
        }
    }

    fn mentions_daemon_exception(name: &str, text: &str) {
        assert!(
            near(text, &["daemon"], &["supervisor"], 3),
            "{name}: does not say the one opt-in supervisor is the exception to no daemon"
        );
        assert!(
            near(text, &["daemon"], &["depend"], 3),
            "{name}: does not say no daemon that other verbs depend on"
        );
    }

    fn mentions_spec_exception(name: &str, text: &str) {
        assert!(
            near(text, &["supervisor"], &["accept"], 3),
            "{name}: does not say the supervisor may accept a spec"
        );
    }

    fn find_adr_file(prefix: &str) -> Option<PathBuf> {
        let root = repo_root();
        for dir in ["docs/adrs", "docs/adrs/historical"] {
            if let Ok(entries) = fs::read_dir(root.join(dir)) {
                for e in entries.flatten() {
                    let n = e.file_name().to_string_lossy().to_string();
                    if n.starts_with(prefix) && n.ends_with(".md") {
                        return Some(e.path());
                    }
                }
            }
        }
        None
    }

    /// S61: the agent rules name the supervisor as the one exception
    #[test]
    fn s61_agent_rules_name_the_supervisor_as_the_one_exception() {
        // CLAUDE.md: spec row, pipeline steps 3 and 5, no-daemon paragraph.
        let claude = read("CLAUDE.md");
        assert!(
            claude.to_lowercase().contains("supervisor"),
            "CLAUDE.md names no supervisor"
        );
        mentions_spec_exception("CLAUDE.md", &claude);
        assert!(
            near(&claude, &["supervisor"], &["sealed"], 3)
                || near(&claude, &["supervisor"], &["amend"], 3),
            "CLAUDE.md: does not say the supervisor may amend a sealed test"
        );
        mentions_daemon_exception("CLAUDE.md", &claude);
        daemon_lines_are_qualified("CLAUDE.md", &claude);
        agent_never_lines_are_qualified("CLAUDE.md", &claude);

        // AGENTS.md and its template source.
        for name in [
            "AGENTS.md",
            "hexa-cli/assets/templates/claude-md-hexa-section.md",
        ] {
            let t = read(name);
            assert!(
                t.to_lowercase().contains("supervisor"),
                "{name} names no supervisor"
            );
            mentions_spec_exception(name, &t);
            mentions_daemon_exception(name, &t);
            daemon_lines_are_qualified(name, &t);
            agent_never_lines_are_qualified(name, &t);
            assert!(
                !t.contains("A person runs `hexa spec accept`. An agent never does."),
                "{name}: the old spec rule is unchanged"
            );
        }

        // Both copies of the hexa-workflow skill.
        for name in [
            "hexa-cli/assets/skills/hexa-workflow/SKILL.md",
            ".claude/skills/hexa-workflow/SKILL.md",
        ] {
            let t = read(name);
            assert!(
                t.to_lowercase().contains("supervisor"),
                "{name} names no supervisor"
            );
            mentions_spec_exception(name, &t);
            agent_never_lines_are_qualified(name, &t);
            assert!(
                !t.contains("A person accepts the spec. An agent never does."),
                "{name}: the old spec rule is unchanged"
            );
        }

        // README.md: no daemon, and who accepts / who may edit a sealed test.
        let readme = read("README.md");
        assert!(
            readme.to_lowercase().contains("supervisor"),
            "README.md names no supervisor"
        );
        mentions_spec_exception("README.md", &readme);
        mentions_daemon_exception("README.md", &readme);
        daemon_lines_are_qualified("README.md", &readme);
        agent_never_lines_are_qualified("README.md", &readme);

        // ARCHITECTURE.md: no daemon, every verb exits.
        let arch = read("ARCHITECTURE.md");
        assert!(
            arch.to_lowercase().contains("supervisor"),
            "ARCHITECTURE.md names no supervisor"
        );
        mentions_daemon_exception("ARCHITECTURE.md", &arch);
        daemon_lines_are_qualified("ARCHITECTURE.md", &arch);
        assert!(
            near(&arch, &["in-process"], &["supervis"], 4)
                || near(&arch, &["exits"], &["supervis"], 4),
            "ARCHITECTURE.md: 'every verb runs in-process and exits' names no supervisor exception"
        );

        // The `hexa spec` help line in main.rs.
        let main = read("hexa-cli/src/main.rs");
        assert!(
            near(&main, &["supervisor"], &["spec"], 3),
            "main.rs: the hexa spec help names no supervisor"
        );
        agent_never_lines_are_qualified("hexa-cli/src/main.rs", &main);
    }

    /// S62: accepted ADRs and the founding goals are not edited
    #[test]
    fn s62_accepted_adrs_and_founding_goals_are_not_edited() {
        let root = repo_root();

        // ADR-2610221540 is append-only: it is not edited to name the supervisor.
        let adr = find_adr_file("ADR-2610221540").expect("the ADR-2610221540 file exists");
        let adr_text = fs::read_to_string(&adr).unwrap();
        assert!(
            !adr_text.contains("ADR-2611290029"),
            "ADR-2610221540 was edited to cite ADR-2611290029"
        );
        assert!(
            !adr_text.to_lowercase().contains("supervisor"),
            "ADR-2610221540 was edited to name the supervisor"
        );

        // founding-goals.md says nothing about who accepts a spec and is not touched.
        let goals = [
            "founding-goals.md",
            "docs/founding-goals.md",
            ".hexa/founding-goals.md",
        ]
        .iter()
        .map(|p| root.join(p))
        .find(|p| p.is_file());
        if let Some(g) = goals {
            let t = fs::read_to_string(&g).unwrap().to_lowercase();
            assert!(
                !t.contains("supervisor"),
                "founding-goals.md was edited to name the supervisor"
            );
            assert!(
                !t.contains("adr-2611290029"),
                "founding-goals.md was edited to cite ADR-2611290029"
            );
        }

        // The rule still stands for every agent other than the supervisor.
        let claude = read("CLAUDE.md");
        assert!(
            near(&claude, &["never", "accept"], &["supervisor"], 2),
            "CLAUDE.md no longer says any agent other than the supervisor never accepts a spec"
        );
        let agents = read("AGENTS.md");
        assert!(
            near(&agents, &["never"], &["supervisor"], 2)
                && agents.to_lowercase().contains("spec accept"),
            "AGENTS.md no longer says any agent other than the supervisor never accepts a spec"
        );
    }
}
