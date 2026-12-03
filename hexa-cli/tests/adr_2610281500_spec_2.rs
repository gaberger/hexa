#![allow(unused, clippy::all)]
mod part_1 {
    #![allow(dead_code, clippy::all)]

    use hexa_infer::managed::{Api, Managed, ManagedError};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::path::PathBuf;

    const VAR_MANAGED: &str = "HEXA_MANAGED";
    const VAR_URL: &str = "HEXA_MANAGED_URL";
    const VAR_TOKEN_FD: &str = "HEXA_MANAGED_TOKEN_FD";
    const VAR_TIERS: &str = "HEXA_MANAGED_TIERS";
    const VAR_STATE: &str = "HEXA_STATE_DIR";
    const VAR_DEADLINE: &str = "HEXA_MANAGED_DEADLINE";
    const VAR_DELEGATE: &str = "HEXA_MANAGED_DELEGATE";

    fn valid_tiers_json() -> String {
        serde_json::json!({
            "t1": {"model": "model-t1", "api": "anthropic"},
            "t2": {"model": "model-t2", "api": "openai"},
            "t2.5": {"model": "model-t25", "api": "anthropic"},
            "t3": {"model": "model-t3", "api": "openai"},
            "react": {"model": "model-react", "api": "anthropic"}
        })
        .to_string()
    }

    fn valid_env() -> HashMap<String, String> {
        let mut env = HashMap::new();
        env.insert(VAR_MANAGED.to_string(), "1".to_string());
        env.insert(
            VAR_URL.to_string(),
            "https://proxy.example:8443/".to_string(),
        );
        env.insert(VAR_TOKEN_FD.to_string(), "5".to_string());
        env.insert(VAR_TIERS.to_string(), valid_tiers_json());
        env.insert(VAR_STATE.to_string(), "/var/hexa-state".to_string());
        env.insert(VAR_DEADLINE.to_string(), "1800000000".to_string());
        env
    }

    fn valid_fds() -> HashMap<i32, Vec<u8>> {
        let mut fds = HashMap::new();
        fds.insert(5, b"tok-abc\n".to_vec());
        fds
    }

    fn call(
        env: &HashMap<String, String>,
        fds: &HashMap<i32, Vec<u8>>,
    ) -> Result<Option<Managed>, ManagedError> {
        let read = |k: &str| env.get(k).cloned();
        let read_fd = |fd: i32| -> std::io::Result<Vec<u8>> {
            match fds.get(&fd) {
                Some(b) => Ok(b.clone()),
                None => Err(std::io::Error::from_raw_os_error(libc::EBADF)),
            }
        };
        Managed::from_env(&read, &read_fd)
    }

    fn expect_err_naming(
        env: &HashMap<String, String>,
        fds: &HashMap<i32, Vec<u8>>,
        var: &str,
        case: &str,
    ) {
        match call(env, fds) {
            Ok(Some(m)) => panic!("case {case}: expected error naming {var}, got settings {m:?}"),
            Ok(None) => panic!("case {case}: expected error naming {var}, got inactive"),
            Err(e) => {
                assert_eq!(e.var, var, "case {case}: error names wrong variable: {e:?}");
                assert!(
                    !e.reason.trim().is_empty(),
                    "case {case}: error must say what is wrong: {e:?}"
                );
                let shown = e.to_string();
                assert!(
                    shown.contains(var),
                    "case {case}: displayed error should name {var}: {shown}"
                );
            }
        }
    }

    /// S01: Valid settings parse into managed settings
    #[test]
    fn s01_valid_settings_parse_into_managed_settings() {
        let env = valid_env();
        let fds = valid_fds();
        let calls: RefCell<Vec<i32>> = RefCell::new(Vec::new());
        let read = |k: &str| env.get(k).cloned();
        let read_fd = |fd: i32| -> std::io::Result<Vec<u8>> {
            calls.borrow_mut().push(fd);
            match fds.get(&fd) {
                Some(b) => Ok(b.clone()),
                None => Err(std::io::Error::from_raw_os_error(libc::EBADF)),
            }
        };
        let m = Managed::from_env(&read, &read_fd)
            .expect("valid settings must parse")
            .expect("HEXA_MANAGED=1 must enter managed mode");

        assert_eq!(m.url, "https://proxy.example:8443");
        assert_eq!(m.token, "tok-abc");
        assert_eq!(m.state_dir, PathBuf::from("/var/hexa-state"));
        assert_eq!(m.deadline, Some(1_800_000_000));

        let expected = [
            ("t1", "model-t1", Api::Anthropic),
            ("t2", "model-t2", Api::OpenAi),
            ("t2.5", "model-t25", Api::Anthropic),
            ("t3", "model-t3", Api::OpenAi),
            ("react", "model-react", Api::Anthropic),
        ];
        for (tier, model, api) in expected {
            let entry = m
                .tier(tier)
                .unwrap_or_else(|| panic!("tier {tier} missing"));
            assert_eq!(entry.model, model, "tier {tier} model");
            assert_eq!(entry.api, api, "tier {tier} api");
            assert_eq!(m.api_of(model), Some(api), "api_of({model})");
        }
        assert!(m.tier("t4").is_none());

        // The token fd is read exactly once (and only fd 5).
        assert_eq!(*calls.borrow(), vec![5], "the token fd is read once");

        // The token never appears in the Debug output.
        let dbg = format!("{m:?}");
        assert!(
            !dbg.contains("tok-abc"),
            "Debug must not show the token: {dbg}"
        );
    }

    /// S02: The deadline is optional
    #[test]
    fn s02_the_deadline_is_optional() {
        let mut env = valid_env();
        env.remove(VAR_DEADLINE);
        let m = call(&env, &valid_fds())
            .expect("settings without a deadline must parse")
            .expect("managed mode must be active");
        assert_eq!(m.deadline, None);
        assert_eq!(m.url, "https://proxy.example:8443");
        assert_eq!(m.token, "tok-abc");
    }

    /// S03: Only the exact value 1 enters managed mode
    #[test]
    fn s03_only_the_exact_value_1_enters_managed_mode() {
        for v in ["true", "yes", "0", "", " 1", "01"] {
            let mut env = valid_env();
            env.insert(VAR_MANAGED.to_string(), v.to_string());
            let r = call(&env, &valid_fds());
            match r {
                Ok(None) => {}
                Ok(Some(m)) => panic!("HEXA_MANAGED={v:?} must not enter managed mode, got {m:?}"),
                Err(e) => panic!("HEXA_MANAGED={v:?} must be inert, got error {e:?}"),
            }
        }
        // Sanity: the same environment with exactly "1" is active.
        let env = valid_env();
        assert!(matches!(call(&env, &valid_fds()), Ok(Some(_))));
    }

    /// S04: A malformed URL is refused, naming the variable
    #[test]
    fn s04_a_malformed_url_is_refused_naming_the_variable() {
        for v in ["ftp://h/", "https://h/v1", "https://h/?a=b", "h:8080"] {
            let mut env = valid_env();
            env.insert(VAR_URL.to_string(), v.to_string());
            expect_err_naming(&env, &valid_fds(), VAR_URL, v);
        }
        let mut env = valid_env();
        env.remove(VAR_URL);
        expect_err_naming(&env, &valid_fds(), VAR_URL, "unset");
    }

    /// S05: A bad token source is refused
    #[test]
    fn s05_a_bad_token_source_is_refused() {
        // fd below 3
        {
            let mut env = valid_env();
            env.insert(VAR_TOKEN_FD.to_string(), "2".to_string());
            let mut fds = valid_fds();
            fds.insert(2, b"tok-from-stderr\n".to_vec());
            expect_err_naming(&env, &fds, VAR_TOKEN_FD, "fd=2");
        }
        // non-numeric
        {
            let mut env = valid_env();
            env.insert(VAR_TOKEN_FD.to_string(), "abc".to_string());
            expect_err_naming(&env, &valid_fds(), VAR_TOKEN_FD, "fd=abc");
        }
        // fd not open
        {
            let mut env = valid_env();
            env.insert(VAR_TOKEN_FD.to_string(), "9".to_string());
            expect_err_naming(&env, &valid_fds(), VAR_TOKEN_FD, "fd not open");
        }
        // only a newline
        {
            let env = valid_env();
            let mut fds = HashMap::new();
            fds.insert(5, b"\n".to_vec());
            expect_err_naming(&env, &fds, VAR_TOKEN_FD, "only newline");
        }
        // more than 4096 bytes
        {
            let env = valid_env();
            let mut fds = HashMap::new();
            fds.insert(5, vec![b'a'; 4097]);
            expect_err_naming(&env, &fds, VAR_TOKEN_FD, "over 4 KiB");
        }
        // unset, with token-like variables in the environment
        {
            let mut env = valid_env();
            env.remove(VAR_TOKEN_FD);
            env.insert("ANTHROPIC_API_KEY".to_string(), "sk-env-key".to_string());
            env.insert("HEXA_MANAGED_TOKEN".to_string(), "env-token".to_string());
            let mut fds = valid_fds();
            for fd in 0..16 {
                fds.entry(fd).or_insert_with(|| b"fd-token\n".to_vec());
            }
            match call(&env, &fds) {
                Err(e) => {
                    assert_eq!(e.var, VAR_TOKEN_FD, "{e:?}");
                    assert!(!e.reason.contains("sk-env-key") && !e.reason.contains("env-token"));
                }
                Ok(Some(m)) => {
                    assert_ne!(m.token, "sk-env-key");
                    assert_ne!(m.token, "env-token");
                    panic!("unset HEXA_MANAGED_TOKEN_FD must be refused, got {m:?}");
                }
                Ok(None) => panic!("unset HEXA_MANAGED_TOKEN_FD must be refused, got inactive"),
            }
        }
    }

    /// S06: A tier map without exactly the five keys and valid entries is refused
    #[test]
    fn s06_a_tier_map_without_exactly_five_valid_keys_is_refused() {
        let entry = |m: &str, a: &str| serde_json::json!({"model": m, "api": a});
        let base = || {
            let mut map = serde_json::Map::new();
            map.insert("t1".into(), entry("a", "anthropic"));
            map.insert("t2".into(), entry("b", "openai"));
            map.insert("t2.5".into(), entry("c", "anthropic"));
            map.insert("t3".into(), entry("d", "openai"));
            map.insert("react".into(), entry("e", "anthropic"));
            map
        };

        let mut missing_react = base();
        missing_react.remove("react");
        let mut extra_t4 = base();
        extra_t4.insert("t4".into(), entry("f", "anthropic"));
        let mut empty_model = base();
        empty_model.insert("t2".into(), entry("", "openai"));
        let mut ollama = base();
        ollama.insert("t3".into(), entry("d", "ollama"));

        let cases: Vec<(&str, String)> = vec![
            (
                "missing react",
                serde_json::Value::Object(missing_react).to_string(),
            ),
            ("extra t4", serde_json::Value::Object(extra_t4).to_string()),
            (
                "empty model",
                serde_json::Value::Object(empty_model).to_string(),
            ),
            ("api ollama", serde_json::Value::Object(ollama).to_string()),
            ("not json", "t1=a,t2=b".to_string()),
        ];
        for (case, v) in cases {
            let mut env = valid_env();
            env.insert(VAR_TIERS.to_string(), v);
            expect_err_naming(&env, &valid_fds(), VAR_TIERS, case);
        }
    }

    /// S07: A relative state dir and a set delegate are refused
    #[test]
    fn s07_a_relative_state_dir_and_a_set_delegate_are_refused() {
        let mut env = valid_env();
        env.insert(VAR_STATE.to_string(), "state/dir".to_string());
        expect_err_naming(&env, &valid_fds(), VAR_STATE, "relative state dir");

        let mut env = valid_env();
        env.insert(VAR_DELEGATE.to_string(), "claude".to_string());
        expect_err_naming(&env, &valid_fds(), VAR_DELEGATE, "delegate set");
    }

    /// S08: A non-numeric deadline is refused
    #[test]
    fn s08_a_non_numeric_deadline_is_refused() {
        let mut env = valid_env();
        env.insert(VAR_DEADLINE.to_string(), "tomorrow".to_string());
        expect_err_naming(&env, &valid_fds(), VAR_DEADLINE, "deadline=tomorrow");
    }

    /// S09: Activation depends only on the exact value 1
    #[test]
    fn s09_activation_depends_only_on_the_exact_value_1() {
        let mut values: Vec<Option<String>> = vec![None];
        for v in [
            "1", "0", "", " ", "1 ", " 1", "01", "1.0", "+1", "true", "TRUE", "yes", "on", "y",
            "enabled", "11", "10", "１", "1\n", "\t1", "managed", "-1", "0x1", "I", "l",
        ] {
            values.push(Some(v.to_string()));
        }
        for b in 0u8..=127 {
            values.push(Some((b as char).to_string()));
        }
        for v in values {
            let mut env = valid_env();
            match &v {
                Some(s) => {
                    env.insert(VAR_MANAGED.to_string(), s.clone());
                }
                None => {
                    env.remove(VAR_MANAGED);
                }
            }
            let r = call(&env, &valid_fds());
            let active = matches!(r, Ok(Some(_)));
            let should = v.as_deref() == Some("1");
            assert_eq!(active, should, "HEXA_MANAGED={v:?}: result {r:?}");
            if !should {
                assert!(
                    matches!(r, Ok(None)),
                    "HEXA_MANAGED={v:?} must be inert: {r:?}"
                );
            }
        }
    }

    /// S10: Every invalid setting yields an error naming that variable
    #[test]
    fn s10_every_invalid_setting_yields_an_error_naming_that_variable() {
        enum Change {
            Remove(&'static str),
            Set(&'static str, &'static str),
            Fd(Vec<u8>),
        }
        let cases: Vec<(&str, Change)> = vec![
            (VAR_URL, Change::Remove(VAR_URL)),
            (VAR_URL, Change::Set(VAR_URL, "")),
            (VAR_URL, Change::Set(VAR_URL, "not a url")),
            (VAR_URL, Change::Set(VAR_URL, "ftp://h/")),
            (VAR_URL, Change::Set(VAR_URL, "https://h/path")),
            (VAR_URL, Change::Set(VAR_URL, "http://h/?q=1")),
            (VAR_TOKEN_FD, Change::Remove(VAR_TOKEN_FD)),
            (VAR_TOKEN_FD, Change::Set(VAR_TOKEN_FD, "")),
            (VAR_TOKEN_FD, Change::Set(VAR_TOKEN_FD, "0")),
            (VAR_TOKEN_FD, Change::Set(VAR_TOKEN_FD, "1")),
            (VAR_TOKEN_FD, Change::Set(VAR_TOKEN_FD, "-5")),
            (VAR_TOKEN_FD, Change::Set(VAR_TOKEN_FD, "five")),
            (VAR_TOKEN_FD, Change::Set(VAR_TOKEN_FD, "42")),
            (VAR_TOKEN_FD, Change::Fd(Vec::new())),
            (VAR_TOKEN_FD, Change::Fd(b"\n".to_vec())),
            (VAR_TOKEN_FD, Change::Fd(vec![b'x'; 5000])),
            (VAR_TIERS, Change::Remove(VAR_TIERS)),
            (VAR_TIERS, Change::Set(VAR_TIERS, "")),
            (VAR_TIERS, Change::Set(VAR_TIERS, "[]")),
            (VAR_TIERS, Change::Set(VAR_TIERS, "{}")),
            (VAR_TIERS, Change::Set(VAR_TIERS, "{not json")),
            (VAR_STATE, Change::Remove(VAR_STATE)),
            (VAR_STATE, Change::Set(VAR_STATE, "")),
            (VAR_STATE, Change::Set(VAR_STATE, "relative/state")),
            (VAR_STATE, Change::Set(VAR_STATE, "./state")),
            (VAR_DEADLINE, Change::Set(VAR_DEADLINE, "tomorrow")),
            (VAR_DEADLINE, Change::Set(VAR_DEADLINE, "-1")),
            (VAR_DEADLINE, Change::Set(VAR_DEADLINE, "12.5")),
            (VAR_DELEGATE, Change::Set(VAR_DELEGATE, "claude")),
            (VAR_DELEGATE, Change::Set(VAR_DELEGATE, "1")),
        ];
        for (i, (var, change)) in cases.into_iter().enumerate() {
            let mut env = valid_env();
            let mut fds = valid_fds();
            let label = match &change {
                Change::Remove(k) => {
                    env.remove(*k);
                    format!("#{i} remove {k}")
                }
                Change::Set(k, v) => {
                    env.insert(k.to_string(), v.to_string());
                    format!("#{i} {k}={v:?}")
                }
                Change::Fd(bytes) => {
                    fds.insert(5, bytes.clone());
                    format!("#{i} fd content of {} bytes", bytes.len())
                }
            };
            expect_err_naming(&env, &fds, var, &label);
        }
    }
}

mod part_2 {
    #![allow(dead_code, unused_imports, clippy::all)]

    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use hexa_infer::managed::{Api, Managed, ManagedError};

    const TOKEN: &str = "tok-T-0123456789";
    const INSTRUCTION: &str = "change hello to bye in src.txt";
    const EVIDENCE: &str = "grep -q bye src.txt";

    // ---------------------------------------------------------------- stub server

    #[derive(Debug, Clone)]
    struct Recorded {
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: String,
    }

    impl Recorded {
        fn header(&self, name: &str) -> Option<&str> {
            let name = name.to_ascii_lowercase();
            self.headers
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.as_str())
        }
        fn json(&self) -> Option<serde_json::Value> {
            serde_json::from_str(&self.body).ok()
        }
        fn model(&self) -> Option<String> {
            self.json().and_then(|v| {
                v.get("model")
                    .and_then(|m| m.as_str())
                    .map(|s| s.to_string())
            })
        }
        fn has_tools(&self) -> bool {
            self.json()
                .map(|v| v.get("tools").map(|t| !t.is_null()).unwrap_or(false))
                .unwrap_or(false)
        }
    }

    struct Stub {
        url: String,
        reqs: Arc<Mutex<Vec<Recorded>>>,
    }

    impl Stub {
        fn requests(&self) -> Vec<Recorded> {
            self.reqs.lock().unwrap().clone()
        }
    }

    fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    fn handle(mut s: TcpStream, reqs: Arc<Mutex<Vec<Recorded>>>) {
        let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
        let mut buf = Vec::new();
        let mut tmp = [0u8; 8192];
        let head_end = loop {
            if let Some(p) = find(&buf, b"\r\n\r\n") {
                break p;
            }
            match s.read(&mut tmp) {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&tmp[..n]),
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
        let mut lines = head.split("\r\n");
        let first = lines.next().unwrap_or("");
        let mut parts = first.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let path = parts.next().unwrap_or("").to_string();
        let mut headers = Vec::new();
        let mut cl = 0usize;
        for l in lines {
            if let Some((k, v)) = l.split_once(':') {
                let k = k.trim().to_ascii_lowercase();
                let v = v.trim().to_string();
                if k == "content-length" {
                    cl = v.parse().unwrap_or(0);
                }
                headers.push((k, v));
            }
        }
        while buf.len() < head_end + 4 + cl {
            match s.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&tmp[..n]),
            }
        }
        let end = std::cmp::min(buf.len(), head_end + 4 + cl);
        let body = String::from_utf8_lossy(&buf[head_end + 4..end]).to_string();
        reqs.lock().unwrap().push(Recorded {
            method,
            path,
            headers,
            body,
        });
        let resp_body =
            r#"{"type":"error","error":{"type":"authentication_error","message":"stub refuses"}}"#;
        let resp = format!(
        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        resp_body.len(),
        resp_body
    );
        let _ = s.write_all(resp.as_bytes());
        let _ = s.flush();
    }

    fn stub() -> Stub {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let reqs = Arc::new(Mutex::new(Vec::new()));
        let r2 = reqs.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                if let Ok(s) = s {
                    let r = r2.clone();
                    std::thread::spawn(move || handle(s, r));
                }
            }
        });
        Stub {
            url: format!("http://127.0.0.1:{port}/"),
            reqs,
        }
    }

    // ---------------------------------------------------------------- fixtures

    struct Fx {
        _tmp: tempfile::TempDir,
        repo: PathBuf,
        home: PathBuf,
        state: PathBuf,
    }

    fn git(fx_home: &Path, repo: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(repo)
            .env("HOME", fx_home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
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

    fn fixture_with(files: &[(&str, &str)]) -> Fx {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let home = tmp.path().join("home");
        let state = tmp.path().join("state");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(
        home.join(".gitconfig"),
        "[user]\n\tname = Test\n\temail = test@example.invalid\n[init]\n\tdefaultBranch = main\n",
    )
    .unwrap();
        git(&home, &repo, &["init", "-q"]);
        std::fs::write(repo.join("src.txt"), "hello\n").unwrap();
        for (p, c) in files {
            let path = repo.join(p);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, c).unwrap();
        }
        git(&home, &repo, &["add", "-A"]);
        git(&home, &repo, &["commit", "-q", "-m", "init"]);
        Fx {
            _tmp: tmp,
            repo,
            home,
            state,
        }
    }

    fn fixture() -> Fx {
        fixture_with(&[])
    }

    fn head(fx: &Fx) -> String {
        git(&fx.home, &fx.repo, &["rev-parse", "HEAD"])
    }

    fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            let rd = match std::fs::read_dir(dir) {
                Ok(r) => r,
                Err(_) => return,
            };
            for e in rd.flatten() {
                let p = e.path();
                let rel = p.strip_prefix(root).unwrap().to_path_buf();
                if rel == Path::new(".git") {
                    continue;
                }
                let md = match std::fs::symlink_metadata(&p) {
                    Ok(m) => m,
                    Err(_) => continue,
                };
                if md.is_dir() {
                    out.insert(rel, b"<dir>".to_vec());
                    walk(root, &p, out);
                } else {
                    out.insert(rel, std::fs::read(&p).unwrap_or_default());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(root, root, &mut out);
        out
    }

    fn tiers_json(entries: &[(&str, &str, &str)]) -> String {
        let mut m = serde_json::Map::new();
        for (tier, model, api) in entries {
            m.insert(
                tier.to_string(),
                serde_json::json!({"model": model, "api": api}),
            );
        }
        serde_json::Value::Object(m).to_string()
    }

    fn all_tiers(model: &str, api: &str) -> Vec<(String, String, String)> {
        ["t1", "t2", "t2.5", "t3", "react"]
            .iter()
            .map(|t| (t.to_string(), model.to_string(), api.to_string()))
            .collect()
    }

    fn tiers_json_owned(entries: &[(String, String, String)]) -> String {
        let v: Vec<(&str, &str, &str)> = entries
            .iter()
            .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
            .collect();
        tiers_json(&v)
    }

    fn managed_vars(url: &str, tiers: &str, state: &Path) -> Vec<(String, String)> {
        vec![
            ("HEXA_MANAGED".into(), "1".into()),
            ("HEXA_MANAGED_URL".into(), url.into()),
            ("HEXA_MANAGED_TOKEN_FD".into(), "3".into()),
            ("HEXA_MANAGED_TIERS".into(), tiers.into()),
            ("HEXA_STATE_DIR".into(), state.to_string_lossy().to_string()),
        ]
    }

    fn set_var(vars: &mut Vec<(String, String)>, k: &str, v: &str) {
        vars.retain(|(a, _)| a != k);
        vars.push((k.into(), v.into()));
    }

    fn remove_var(vars: &mut Vec<(String, String)>, k: &str) {
        vars.retain(|(a, _)| a != k);
    }

    fn do_run_args(json: bool, fast: bool, extra: &[&str]) -> Vec<String> {
        let mut v: Vec<String> = vec![
            "do".into(),
            "run".into(),
            INSTRUCTION.into(),
            "--file".into(),
            "src.txt".into(),
            "--evidence".into(),
            EVIDENCE.into(),
        ];
        if json {
            v.push("--json".into());
        }
        if fast {
            v.push("--fast".into());
        }
        for e in extra {
            v.push(e.to_string());
        }
        v
    }

    fn run_hexa(
        fx: &Fx,
        args: &[String],
        vars: &[(String, String)],
        token: Option<&[u8]>,
    ) -> Output {
        use std::os::unix::process::CommandExt;
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hexa"));
        cmd.args(args)
            .current_dir(&fx.repo)
            .env_clear()
            .env(
                "PATH",
                std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into()),
            )
            .env("HOME", &fx.home)
            .env("XDG_CONFIG_HOME", fx.home.join(".config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in vars {
            cmd.env(k, v);
        }
        let mut read_end: Option<i32> = None;
        if let Some(t) = token {
            let mut fds = [0i32; 2];
            let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) };
            assert_eq!(rc, 0, "pipe2");
            let mut off = 0usize;
            while off < t.len() {
                let n = unsafe {
                    libc::write(
                        fds[1],
                        t[off..].as_ptr() as *const libc::c_void,
                        t.len() - off,
                    )
                };
                assert!(n > 0, "write token");
                off += n as usize;
            }
            unsafe {
                libc::close(fds[1]);
            }
            let r = fds[0];
            read_end = Some(r);
            unsafe {
                cmd.pre_exec(move || {
                    if r == 3 {
                        let fl = libc::fcntl(3, libc::F_GETFD);
                        if fl < 0 || libc::fcntl(3, libc::F_SETFD, fl & !libc::FD_CLOEXEC) < 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                    } else if libc::dup2(r, 3) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
        }
        let mut child = cmd.spawn().expect("hexa spawns");
        if let Some(r) = read_end {
            unsafe {
                libc::close(r);
            }
        }
        let mut so = child.stdout.take().unwrap();
        let mut se = child.stderr.take().unwrap();
        let to = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = so.read_to_end(&mut b);
            b
        });
        let te = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = se.read_to_end(&mut b);
            b
        });
        let deadline = Instant::now() + Duration::from_secs(240);
        let status = loop {
            if let Some(st) = child.try_wait().unwrap() {
                break st;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("hexa did not exit within 240s for args {:?}", args);
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        Output {
            status,
            stdout: to.join().unwrap(),
            stderr: te.join().unwrap(),
        }
    }

    fn managed_from(vars: &[(&str, &str)], token: &str) -> Result<Option<Managed>, ManagedError> {
        let map: BTreeMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let tok = token.as_bytes().to_vec();
        let read = move |k: &str| map.get(k).cloned();
        let read_fd = move |fd: i32| {
            if fd == 3 {
                Ok(tok.clone())
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "no such fd",
                ))
            }
        };
        Managed::from_env(&read, &read_fd)
    }

    fn other_backends(b_url: &str, marker: &Path) -> Vec<(String, String)> {
        let b = b_url.trim_end_matches('/').to_string();
        vec![
            ("ANTHROPIC_BASE_URL".into(), b.clone()),
            ("ANTHROPIC_API_KEY".into(), "sk-ant-other".into()),
            ("ANTHROPIC_AUTH_TOKEN".into(), "other-auth".into()),
            ("HEXA_OLLAMA_HOST".into(), b.clone()),
            ("HEXA_OLLAMA_URL".into(), b.clone()),
            ("HEXA_VLLM_URL".into(), b.clone()),
            ("HEXA_VLLM_BASE_URL".into(), b.clone()),
            ("HEXA_INFERENCE_URL".into(), b.clone()),
            ("HEXA_INFERENCE_BASE_URL".into(), b.clone()),
            ("OPENAI_BASE_URL".into(), b.clone()),
            (
                "HEXA_COMPLETION_COMMAND".into(),
                format!("touch {}; echo ok", marker.display()),
            ),
        ]
    }

    // ---------------------------------------------------------------- tests

    /// S11: A config error with --json exits 64 and prints a config result
    #[test]
    fn s11_config_error_with_json_exits_64_and_prints_config_result() {
        let fx = fixture();
        let a = stub();
        let tiers = tiers_json_owned(&all_tiers("claude-x", "anthropic"));
        let mut vars = managed_vars(&a.url, &tiers, &fx.state);
        remove_var(&mut vars, "HEXA_MANAGED_TIERS");

        let out = run_hexa(
            &fx,
            &do_run_args(true, false, &[]),
            &vars,
            Some(TOKEN.as_bytes()),
        );
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();

        assert_eq!(
            out.status.code(),
            Some(64),
            "stdout={stdout} stderr={stderr}"
        );
        let lines: Vec<&str> = stderr.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(
            lines.len(),
            1,
            "stderr must be exactly one line: {stderr:?}"
        );
        let v: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("stdout is exactly one JSON object");
        assert!(v.is_object(), "stdout is an object: {stdout}");
        assert_eq!(v["ok"], serde_json::Value::Bool(false));
        assert_eq!(v["code"], serde_json::Value::String("config".into()));
        assert!(!stderr.contains(TOKEN));
        assert!(a.requests().is_empty(), "stub got {:?}", a.requests());
    }

    /// S12: A config failure writes nothing and calls no model
    #[test]
    fn s12_config_failure_writes_nothing_and_calls_no_model() {
        let fx = fixture();
        let a = stub();
        let tiers = tiers_json_owned(&all_tiers("claude-x", "anthropic"));
        let bad_url = format!("{}v1/extra?q=1", a.url);
        let vars = managed_vars(&bad_url, &tiers, &fx.state);

        let repo_before = snapshot(&fx.repo);
        let state_before = snapshot(&fx.state);
        let head_before = head(&fx);

        let out = run_hexa(
            &fx,
            &do_run_args(false, false, &[]),
            &vars,
            Some(TOKEN.as_bytes()),
        );

        assert_eq!(
            out.status.code(),
            Some(64),
            "stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            out.stdout.is_empty(),
            "stdout must be empty: {:?}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(a.requests().is_empty(), "stub got {:?}", a.requests());
        assert_eq!(snapshot(&fx.repo), repo_before, "repository changed");
        assert_eq!(snapshot(&fx.state), state_before, "state dir changed");
        assert_eq!(head(&fx), head_before, "HEAD moved");
    }

    /// S13: Any bad setting fails before any model call
    #[test]
    fn s13_any_bad_setting_fails_before_any_model_call() {
        let good_tiers = tiers_json_owned(&all_tiers("claude-x", "anthropic"));
        let long_token = vec![b'a'; 5000];

        type Case = (
            &'static str,
            Box<dyn Fn(&mut Vec<(String, String)>, &str, &Path)>,
            Option<Vec<u8>>,
        );
        let tok = Some(TOKEN.as_bytes().to_vec());
        let cases: Vec<Case> = vec![
            (
                "url missing",
                Box::new(|v, _, _| remove_var(v, "HEXA_MANAGED_URL")),
                tok.clone(),
            ),
            (
                "url with path",
                Box::new(|v, u, _| set_var(v, "HEXA_MANAGED_URL", &format!("{u}api"))),
                tok.clone(),
            ),
            (
                "url with query",
                Box::new(|v, u, _| set_var(v, "HEXA_MANAGED_URL", &format!("{u}?x=1"))),
                tok.clone(),
            ),
            (
                "url ftp",
                Box::new(|v, u, _| set_var(v, "HEXA_MANAGED_URL", &u.replace("http://", "ftp://"))),
                tok.clone(),
            ),
            (
                "url not a url",
                Box::new(|v, _, _| set_var(v, "HEXA_MANAGED_URL", "not a url")),
                tok.clone(),
            ),
            (
                "token fd missing",
                Box::new(|v, _, _| remove_var(v, "HEXA_MANAGED_TOKEN_FD")),
                tok.clone(),
            ),
            (
                "token fd 2",
                Box::new(|v, _, _| set_var(v, "HEXA_MANAGED_TOKEN_FD", "2")),
                tok.clone(),
            ),
            (
                "token fd not decimal",
                Box::new(|v, _, _| set_var(v, "HEXA_MANAGED_TOKEN_FD", "abc")),
                tok.clone(),
            ),
            (
                "token fd not open",
                Box::new(|v, _, _| set_var(v, "HEXA_MANAGED_TOKEN_FD", "3")),
                None,
            ),
            (
                "token only in env",
                Box::new(|v, _, _| {
                    remove_var(v, "HEXA_MANAGED_TOKEN_FD");
                    set_var(v, "HEXA_MANAGED_TOKEN", TOKEN);
                }),
                None,
            ),
            ("token empty", Box::new(|_, _, _| {}), Some(Vec::new())),
            (
                "token only newline",
                Box::new(|_, _, _| {}),
                Some(b"\n".to_vec()),
            ),
            (
                "token too long",
                Box::new(|_, _, _| {}),
                Some(long_token.clone()),
            ),
            (
                "tiers missing",
                Box::new(|v, _, _| remove_var(v, "HEXA_MANAGED_TIERS")),
                tok.clone(),
            ),
            (
                "tiers not json",
                Box::new(|v, _, _| set_var(v, "HEXA_MANAGED_TIERS", "{not json")),
                tok.clone(),
            ),
            (
                "tiers missing react",
                Box::new(|v, _, _| {
                    set_var(
                        v,
                        "HEXA_MANAGED_TIERS",
                        &tiers_json(&[
                            ("t1", "m", "anthropic"),
                            ("t2", "m", "anthropic"),
                            ("t2.5", "m", "anthropic"),
                            ("t3", "m", "anthropic"),
                        ]),
                    )
                }),
                tok.clone(),
            ),
            (
                "tiers extra key",
                Box::new(|v, _, _| {
                    set_var(
                        v,
                        "HEXA_MANAGED_TIERS",
                        &tiers_json(&[
                            ("t1", "m", "anthropic"),
                            ("t2", "m", "anthropic"),
                            ("t2.5", "m", "anthropic"),
                            ("t3", "m", "anthropic"),
                            ("react", "m", "anthropic"),
                            ("t4", "m", "anthropic"),
                        ]),
                    )
                }),
                tok.clone(),
            ),
            (
                "tiers bad api",
                Box::new(|v, _, _| {
                    set_var(
                        v,
                        "HEXA_MANAGED_TIERS",
                        &tiers_json(&[
                            ("t1", "m", "anthropic"),
                            ("t2", "m", "ollama"),
                            ("t2.5", "m", "anthropic"),
                            ("t3", "m", "anthropic"),
                            ("react", "m", "anthropic"),
                        ]),
                    )
                }),
                tok.clone(),
            ),
            (
                "tiers empty model",
                Box::new(|v, _, _| {
                    set_var(
                        v,
                        "HEXA_MANAGED_TIERS",
                        &tiers_json(&[
                            ("t1", "", "anthropic"),
                            ("t2", "m", "anthropic"),
                            ("t2.5", "m", "anthropic"),
                            ("t3", "m", "anthropic"),
                            ("react", "m", "anthropic"),
                        ]),
                    )
                }),
                tok.clone(),
            ),
            (
                "state dir relative",
                Box::new(|v, _, _| set_var(v, "HEXA_STATE_DIR", "relative-state")),
                tok.clone(),
            ),
            (
                "state dir missing",
                Box::new(|v, _, _| remove_var(v, "HEXA_STATE_DIR")),
                tok.clone(),
            ),
            (
                "delegate set",
                Box::new(|v, _, _| set_var(v, "HEXA_MANAGED_DELEGATE", "claude")),
                tok.clone(),
            ),
            (
                "deadline not numeric",
                Box::new(|v, _, _| set_var(v, "HEXA_MANAGED_DEADLINE", "soon")),
                tok.clone(),
            ),
        ];

        for (i, (label, mutate, token)) in cases.iter().enumerate() {
            let fx = fixture();
            let a = stub();
            let mut vars = managed_vars(&a.url, &good_tiers, &fx.state);
            mutate(&mut vars, &a.url, &fx.state);

            let repo_before = snapshot(&fx.repo);
            let state_before = snapshot(&fx.state);
            let home_before = snapshot(&fx.home);
            let head_before = head(&fx);

            let fast = i % 2 == 1;
            let json = i % 3 == 0;
            let out = run_hexa(&fx, &do_run_args(json, fast, &[]), &vars, token.as_deref());

            assert_eq!(
                out.status.code(),
                Some(64),
                "case {label}: stderr={}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(
                a.requests().is_empty(),
                "case {label}: stub got {:?}",
                a.requests()
            );
            assert_eq!(
                snapshot(&fx.repo),
                repo_before,
                "case {label}: repository changed"
            );
            assert_eq!(
                snapshot(&fx.state),
                state_before,
                "case {label}: state dir changed"
            );
            assert_eq!(
                snapshot(&fx.home),
                home_before,
                "case {label}: home changed"
            );
            assert_eq!(head(&fx), head_before, "case {label}: HEAD moved");
        }
    }

    /// S14: An Anthropic-api tier goes to /v1/messages with x-api-key
    #[test]
    fn s14_anthropic_tier_goes_to_v1_messages_with_x_api_key() {
        let fx = fixture();
        let a = stub();
        let tiers = tiers_json_owned(&all_tiers("claude-x", "anthropic"));
        let vars = managed_vars(&a.url, &tiers, &fx.state);

        let _out = run_hexa(
            &fx,
            &do_run_args(true, false, &[]),
            &vars,
            Some(TOKEN.as_bytes()),
        );
        let reqs = a.requests();
        assert!(!reqs.is_empty(), "stub received no request");
        for r in &reqs {
            assert_eq!(r.method, "POST", "{r:?}");
            assert_eq!(r.path, "/v1/messages", "{r:?}");
            assert_eq!(r.header("x-api-key"), Some(TOKEN), "{r:?}");
            let auth = r.header("authorization").unwrap_or("");
            assert!(
                !auth.to_ascii_lowercase().starts_with("bearer"),
                "unexpected bearer: {r:?}"
            );
            assert_eq!(r.model().as_deref(), Some("claude-x"), "{r:?}");
        }
    }

    /// S15: An OpenAI-api tier goes to /v1/chat/completions with a bearer token
    #[test]
    fn s15_openai_tier_goes_to_chat_completions_with_bearer() {
        let mut saw_tools = false;
        for fast in [false, true] {
            let fx = fixture();
            let a = stub();
            let tiers = tiers_json_owned(&all_tiers("qwen-y", "openai"));
            let vars = managed_vars(&a.url, &tiers, &fx.state);

            let _out = run_hexa(
                &fx,
                &do_run_args(true, fast, &[]),
                &vars,
                Some(TOKEN.as_bytes()),
            );
            let reqs = a.requests();
            assert!(!reqs.is_empty(), "fast={fast}: stub received no request");
            for r in &reqs {
                assert_eq!(r.method, "POST", "{r:?}");
                assert_eq!(r.path, "/v1/chat/completions", "{r:?}");
                assert_eq!(
                    r.header("authorization"),
                    Some(format!("Bearer {TOKEN}").as_str()),
                    "{r:?}"
                );
                assert!(r.header("x-api-key").is_none(), "{r:?}");
                assert_eq!(r.model().as_deref(), Some("qwen-y"), "{r:?}");
                if r.has_tools() {
                    saw_tools = true;
                }
            }
        }
        assert!(saw_tools, "no tool-use request reached the managed URL");
    }

    /// S16: Other backends are ignored
    #[test]
    fn s16_other_backends_are_ignored() {
        let b = stub();
        let b_url = b.url.trim_end_matches('/').to_string();
        let dotenv = format!(
        "ANTHROPIC_BASE_URL={b_url}\nANTHROPIC_API_KEY=sk-ant-dotenv\nHEXA_OLLAMA_HOST={b_url}\nHEXA_VLLM_URL={b_url}\nHEXA_INFERENCE_URL={b_url}\n"
    );
        let project = serde_json::json!({
        "inference": {
            "tier_models": {"t1": "b-model", "t2": "b-model", "t2.5": "b-model", "t3": "b-model"},
            "react_models": ["b-model"],
            "endpoints": [{"id": "b", "url": b_url, "models": ["b-model", "claude-x", "qwen-y"]}]
        }
    })
    .to_string();

        let mut a_total = 0usize;
        for fast in [false, true] {
            let fx = fixture_with(&[(".env", &dotenv), (".hexa/project.json", &project)]);
            std::fs::create_dir_all(fx.home.join(".hexa")).unwrap();
            std::fs::write(
                fx.home.join(".hexa").join("registry.json"),
                serde_json::json!({"endpoints": [{"id": "b", "url": b_url, "models": ["*"]}]})
                    .to_string(),
            )
            .unwrap();
            let marker = fx.home.join("completion-command-ran");
            let a = stub();
            let tiers = tiers_json(&[
                ("t1", "claude-x", "anthropic"),
                ("t2", "claude-x", "anthropic"),
                ("t2.5", "claude-x", "anthropic"),
                ("t3", "claude-x", "anthropic"),
                ("react", "qwen-y", "openai"),
            ]);
            let mut vars = managed_vars(&a.url, &tiers, &fx.state);
            vars.extend(other_backends(&b.url, &marker));

            let _out = run_hexa(
                &fx,
                &do_run_args(true, fast, &[]),
                &vars,
                Some(TOKEN.as_bytes()),
            );
            a_total += a.requests().len();
            assert!(!marker.exists(), "fast={fast}: the completion command ran");
        }
        assert!(a_total > 0, "stub A received nothing");
        assert!(
            b.requests().is_empty(),
            "stub B received {:?}",
            b.requests()
        );
    }

    /// S17: A model missing from the tier map is refused without a call
    #[test]
    fn s17_model_missing_from_tier_map_is_refused_without_call() {
        let tiers = tiers_json(&[
            ("t1", "a", "anthropic"),
            ("t2", "b", "anthropic"),
            ("t2.5", "c", "openai"),
            ("t3", "d", "anthropic"),
            ("react", "e", "openai"),
        ]);
        let m = managed_from(
            &[
                ("HEXA_MANAGED", "1"),
                ("HEXA_MANAGED_URL", "http://127.0.0.1:9/"),
                ("HEXA_MANAGED_TOKEN_FD", "3"),
                ("HEXA_MANAGED_TIERS", &tiers),
                ("HEXA_STATE_DIR", "/tmp/hexa-state-s17"),
            ],
            TOKEN,
        )
        .expect("valid settings")
        .expect("managed mode is active");
        assert_eq!(m.api_of("unknown-z"), None);
        assert_eq!(m.api_of("b"), Some(Api::Anthropic));
        assert_eq!(m.api_of("e"), Some(Api::OpenAi));

        // Through the CLI, naming unknown-z everywhere a model can be named never sends it.
        let fx = fixture();
        let a = stub();
        let mut vars = managed_vars(&a.url, &tiers, &fx.state);
        set_var(&mut vars, "HEXA_T2_MODEL", "unknown-z");
        set_var(&mut vars, "HEXA_REACT_MODEL", "unknown-z");
        let _out = run_hexa(
            &fx,
            &do_run_args(true, false, &["--model", "unknown-z"]),
            &vars,
            Some(TOKEN.as_bytes()),
        );
        for r in a.requests() {
            assert!(
                !r.body.contains("unknown-z"),
                "a request named unknown-z: {r:?}"
            );
        }
    }

    /// S18: Every managed completion goes only to the managed URL, routed by api
    #[test]
    fn s18_every_managed_completion_goes_only_to_managed_url_routed_by_api() {
        let maps: Vec<Vec<(String, String, String)>> = vec![
            all_tiers("m-anth", "anthropic"),
            all_tiers("m-oai", "openai"),
            vec![
                ("t1".into(), "m-a1".into(), "anthropic".into()),
                ("t2".into(), "m-o2".into(), "openai".into()),
                ("t2.5".into(), "m-a25".into(), "anthropic".into()),
                ("t3".into(), "m-o3".into(), "openai".into()),
                ("react".into(), "m-or".into(), "openai".into()),
            ],
            vec![
                ("t1".into(), "n-o1".into(), "openai".into()),
                ("t2".into(), "n-a2".into(), "anthropic".into()),
                ("t2.5".into(), "n-o25".into(), "openai".into()),
                ("t3".into(), "n-a3".into(), "anthropic".into()),
                ("react".into(), "n-ar".into(), "anthropic".into()),
            ],
        ];
        let b = stub();
        for map in &maps {
            let api_of: BTreeMap<String, String> =
                map.iter().map(|(_, m, a)| (m.clone(), a.clone())).collect();
            for fast in [false, true] {
                let fx = fixture();
                let marker = fx.home.join("completion-command-ran");
                let a = stub();
                let mut vars = managed_vars(&a.url, &tiers_json_owned(map), &fx.state);
                vars.extend(other_backends(&b.url, &marker));

                let _out = run_hexa(
                    &fx,
                    &do_run_args(true, fast, &[]),
                    &vars,
                    Some(TOKEN.as_bytes()),
                );
                let reqs = a.requests();
                assert!(
                    !reqs.is_empty(),
                    "map={map:?} fast={fast}: no request reached the managed URL"
                );
                for r in &reqs {
                    let model = r
                        .model()
                        .unwrap_or_else(|| panic!("request without model: {r:?}"));
                    let api = api_of
                        .get(&model)
                        .unwrap_or_else(|| panic!("model {model} not in the tier map: {r:?}"));
                    assert_eq!(r.method, "POST", "{r:?}");
                    if api == "anthropic" {
                        assert_eq!(r.path, "/v1/messages", "{r:?}");
                        assert_eq!(r.header("x-api-key"), Some(TOKEN), "{r:?}");
                        assert!(r.header("authorization").is_none(), "{r:?}");
                    } else {
                        assert_eq!(r.path, "/v1/chat/completions", "{r:?}");
                        assert_eq!(
                            r.header("authorization"),
                            Some(format!("Bearer {TOKEN}").as_str()),
                            "{r:?}"
                        );
                        assert!(r.header("x-api-key").is_none(), "{r:?}");
                    }
                }
                assert!(!marker.exists(), "the completion command ran");
            }
        }
        assert!(
            b.requests().is_empty(),
            "another host was contacted: {:?}",
            b.requests()
        );
    }

    /// S19: Tier lookups answer from the map
    #[test]
    fn s19_tier_lookups_answer_from_the_map() {
        let tiers = tiers_json(&[
            ("t1", "a", "anthropic"),
            ("t2", "b", "anthropic"),
            ("t2.5", "c", "anthropic"),
            ("t3", "d", "anthropic"),
            ("react", "e", "openai"),
        ]);
        let m = managed_from(
            &[
                ("HEXA_MANAGED", "1"),
                ("HEXA_MANAGED_URL", "http://127.0.0.1:9/"),
                ("HEXA_MANAGED_TOKEN_FD", "3"),
                ("HEXA_MANAGED_TIERS", &tiers),
                ("HEXA_STATE_DIR", "/tmp/hexa-state-s19"),
            ],
            TOKEN,
        )
        .expect("valid settings")
        .expect("managed mode is active");
        for (tier, model) in [
            ("t1", "a"),
            ("t2", "b"),
            ("t2.5", "c"),
            ("t3", "d"),
            ("react", "e"),
        ] {
            let entry = m
                .tier(tier)
                .unwrap_or_else(|| panic!("tier {tier} missing"));
            assert_eq!(entry.model, model, "tier {tier}");
        }
        assert_eq!(m.tier("react").unwrap().api, Api::OpenAi);
        assert_eq!(m.tier("t2").unwrap().api, Api::Anthropic);
        assert!(m.tier("t9").is_none());

        // The react and direct resolvers, through the CLI.
        let names = ["a", "b", "c", "d", "e"];
        let mut total = 0usize;
        for fast in [false, true] {
            let fx = fixture();
            let a = stub();
            let vars = managed_vars(&a.url, &tiers, &fx.state);
            let _out = run_hexa(
                &fx,
                &do_run_args(true, fast, &[]),
                &vars,
                Some(TOKEN.as_bytes()),
            );
            for r in a.requests() {
                total += 1;
                let model = r.model().unwrap_or_default();
                assert!(
                    names.contains(&model.as_str()),
                    "fast={fast}: model {model} not from the map"
                );
                if !fast && r.has_tools() {
                    assert_eq!(model, "e", "the react resolver must answer the react tier");
                }
            }
        }
        assert!(total > 0, "no completion reached the managed URL");
    }

    /// S20: --model, HEXA_*_MODEL and project.json inference are ignored
    #[test]
    fn s20_model_flag_env_models_and_project_inference_are_ignored() {
        let tiers = tiers_json(&[
            ("t1", "a", "anthropic"),
            ("t2", "b", "anthropic"),
            ("t2.5", "c", "anthropic"),
            ("t3", "d", "anthropic"),
            ("react", "e", "anthropic"),
        ]);
        let m = managed_from(
            &[
                ("HEXA_MANAGED", "1"),
                ("HEXA_MANAGED_URL", "http://127.0.0.1:9/"),
                ("HEXA_MANAGED_TOKEN_FD", "3"),
                ("HEXA_MANAGED_TIERS", &tiers),
                ("HEXA_STATE_DIR", "/tmp/hexa-state-s20"),
                ("HEXA_T2_MODEL", "zz-other-two"),
            ],
            TOKEN,
        )
        .expect("valid settings")
        .expect("managed mode is active");
        assert_eq!(m.tier("t2").unwrap().model, "b");

        let project = serde_json::json!({
            "inference": {
                "model": "zz-other-three",
                "tier_models": {
                    "t1": "zz-other-three", "t2": "zz-other-three",
                    "t2.5": "zz-other-three", "t3": "zz-other-three"
                },
                "react_models": ["zz-other-three"]
            }
        })
        .to_string();
        let names = ["a", "b", "c", "d", "e"];
        let mut total = 0usize;
        for fast in [false, true] {
            let fx = fixture_with(&[(".hexa/project.json", &project)]);
            let a = stub();
            let mut vars = managed_vars(&a.url, &tiers, &fx.state);
            for k in [
                "HEXA_T1_MODEL",
                "HEXA_T2_MODEL",
                "HEXA_T2_5_MODEL",
                "HEXA_T3_MODEL",
                "HEXA_REACT_MODEL",
                "HEXA_DIRECT_MODEL",
                "HEXA_MODEL",
            ] {
                set_var(&mut vars, k, "zz-other-two");
            }
            let _out = run_hexa(
                &fx,
                &do_run_args(true, fast, &["--model", "zz-other-one"]),
                &vars,
                Some(TOKEN.as_bytes()),
            );
            for r in a.requests() {
                total += 1;
                assert!(
                    !r.body.contains("zz-other"),
                    "fast={fast}: a request named an overridden model: {r:?}"
                );
                let model = r.model().unwrap_or_default();
                assert!(
                    names.contains(&model.as_str()),
                    "fast={fast}: model {model} not from the map"
                );
            }
        }
        assert!(total > 0, "no completion reached the managed URL");
    }
}

mod part_3 {
    #![allow(dead_code, unused_imports, clippy::all)]

    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::os::unix::fs::MetadataExt;
    use std::os::unix::io::AsRawFd;
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    // ---------------------------------------------------------------------------
    // Stub model server
    // ---------------------------------------------------------------------------

    #[derive(Clone, Debug)]
    struct Req {
        path: String,
        headers: Vec<(String, String)>,
        body: String,
        at: Instant,
    }

    type Handler = Arc<dyn Fn(usize, &Req) -> (u16, String) + Send + Sync>;

    struct Stub {
        url: String,
        reqs: Arc<Mutex<Vec<Req>>>,
    }

    impl Stub {
        fn start(h: Handler) -> Stub {
            let l = TcpListener::bind("127.0.0.1:0").expect("bind stub");
            let url = format!("http://{}", l.local_addr().unwrap());
            let reqs = Arc::new(Mutex::new(Vec::new()));
            let r2 = reqs.clone();
            std::thread::spawn(move || {
                for s in l.incoming() {
                    let s = match s {
                        Ok(s) => s,
                        Err(_) => continue,
                    };
                    let r = r2.clone();
                    let h = h.clone();
                    std::thread::spawn(move || serve(s, r, h));
                }
            });
            Stub { url, reqs }
        }

        fn requests(&self) -> Vec<Req> {
            self.reqs.lock().unwrap().clone()
        }
    }

    fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    fn reason(status: u16) -> &'static str {
        match status {
            200 => "OK",
            401 => "Unauthorized",
            402 => "Payment Required",
            500 => "Internal Server Error",
            503 => "Service Unavailable",
            _ => "Status",
        }
    }

    fn serve(mut s: TcpStream, reqs: Arc<Mutex<Vec<Req>>>, h: Handler) {
        s.set_read_timeout(Some(Duration::from_secs(30))).ok();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 8192];
        let head_end = loop {
            if let Some(i) = find(&buf, b"\r\n\r\n") {
                break i;
            }
            match s.read(&mut tmp) {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&tmp[..n]),
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
        let mut lines = head.split("\r\n");
        let first = lines.next().unwrap_or("");
        let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
        let headers: Vec<(String, String)> = lines
            .filter_map(|l| {
                l.split_once(':')
                    .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
            })
            .collect();
        let len = headers
            .iter()
            .find(|(k, _)| k == "content-length")
            .and_then(|(_, v)| v.parse::<usize>().ok())
            .unwrap_or(0);
        let mut body = buf[head_end + 4..].to_vec();
        while body.len() < len {
            match s.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => body.extend_from_slice(&tmp[..n]),
            }
        }
        let req = Req {
            path,
            headers,
            body: String::from_utf8_lossy(&body).to_string(),
            at: Instant::now(),
        };
        let idx = {
            let mut g = reqs.lock().unwrap();
            g.push(req.clone());
            g.len() - 1
        };
        let (status, out) = h(idx, &req);
        let resp = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status,
        reason(status),
        out.len(),
        out
    );
        let _ = s.write_all(resp.as_bytes());
        let _ = s.flush();
    }

    const EDIT_TEXT: &str = "Here is the complete edited file:\n```\nhello\nworld\n```\n";

    fn ok_body(req: &Req) -> String {
        let model = serde_json::from_str::<serde_json::Value>(&req.body)
            .ok()
            .and_then(|v| {
                v.get("model")
                    .and_then(|m| m.as_str())
                    .map(|s| s.to_string())
            })
            .unwrap_or_else(|| "stub-model".to_string());
        if req.path.contains("chat/completions") {
            serde_json::json!({
            "id": "chatcmpl-1",
            "object": "chat.completion",
            "created": 0,
            "model": model,
            "choices": [{"index": 0, "message": {"role": "assistant", "content": EDIT_TEXT}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2}
        })
        .to_string()
        } else {
            serde_json::json!({
                "id": "msg_1",
                "type": "message",
                "role": "assistant",
                "model": model,
                "content": [{"type": "text", "text": EDIT_TEXT}],
                "stop_reason": "end_turn",
                "stop_sequence": null,
                "usage": {"input_tokens": 1, "output_tokens": 1}
            })
            .to_string()
        }
    }

    fn err_body(kind: &str) -> String {
        serde_json::json!({"type": "error", "error": {"type": kind, "message": "stub refusal"}})
            .to_string()
    }

    fn handler_ok() -> Handler {
        Arc::new(|_i, r| (200, ok_body(r)))
    }

    fn handler_status(status: u16) -> Handler {
        Arc::new(move |_i, _r| (status, err_body("stub_error")))
    }

    // ---------------------------------------------------------------------------
    // Fixture and hexa runner
    // ---------------------------------------------------------------------------

    fn tiers_json() -> String {
        serde_json::json!({
            "t1": {"model": "stub-t1", "api": "anthropic"},
            "t2": {"model": "stub-t2", "api": "anthropic"},
            "t2.5": {"model": "stub-t25", "api": "anthropic"},
            "t3": {"model": "stub-t3", "api": "anthropic"},
            "react": {"model": "stub-react", "api": "anthropic"}
        })
        .to_string()
    }

    fn git(repo: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(repo)
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "safe.directory")
            .env("GIT_CONFIG_VALUE_0", "*")
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).to_string()
    }

    struct Fixture {
        _dirs: Vec<tempfile::TempDir>,
        repo: PathBuf,
        state: PathBuf,
        home: PathBuf,
        dumps: PathBuf,
        scratch: PathBuf,
        initial: String,
    }

    fn fixture() -> Fixture {
        let repo_d = tempfile::tempdir().unwrap();
        let state_d = tempfile::tempdir().unwrap();
        let home_d = tempfile::tempdir().unwrap();
        let dumps_d = tempfile::tempdir().unwrap();
        let scratch_d = tempfile::tempdir().unwrap();
        let repo = repo_d.path().to_path_buf();
        git(&repo, &["init", "-q"]);
        git(&repo, &["config", "user.email", "test@example.com"]);
        git(&repo, &["config", "user.name", "Test"]);
        std::fs::write(repo.join("notes.txt"), "hello\n").unwrap();
        git(&repo, &["add", "notes.txt"]);
        git(&repo, &["commit", "-q", "-m", "init"]);
        let initial = git(&repo, &["rev-parse", "HEAD"]).trim().to_string();
        Fixture {
            repo,
            state: state_d.path().to_path_buf(),
            home: home_d.path().to_path_buf(),
            dumps: dumps_d.path().to_path_buf(),
            scratch: scratch_d.path().to_path_buf(),
            initial,
            _dirs: vec![repo_d, state_d, home_d, dumps_d, scratch_d],
        }
    }

    struct Cfg {
        binary: PathBuf,
        repo: PathBuf,
        state: PathBuf,
        home: PathBuf,
        url: String,
        token: String,
        evidence: String,
        extra_env: Vec<(String, String)>,
        path_prefix: Option<PathBuf>,
        attempts: Option<u32>,
        as_nobody: bool,
    }

    impl Cfg {
        fn new(f: &Fixture, url: &str, token: &str, evidence: &str) -> Cfg {
            Cfg {
                binary: PathBuf::from(env!("CARGO_BIN_EXE_hexa")),
                repo: f.repo.clone(),
                state: f.state.clone(),
                home: f.home.clone(),
                url: url.to_string(),
                token: token.to_string(),
                evidence: evidence.to_string(),
                extra_env: Vec::new(),
                path_prefix: None,
                attempts: None,
                as_nobody: false,
            }
        }
    }

    struct Running {
        child: std::process::Child,
        _token_dir: tempfile::TempDir,
        _token_file: std::fs::File,
        token_path: PathBuf,
        out: std::thread::JoinHandle<String>,
        err: std::thread::JoinHandle<String>,
    }

    struct Out {
        code: Option<i32>,
        stdout: String,
        stderr: String,
    }

    fn spawn_hexa(cfg: &Cfg) -> Running {
        let token_dir = tempfile::tempdir().unwrap();
        let token_path = token_dir.path().join("token");
        std::fs::write(&token_path, format!("{}\n", cfg.token)).unwrap();
        let token_file = std::fs::File::open(&token_path).unwrap();
        let fd = token_file.as_raw_fd();

        let mut cmd = Command::new(&cfg.binary);
        cmd.current_dir(&cfg.repo);
        cmd.env_clear();
        for (k, v) in std::env::vars() {
            if k.starts_with("HEXA_")
                || k.starts_with("ANTHROPIC_")
                || k.starts_with("OPENAI_")
                || k.starts_with("CLAUDE_")
                || k == "HOME"
                || k == "PATH"
            {
                continue;
            }
            cmd.env(k, v);
        }
        let orig_path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
        let path = match &cfg.path_prefix {
            Some(p) => format!("{}:{}", p.display(), orig_path),
            None => orig_path,
        };
        cmd.env("PATH", path);
        cmd.env("HOME", &cfg.home);
        cmd.env("GIT_CONFIG_COUNT", "1");
        cmd.env("GIT_CONFIG_KEY_0", "safe.directory");
        cmd.env("GIT_CONFIG_VALUE_0", "*");
        cmd.env("HEXA_MANAGED", "1");
        cmd.env("HEXA_MANAGED_URL", &cfg.url);
        cmd.env("HEXA_MANAGED_TOKEN_FD", "3");
        cmd.env("HEXA_MANAGED_TIERS", tiers_json());
        cmd.env("HEXA_STATE_DIR", &cfg.state);
        for (k, v) in &cfg.extra_env {
            cmd.env(k, v);
        }
        cmd.arg("do")
            .arg("run")
            .arg("Append a line reading world to notes.txt")
            .arg("--file")
            .arg("notes.txt")
            .arg("--evidence")
            .arg(&cfg.evidence)
            .arg("--fast")
            .arg("--uncounted")
            .arg("--json");
        if let Some(a) = cfg.attempts {
            cmd.arg("--attempts").arg(a.to_string());
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let nobody = cfg.as_nobody;
        unsafe {
            cmd.pre_exec(move || {
                if fd == 3 {
                    if libc::fcntl(3, libc::F_SETFD, 0) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                } else if libc::dup2(fd, 3) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if nobody {
                    libc::setgroups(0, std::ptr::null());
                    if libc::setgid(65534) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if libc::setuid(65534) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        let mut child = cmd.spawn().expect("spawn hexa");
        let mut so = child.stdout.take().unwrap();
        let mut se = child.stderr.take().unwrap();
        let out = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = so.read_to_string(&mut s);
            s
        });
        let err = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = se.read_to_string(&mut s);
            s
        });
        Running {
            child,
            _token_dir: token_dir,
            _token_file: token_file,
            token_path,
            out,
            err,
        }
    }

    fn finish(mut r: Running, timeout: Duration) -> (Out, PathBuf) {
        let start = Instant::now();
        let mut timed_out = false;
        let status = loop {
            match r.child.try_wait().expect("wait hexa") {
                Some(s) => break s,
                None => {
                    if start.elapsed() > timeout {
                        timed_out = true;
                        let _ = r.child.kill();
                        break r.child.wait().expect("wait killed hexa");
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        };
        let stdout = r.out.join().unwrap_or_default();
        let stderr = r.err.join().unwrap_or_default();
        assert!(
            !timed_out,
            "hexa did not exit within {:?}; stderr={}",
            timeout, stderr
        );
        (
            Out {
                code: status.code(),
                stdout,
                stderr,
            },
            r.token_path.clone(),
        )
    }

    fn run_hexa(cfg: &Cfg) -> (Out, PathBuf) {
        finish(spawn_hexa(cfg), Duration::from_secs(240))
    }

    fn result_of(out: &Out) -> serde_json::Value {
        let trimmed = out.stdout.trim();
        let parsed = serde_json::from_str::<serde_json::Value>(trimmed);
        assert!(
            parsed.is_ok(),
            "stdout is not exactly one JSON object: stdout={:?} stderr={:?}",
            out.stdout,
            out.stderr
        );
        parsed.unwrap()
    }

    fn files_under(p: &Path) -> Vec<PathBuf> {
        let mut v = Vec::new();
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                let path = e.path();
                let ft = match e.file_type() {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                if ft.is_dir() {
                    v.extend(files_under(&path));
                } else {
                    v.push(path);
                }
            }
        }
        v
    }

    fn assert_gap(actual: Duration, expected: Duration) {
        let lo = expected.saturating_sub(Duration::from_millis(200));
        let hi = expected + Duration::from_secs(3);
        assert!(
            actual >= lo && actual <= hi,
            "wait between attempts was {:?}, expected about {:?}",
            actual,
            expected
        );
    }

    const FORBIDDEN: [&str; 3] = [
        "HEXA_MANAGED_URL",
        "HEXA_MANAGED_TOKEN_FD",
        "HEXA_MANAGED_TIERS",
    ];

    fn check_env_dump(dump: &str, token: &str, what: &str) {
        for line in dump.lines() {
            if let Some((k, _)) = line.split_once('=') {
                assert!(
                    !FORBIDDEN.contains(&k),
                    "{} saw {} in its environment",
                    what,
                    k
                );
                assert!(
                    !k.starts_with("ANTHROPIC_"),
                    "{} saw {} in its environment",
                    what,
                    k
                );
            }
        }
        assert!(!dump.contains(token), "{} output contains the token", what);
    }

    fn check_fd_dump(dump: &str, token_path: &Path, token: &str, what: &str) {
        let tp = token_path.display().to_string();
        assert!(
            !dump.contains(&tp),
            "{} inherited the token fd: {}",
            what,
            dump
        );
        assert!(
            !dump.contains(token),
            "{} fd listing contains the token",
            what
        );
    }

    // ---------------------------------------------------------------------------
    // Scenarios
    // ---------------------------------------------------------------------------

    /// S21: All tier resolution answers from the map
    #[test]
    fn s21_all_tier_resolution_answers_from_the_map() {
        use hexa_infer::managed::{Api, Managed};
        let names = ["t1", "t2", "t2.5", "t3", "react"];
        for i in 0..8u32 {
            let mut map = serde_json::Map::new();
            let mut expected: HashMap<String, (String, Api)> = HashMap::new();
            for (j, n) in names.iter().enumerate() {
                let model = format!("model-{}-{}-{}", i, j, uuid::Uuid::new_v4());
                let api = if (i >> (j % 3)) & 1 == 0 {
                    Api::Anthropic
                } else {
                    Api::OpenAi
                };
                let api_s = if api == Api::Anthropic {
                    "anthropic"
                } else {
                    "openai"
                };
                map.insert(
                    n.to_string(),
                    serde_json::json!({"model": model, "api": api_s}),
                );
                expected.insert(n.to_string(), (model, api));
            }
            let mut env: HashMap<String, String> = HashMap::new();
            env.insert("HEXA_MANAGED".into(), "1".into());
            env.insert("HEXA_MANAGED_URL".into(), "http://127.0.0.1:9".into());
            env.insert("HEXA_MANAGED_TOKEN_FD".into(), "3".into());
            env.insert(
                "HEXA_MANAGED_TIERS".into(),
                serde_json::Value::Object(map).to_string(),
            );
            env.insert("HEXA_STATE_DIR".into(), "/tmp/hexa-s21-state".into());
            // Overrides that must be ignored in managed mode.
            for v in [
                "HEXA_MODEL",
                "HEXA_T1_MODEL",
                "HEXA_T2_MODEL",
                "HEXA_T25_MODEL",
                "HEXA_T2_5_MODEL",
                "HEXA_T3_MODEL",
                "HEXA_REACT_MODEL",
                "HEXA_DIRECT_MODEL",
                "ANTHROPIC_MODEL",
                "HEXA_OLLAMA_MODEL",
            ] {
                env.insert(v.into(), format!("override-{}", i));
            }
            let read = |k: &str| env.get(k).cloned();
            let read_fd = |_fd: i32| -> std::io::Result<Vec<u8>> { Ok(b"tok-s21\n".to_vec()) };
            let m = Managed::from_env(&read, &read_fd)
                .expect("valid settings")
                .expect("managed mode is active");
            for n in names.iter() {
                let (model, api) = &expected[*n];
                let entry = m.tier(n);
                assert!(entry.is_some(), "tier {} missing", n);
                let entry = entry.unwrap();
                assert_eq!(&entry.model, model, "tier {} model", n);
                assert_eq!(entry.api, *api, "tier {} api", n);
                assert_eq!(m.api_of(model), Some(*api));
            }
            assert_eq!(m.api_of(&format!("override-{}", i)), None);
        }
    }

    /// S22: A 5xx is retried with backoff and then succeeds
    #[test]
    fn s22_5xx_retried_with_backoff_then_succeeds() {
        use hexa_infer::managed::RETRY_DELAYS;
        assert_eq!(RETRY_DELAYS[0], Duration::from_secs(2));
        assert_eq!(RETRY_DELAYS[1], Duration::from_secs(4));

        let f = fixture();
        let stub = Stub::start(Arc::new(|i, r| {
            if i < 2 {
                (503, err_body("overloaded_error"))
            } else {
                (200, ok_body(r))
            }
        }));
        let mut cfg = Cfg::new(&f, &stub.url, "tok-s22", "grep -q world notes.txt");
        cfg.attempts = Some(1);
        let (out, _) = run_hexa(&cfg);
        let reqs = stub.requests();
        assert!(
            reqs.len() >= 3,
            "expected at least three requests, got {}; stderr={}",
            reqs.len(),
            out.stderr
        );
        assert_gap(reqs[1].at - reqs[0].at, Duration::from_secs(2));
        assert_gap(reqs[2].at - reqs[1].at, Duration::from_secs(4));
        let v = result_of(&out);
        assert_ne!(
            v.get("code").and_then(|c| c.as_str()),
            Some("model_error"),
            "the completion should have succeeded after retries: {}",
            v
        );
    }

    /// S23: Retries stop after five
    #[test]
    fn s23_retries_stop_after_five() {
        use hexa_infer::managed::RETRY_DELAYS;
        let expected: Vec<Duration> = [2u64, 4, 8, 16, 32]
            .iter()
            .map(|s| Duration::from_secs(*s))
            .collect();
        assert_eq!(RETRY_DELAYS.to_vec(), expected);

        let f = fixture();
        let stub = Stub::start(handler_status(500));
        let mut cfg = Cfg::new(&f, &stub.url, "tok-s23", "grep -q world notes.txt");
        cfg.attempts = Some(1);
        let (out, _) = run_hexa(&cfg);
        let reqs = stub.requests();
        assert_eq!(
            reqs.len(),
            6,
            "expected six attempts in all; stderr={}",
            out.stderr
        );
        for k in 0..5 {
            assert_gap(reqs[k + 1].at - reqs[k].at, expected[k]);
        }
        let v = result_of(&out);
        assert_eq!(v["ok"], serde_json::json!(false));
        assert_eq!(v["code"], serde_json::json!("model_error"));
        assert_eq!(out.code, Some(1));
    }

    /// S24: 401 and 402 are not retried
    #[test]
    fn s24_401_and_402_not_retried() {
        for (status, code) in [(401u16, "auth"), (402u16, "budget")] {
            let f = fixture();
            let stub = Stub::start(handler_status(status));
            let cfg = Cfg::new(&f, &stub.url, "tok-s24", "grep -q world notes.txt");
            let (out, _) = run_hexa(&cfg);
            assert_eq!(
                stub.requests().len(),
                1,
                "a {} must be sent exactly once; stderr={}",
                status,
                out.stderr
            );
            let v = result_of(&out);
            assert_eq!(v["ok"], serde_json::json!(false), "status {}", status);
            assert_eq!(v["code"], serde_json::json!(code), "status {}", status);
            assert_eq!(out.code, Some(1), "exit status for {}", status);
        }
    }

    /// S25: A managed do run leaves only the task's change and commit
    #[test]
    fn s25_managed_do_run_leaves_only_change_and_commit() {
        let f = fixture();
        let stub = Stub::start(handler_ok());
        let cfg = Cfg::new(&f, &stub.url, "tok-s25", "grep -q world notes.txt");
        let (out, _) = run_hexa(&cfg);
        let v = result_of(&out);
        assert_eq!(
            v["ok"],
            serde_json::json!(true),
            "result: {} stderr={}",
            v,
            out.stderr
        );
        assert_eq!(out.code, Some(0));

        let status = git(&f.repo, &["status", "--porcelain", "--untracked-files=all"]);
        assert!(status.trim().is_empty(), "git status not clean: {}", status);

        let head = git(&f.repo, &["rev-parse", "HEAD"]).trim().to_string();
        assert_ne!(head, f.initial, "no new commit");
        let parent = git(&f.repo, &["rev-parse", "HEAD~1"]).trim().to_string();
        assert_eq!(parent, f.initial, "exactly one new commit expected");
        let changed = git(&f.repo, &["diff", "--name-only", "HEAD~1", "HEAD"]);
        let changed: Vec<&str> = changed.lines().filter(|l| !l.is_empty()).collect();
        assert_eq!(changed, vec!["notes.txt"]);
        assert_eq!(v["commit"].as_str(), Some(head.as_str()));

        assert!(
            !f.repo.join(".hexa").exists(),
            ".hexa/ created in the working tree"
        );
        assert!(
            !f.repo.join(".hexa-autoruns").exists(),
            ".hexa-autoruns/ created in the working tree"
        );
        assert!(!f.home.join(".hexa").exists(), "state written under HOME");
        assert!(
            !files_under(&f.state).is_empty(),
            "nothing written under HEXA_STATE_DIR"
        );
    }

    /// S26: HEXA_HOME does not redirect managed state
    #[test]
    fn s26_hexa_home_does_not_redirect_managed_state() {
        let f = fixture();
        let elsewhere = tempfile::tempdir().unwrap();
        let stub = Stub::start(handler_ok());
        let mut cfg = Cfg::new(&f, &stub.url, "tok-s26", "grep -q world notes.txt");
        cfg.extra_env
            .push(("HEXA_HOME".into(), elsewhere.path().display().to_string()));
        let (out, _) = run_hexa(&cfg);
        let _ = result_of(&out);
        let written = files_under(elsewhere.path());
        assert!(
            written.is_empty(),
            "files written under HEXA_HOME: {:?}",
            written
        );
        assert!(
            !files_under(&f.state).is_empty(),
            "nothing written under HEXA_STATE_DIR; stderr={}",
            out.stderr
        );
    }

    /// S27: No self-written file lands outside the state dir
    #[test]
    fn s27_no_self_written_file_outside_state_dir() {
        let cases: Vec<(&str, Handler, &str)> = vec![
            ("pass", handler_ok(), "grep -q world notes.txt"),
            ("gate_failed", handler_ok(), "false"),
            ("auth", handler_status(401), "grep -q world notes.txt"),
        ];
        for (name, h, evidence) in cases {
            let f = fixture();
            let stub = Stub::start(h);
            let cfg = Cfg::new(&f, &stub.url, "tok-s27", evidence);
            let (out, _) = run_hexa(&cfg);
            let _ = result_of(&out);

            assert!(!f.repo.join(".hexa").exists(), "{}: .hexa/ in tree", name);
            assert!(
                !f.repo.join(".hexa-autoruns").exists(),
                "{}: .hexa-autoruns/ in tree",
                name
            );
            assert!(!f.home.join(".hexa").exists(), "{}: state under HOME", name);

            let status = git(&f.repo, &["status", "--porcelain", "--untracked-files=all"]);
            assert!(
                status.trim().is_empty(),
                "{}: working tree differs: {}",
                name,
                status
            );
            let head = git(&f.repo, &["rev-parse", "HEAD"]).trim().to_string();
            if head == f.initial {
                assert_eq!(
                    std::fs::read_to_string(f.repo.join("notes.txt")).unwrap(),
                    "hello\n",
                    "{}: notes.txt changed without a commit",
                    name
                );
            } else {
                let parent = git(&f.repo, &["rev-parse", "HEAD~1"]).trim().to_string();
                assert_eq!(parent, f.initial, "{}: more than one commit", name);
                let changed = git(&f.repo, &["diff", "--name-only", "HEAD~1", "HEAD"]);
                let changed: Vec<&str> = changed.lines().filter(|l| !l.is_empty()).collect();
                assert_eq!(
                    changed,
                    vec!["notes.txt"],
                    "{}: commit has other files",
                    name
                );
            }
            let tree: Vec<PathBuf> = files_under(&f.repo)
                .into_iter()
                .filter(|p| !p.starts_with(f.repo.join(".git")))
                .collect();
            assert_eq!(
                tree,
                vec![f.repo.join("notes.txt")],
                "{}: unexpected files in the working tree",
                name
            );
        }
    }

    /// S28: Evidence commands see a stripped environment
    #[test]
    fn s28_evidence_sees_stripped_environment() {
        let f = fixture();
        let stub = Stub::start(handler_ok());
        let token = format!("tok-s28-{}", uuid::Uuid::new_v4());
        let env_dump = f.dumps.join("env.txt");
        let fd_dump = f.dumps.join("fds.txt");
        let evidence = format!(
            "env > '{}'; ls -l /proc/$$/fd > '{}' 2>&1; grep -q world notes.txt",
            env_dump.display(),
            fd_dump.display()
        );
        let mut cfg = Cfg::new(&f, &stub.url, &token, &evidence);
        cfg.extra_env
            .push(("ANTHROPIC_API_KEY".into(), "sk-ant-should-not-leak".into()));
        cfg.extra_env
            .push(("ANTHROPIC_BASE_URL".into(), "http://127.0.0.1:1".into()));
        let (out, token_path) = run_hexa(&cfg);
        let env_text = std::fs::read_to_string(&env_dump);
        assert!(
            env_text.is_ok(),
            "evidence did not run; stdout={} stderr={}",
            out.stdout,
            out.stderr
        );
        let env_text = env_text.unwrap();
        let fd_text = std::fs::read_to_string(&fd_dump).expect("fd listing written");
        check_env_dump(&env_text, &token, "evidence");
        assert!(!env_text.contains("sk-ant-should-not-leak"));
        check_fd_dump(&fd_text, &token_path, &token, "evidence");
    }

    /// S29: hexa is not dumpable once it has read the token
    #[test]
    fn s29_hexa_not_dumpable_after_reading_token() {
        let f = fixture();
        let is_root = unsafe { libc::geteuid() } == 0;
        let stub = Stub::start(Arc::new(|_i, _r| {
            std::thread::sleep(Duration::from_secs(5));
            (401, err_body("authentication_error"))
        }));
        let mut cfg = Cfg::new(&f, &stub.url, "tok-s29", "grep -q world notes.txt");
        let expected_uid: u32 = if is_root {
            // As root, run hexa as nobody so the /proc ownership reflects its dumpable flag.
            let bin = f.scratch.join("hexa");
            std::fs::copy(env!("CARGO_BIN_EXE_hexa"), &bin).unwrap();
            for p in [&f.scratch, &f.repo, &f.state, &f.home] {
                let _ = Command::new("chmod").arg("-R").arg("a+rwX").arg(p).status();
            }
            for p in [&f.scratch, &f.repo, &f.state, &f.home] {
                let mut cur = p.parent();
                while let Some(d) = cur {
                    let _ = Command::new("chmod").arg("a+x").arg(d).status();
                    cur = d.parent();
                }
            }
            let _ = Command::new("chmod").arg("755").arg(&bin).status();
            cfg.binary = bin;
            cfg.as_nobody = true;
            65534
        } else {
            unsafe { libc::geteuid() }
        };
        let running = spawn_hexa(&cfg);
        let pid = running.child.id();
        let start = Instant::now();
        while stub.requests().is_empty() && start.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let called = !stub.requests().is_empty();
        let meta = std::fs::metadata(format!("/proc/{}/status", pid));
        let (out, _) = finish(running, Duration::from_secs(120));
        assert!(
            called,
            "hexa never made a model call; stderr={}",
            out.stderr
        );
        assert!(
            meta.is_ok(),
            "could not stat hexa's /proc entry; stderr={}",
            out.stderr
        );
        let meta = meta.unwrap();
        assert_ne!(
            meta.uid(),
            expected_uid,
            "hexa's /proc entry is owned by its own uid, so it is still dumpable"
        );
    }

    /// S30: No child process ever receives the token or proxy settings
    #[test]
    fn s30_no_child_receives_token_or_proxy_settings() {
        let f = fixture();
        let stub = Stub::start(handler_ok());
        let token = format!("tok-s30-{}", uuid::Uuid::new_v4());

        let real_git = String::from_utf8(
            Command::new("sh")
                .arg("-c")
                .arg("command -v git")
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_string();
        assert!(!real_git.is_empty(), "git not found");
        let wrap = f.scratch.join("bin");
        std::fs::create_dir_all(&wrap).unwrap();
        let script = format!(
        "#!/bin/sh\nn=\"$(date +%s%N)-$$\"\nenv > '{d}'/git-$n.env\nls -l /proc/$$/fd > '{d}'/git-$n.fds 2>&1\nexec '{g}' \"$@\"\n",
        d = f.dumps.display(),
        g = real_git
    );
        let git_wrapper = wrap.join("git");
        std::fs::write(&git_wrapper, script).unwrap();
        let _ = Command::new("chmod").arg("755").arg(&git_wrapper).status();

        let evidence = format!(
        "env > '{d}'/evidence.env; ls -l /proc/$$/fd > '{d}'/evidence.fds 2>&1; grep -q world notes.txt",
        d = f.dumps.display()
    );
        let mut cfg = Cfg::new(&f, &stub.url, &token, &evidence);
        cfg.path_prefix = Some(wrap);
        cfg.extra_env
            .push(("ANTHROPIC_API_KEY".into(), "sk-ant-should-not-leak".into()));
        cfg.extra_env
            .push(("ANTHROPIC_BASE_URL".into(), "http://127.0.0.1:1".into()));
        let (out, token_path) = run_hexa(&cfg);

        assert!(
            f.dumps.join("evidence.env").exists(),
            "evidence did not run; stdout={} stderr={}",
            out.stdout,
            out.stderr
        );
        let dumps = files_under(&f.dumps);
        assert!(!dumps.is_empty());
        for d in dumps {
            let text = std::fs::read_to_string(&d).unwrap_or_default();
            let what = d.file_name().unwrap().to_string_lossy().to_string();
            if what.ends_with(".env") {
                check_env_dump(&text, &token, &what);
                assert!(
                    !text.contains("sk-ant-should-not-leak"),
                    "{} saw the API key",
                    what
                );
            } else {
                check_fd_dump(&text, &token_path, &token, &what);
            }
        }
    }
}

mod part_4 {
    #![allow(dead_code, unused_imports, clippy::all)]

    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use serde_json::{json, Value};

    const MARKER: &str = "MANAGED_STUB_MARKER_DONE";
    const TOKEN: &str = "stub-secret-token-31337";

    fn now_f64() -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs_f64()
    }

    fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    // ---------------------------------------------------------------- stub server

    #[derive(Debug, Clone)]
    struct Req {
        path: String,
        at: f64,
        body: String,
    }

    type Responder = Arc<dyn Fn(&Req) -> (u16, String, Duration) + Send + Sync>;

    struct Stub {
        port: u16,
        reqs: Arc<Mutex<Vec<Req>>>,
    }

    impl Stub {
        fn url(&self) -> String {
            format!("http://127.0.0.1:{}", self.port)
        }
        fn requests(&self) -> Vec<Req> {
            self.reqs.lock().unwrap().clone()
        }
    }

    fn read_request(stream: &mut TcpStream) -> Option<(String, String)> {
        let mut reader = BufReader::new(stream.try_clone().ok()?);
        let mut first = String::new();
        reader.read_line(&mut first).ok()?;
        let path = first.split_whitespace().nth(1).unwrap_or("").to_string();
        let mut len = 0usize;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).ok()? == 0 {
                break;
            }
            let l = line.trim_end();
            if l.is_empty() {
                break;
            }
            if let Some((k, v)) = l.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut body = vec![0u8; len];
        reader.read_exact(&mut body).ok()?;
        Some((path, String::from_utf8_lossy(&body).to_string()))
    }

    fn start_stub(responder: Responder) -> Stub {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let reqs: Arc<Mutex<Vec<Req>>> = Arc::new(Mutex::new(Vec::new()));
        let reqs2 = reqs.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut stream) = conn else { continue };
                let at = now_f64();
                let reqs3 = reqs2.clone();
                let responder = responder.clone();
                std::thread::spawn(move || {
                    let Some((path, body)) = read_request(&mut stream) else {
                        return;
                    };
                    let req = Req { path, at, body };
                    reqs3.lock().unwrap().push(req.clone());
                    let (status, resp, delay) = responder(&req);
                    if !delay.is_zero() {
                        std::thread::sleep(delay);
                    }
                    let reason = match status {
                        200 => "OK",
                        401 => "Unauthorized",
                        402 => "Payment Required",
                        _ => "Status",
                    };
                    let out = format!(
                    "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status,
                    reason,
                    resp.len(),
                    resp
                );
                    let _ = stream.write_all(out.as_bytes());
                    let _ = stream.flush();
                });
            }
        });
        Stub { port, reqs }
    }

    fn model_reply(req: &Req, text: &str) -> String {
        if req.path.contains("chat/completions") {
            json!({
                "id": "chatcmpl-stub",
                "object": "chat.completion",
                "created": 0,
                "model": "stub-model",
                "choices": [{
                    "index": 0,
                    "message": {"role": "assistant", "content": text},
                    "finish_reason": "stop"
                }],
                "usage": {"prompt_tokens": 10, "completion_tokens": 10, "total_tokens": 20}
            })
            .to_string()
        } else {
            json!({
                "id": "msg_stub",
                "type": "message",
                "role": "assistant",
                "model": "stub-model",
                "content": [{"type": "text", "text": text}],
                "stop_reason": "end_turn",
                "stop_sequence": null,
                "usage": {"input_tokens": 10, "output_tokens": 10}
            })
            .to_string()
        }
    }

    fn success_text() -> String {
        format!("```\nhello\n{}\n```\n", MARKER)
    }

    fn ok_responder(delay: Duration) -> Responder {
        Arc::new(move |req: &Req| (200, model_reply(req, &success_text()), delay))
    }

    fn status_responder(status: u16) -> Responder {
        Arc::new(move |_req: &Req| {
            (
                status,
                json!({"type": "error", "error": {"type": "stub", "message": "stub refusal"}})
                    .to_string(),
                Duration::ZERO,
            )
        })
    }

    // ---------------------------------------------------------------- fixtures

    struct Fixture {
        _tmp: tempfile::TempDir,
        repo: PathBuf,
        home: PathBuf,
        state: PathBuf,
        scratch: PathBuf,
    }

    fn git(repo: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {:?} failed: {:?}", args, out);
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let home = tmp.path().join("home");
        let state = tmp.path().join("state");
        let scratch = tmp.path().join("scratch");
        for d in [&repo, &home, &state, &scratch] {
            std::fs::create_dir_all(d).unwrap();
        }
        git(&repo, &["init", "-q"]);
        git(&repo, &["config", "user.email", "test@example.invalid"]);
        git(&repo, &["config", "user.name", "Test"]);
        git(&repo, &["config", "commit.gpgsign", "false"]);
        std::fs::write(repo.join("note.txt"), "hello\n").unwrap();
        git(&repo, &["add", "note.txt"]);
        git(&repo, &["commit", "-q", "-m", "init"]);
        Fixture {
            _tmp: tmp,
            repo,
            home,
            state,
            scratch,
        }
    }

    fn tiers_json() -> String {
        let e = json!({"model": "stub-model", "api": "anthropic"});
        json!({"t1": e, "t2": e, "t2.5": e, "t3": e, "react": e}).to_string()
    }

    struct Outcome {
        status: Option<i32>,
        stdout: String,
        stderr: String,
        killed: bool,
    }

    fn token_pipe(token: &[u8]) -> i32 {
        let mut fds = [0i32; 2];
        let rc = unsafe { libc::pipe(fds.as_mut_ptr()) };
        assert_eq!(rc, 0, "pipe");
        let n = unsafe { libc::write(fds[1], token.as_ptr() as *const libc::c_void, token.len()) };
        assert_eq!(n as usize, token.len());
        unsafe { libc::close(fds[1]) };
        fds[0]
    }

    /// Run `hexa do run` in the fixture. `managed_env` = Some(extra env) runs managed with a token on fd 3.
    fn run_hexa(
        fx: &Fixture,
        managed_env: Option<Vec<(String, String)>>,
        plain_env: Vec<(String, String)>,
        args: &[&str],
        limit: Duration,
    ) -> Outcome {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_hexa"));
        cmd.env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("HOME", &fx.home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("NO_COLOR", "")
            .current_dir(&fx.repo)
            .arg("do")
            .arg("run")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in &plain_env {
            cmd.env(k, v);
        }
        let mut rd = -1;
        if let Some(menv) = managed_env {
            cmd.env("HEXA_MANAGED", "1")
                .env("HEXA_MANAGED_TOKEN_FD", "3")
                .env("HEXA_MANAGED_TIERS", tiers_json())
                .env("HEXA_STATE_DIR", &fx.state);
            for (k, v) in &menv {
                cmd.env(k, v);
            }
            rd = token_pipe(format!("{}\n", TOKEN).as_bytes());
            let fd = rd;
            unsafe {
                cmd.pre_exec(move || {
                    if fd != 3 {
                        if libc::dup2(fd, 3) < 0 {
                            return Err(std::io::Error::last_os_error());
                        }
                        libc::close(fd);
                    } else {
                        let flags = libc::fcntl(3, libc::F_GETFD);
                        libc::fcntl(3, libc::F_SETFD, flags & !libc::FD_CLOEXEC);
                    }
                    Ok(())
                });
            }
        }
        let mut child = cmd.spawn().expect("hexa spawns");
        if rd >= 0 {
            unsafe { libc::close(rd) };
        }
        let mut so = child.stdout.take().unwrap();
        let mut se = child.stderr.take().unwrap();
        let t_out = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = so.read_to_string(&mut s);
            s
        });
        let t_err = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = se.read_to_string(&mut s);
            s
        });
        let start = Instant::now();
        let mut killed = false;
        let status = loop {
            if let Some(st) = child.try_wait().unwrap() {
                break st;
            }
            if start.elapsed() > limit {
                killed = true;
                let _ = child.kill();
                break child.wait().unwrap();
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        Outcome {
            status: status.code(),
            stdout: t_out.join().unwrap(),
            stderr: t_err.join().unwrap(),
            killed,
        }
    }

    fn managed_env(stub: &Stub, extra: &[(&str, String)]) -> Vec<(String, String)> {
        let mut v = vec![("HEXA_MANAGED_URL".to_string(), stub.url())];
        for (k, val) in extra {
            v.push((k.to_string(), val.clone()));
        }
        v
    }

    fn base_args<'a>(evidence: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
        let mut a = vec![
            "make note.txt contain the marker",
            "--file",
            "note.txt",
            "--evidence",
            evidence,
            "--uncounted",
            "--json",
        ];
        a.extend_from_slice(extra);
        a
    }

    const CODES: [&str; 7] = [
        "gate_failed",
        "timeout",
        "budget",
        "auth",
        "model_error",
        "config",
        "internal",
    ];

    /// Parse stdout as exactly one JSON object and check §9's invariants. Returns it.
    fn check_result(o: &Outcome) -> serde_json::Map<String, Value> {
        assert!(!o.killed, "hexa was killed; stderr: {}", o.stderr);
        let trimmed = o.stdout.trim();
        let parsed: Result<Value, serde_json::Error> = serde_json::from_str(trimmed);
        assert!(
            parsed.is_ok(),
            "stdout is not exactly one JSON value ({:?}): {:?}\nstderr: {}",
            parsed.as_ref().err(),
            o.stdout,
            o.stderr
        );
        let v = parsed.unwrap();
        let obj = v.as_object().expect("result is a JSON object").clone();
        let mut keys: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
        keys.sort();
        assert_eq!(
            keys,
            vec!["attempts", "code", "commit", "message", "ok"],
            "result keys"
        );
        let ok = obj["ok"].as_bool().expect("ok is a bool");
        assert!(obj["attempts"].as_u64().is_some(), "attempts is a number");
        assert!(obj["message"].is_string(), "message is a string");
        assert!(
            obj["commit"].is_null() || obj["commit"].is_string(),
            "commit is a string or null"
        );
        if ok {
            assert!(obj["code"].is_null(), "code is null when ok");
            assert_eq!(o.status, Some(0), "exit 0 when ok");
        } else {
            let code = obj["code"].as_str().expect("code is a string when not ok");
            assert!(CODES.contains(&code), "unknown code {code}");
            if code == "config" {
                assert_eq!(o.status, Some(64), "exit 64 for config");
            } else {
                assert_eq!(o.status, Some(1), "exit 1 when not ok");
            }
        }
        obj
    }

    fn read_evidence_times(path: &Path) -> Vec<f64> {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.trim().parse::<f64>().ok())
            .collect()
    }

    // ---------------------------------------------------------------- tests

    /// S31: A passed deadline stops with timeout
    #[test]
    fn s31_passed_deadline_stops_with_timeout() {
        // Deadline already in the past.
        {
            let fx = fixture();
            let stub = start_stub(ok_responder(Duration::ZERO));
            let deadline = (now_secs() - 60).to_string();
            let env = managed_env(&stub, &[("HEXA_MANAGED_DEADLINE", deadline)]);
            let ev = format!("grep -q {} note.txt", MARKER);
            let o = run_hexa(
                &fx,
                Some(env),
                vec![],
                &base_args(&ev, &["--fast", "--attempts", "3"]),
                Duration::from_secs(60),
            );
            assert!(!o.killed, "must exit on its own; stderr: {}", o.stderr);
            let obj = check_result(&o);
            assert_eq!(obj["ok"], json!(false));
            assert_eq!(obj["code"], json!("timeout"));
            assert_eq!(o.status, Some(1));
        }
        // Deadline reached during the run: slow model, failing gate.
        {
            let fx = fixture();
            let stub = start_stub(ok_responder(Duration::from_millis(1500)));
            let deadline = (now_secs() + 4).to_string();
            let env = managed_env(&stub, &[("HEXA_MANAGED_DEADLINE", deadline)]);
            let o = run_hexa(
                &fx,
                Some(env),
                vec![],
                &base_args("sleep 1; exit 1", &["--max-steps", "200"]),
                Duration::from_secs(90),
            );
            assert!(!o.killed, "must exit on its own; stderr: {}", o.stderr);
            let obj = check_result(&o);
            assert_eq!(obj["ok"], json!(false));
            assert_eq!(obj["code"], json!("timeout"));
            assert_eq!(o.status, Some(1));
        }
    }

    /// S32: No model call or evidence after the deadline
    #[test]
    fn s32_no_model_call_or_evidence_after_passed_deadline() {
        let fx = fixture();
        let stub = start_stub(ok_responder(Duration::ZERO));
        let flag = fx.scratch.join("evidence_ran");
        let ev = format!("touch '{}'", flag.display());
        let deadline = (now_secs() - 60).to_string();
        let env = managed_env(&stub, &[("HEXA_MANAGED_DEADLINE", deadline)]);
        let o = run_hexa(
            &fx,
            Some(env),
            vec![],
            &base_args(&ev, &["--fast"]),
            Duration::from_secs(60),
        );
        assert!(!o.killed, "stderr: {}", o.stderr);
        let obj = check_result(&o);
        assert_eq!(obj["code"], json!("timeout"));
        assert_eq!(stub.requests().len(), 0, "the stub must see no requests");
        assert!(!flag.exists(), "no evidence command may run");
    }

    /// S33: Nothing starts after the deadline
    #[test]
    fn s33_nothing_starts_after_the_deadline() {
        let fx = fixture();
        let stub = start_stub(ok_responder(Duration::from_millis(700)));
        let log = fx.scratch.join("evidence_times");
        let ev = format!("date +%s.%N >> '{}'; sleep 0.5; exit 1", log.display());
        let d = now_secs() + 5;
        let env = managed_env(&stub, &[("HEXA_MANAGED_DEADLINE", d.to_string())]);
        let o = run_hexa(
            &fx,
            Some(env),
            vec![],
            &base_args(&ev, &["--max-steps", "500"]),
            Duration::from_secs(120),
        );
        assert!(!o.killed, "stderr: {}", o.stderr);
        check_result(&o);
        let d = d as f64;
        for r in stub.requests() {
            assert!(
                r.at < d,
                "a model request began at {} after deadline {}",
                r.at,
                d
            );
        }
        for t in read_evidence_times(&log) {
            assert!(
                t < d,
                "an evidence launch began at {} after deadline {}",
                t,
                d
            );
        }
    }

    /// S34: A success prints one result object and exits 0
    #[test]
    fn s34_success_prints_one_result_and_exits_zero() {
        let fx = fixture();
        let before = git(&fx.repo, &["rev-parse", "HEAD"]);
        let stub = start_stub(ok_responder(Duration::ZERO));
        let env = managed_env(&stub, &[]);
        let ev = format!("grep -q {} note.txt", MARKER);
        let o = run_hexa(
            &fx,
            Some(env),
            vec![],
            &base_args(&ev, &["--fast", "--attempts", "3"]),
            Duration::from_secs(120),
        );
        let obj = check_result(&o);
        assert_eq!(obj["ok"], json!(true), "stderr: {}", o.stderr);
        assert!(obj["code"].is_null());
        assert!(obj["attempts"].as_u64().unwrap() >= 1);
        assert!(obj["message"].is_string());
        let head = git(&fx.repo, &["rev-parse", "HEAD"]);
        assert_ne!(head, before, "a new commit was made");
        let commit = obj["commit"].as_str().expect("commit is a sha");
        assert!(
            head.starts_with(commit) || commit.starts_with(&head) || commit == head,
            "commit {commit} is HEAD {head}"
        );
        assert_eq!(o.status, Some(0));
    }

    /// S35: --json works outside managed mode
    #[test]
    fn s35_json_works_outside_managed_mode() {
        let fx = fixture();
        let stub = start_stub(ok_responder(Duration::ZERO));
        let url = stub.url();
        let plain = vec![
            ("ANTHROPIC_BASE_URL".to_string(), url.clone()),
            ("ANTHROPIC_API_KEY".to_string(), "stub-key".to_string()),
            ("OPENAI_BASE_URL".to_string(), format!("{}/v1", url)),
            ("OPENAI_API_KEY".to_string(), "stub-key".to_string()),
            ("HEXA_INFERENCE_URL".to_string(), url.clone()),
            ("HEXA_HOME".to_string(), fx.state.display().to_string()),
        ];
        let ev = format!("grep -q {} note.txt", MARKER);
        let o = run_hexa(
            &fx,
            None,
            plain,
            &base_args(&ev, &["--fast", "--attempts", "1", "--model", "stub-model"]),
            Duration::from_secs(120),
        );
        assert!(!o.stdout.contains('\u{1b}'), "no coloured lines on stdout");
        check_result(&o);
    }

    /// S36: A failure gives no commit and no stray stdout
    #[test]
    fn s36_failure_gives_no_commit_and_no_stray_stdout() {
        let fx = fixture();
        let before = git(&fx.repo, &["rev-parse", "HEAD"]);
        let stub = start_stub(ok_responder(Duration::ZERO));
        let env = managed_env(&stub, &[]);
        let o = run_hexa(
            &fx,
            Some(env),
            vec![],
            &base_args("exit 1", &["--fast", "--attempts", "2"]),
            Duration::from_secs(120),
        );
        let obj = check_result(&o);
        assert_eq!(obj["ok"], json!(false));
        assert!(obj["commit"].is_null());
        assert_eq!(obj["code"], json!("gate_failed"), "stderr: {}", o.stderr);
        assert_eq!(o.status, Some(1));
        assert_eq!(git(&fx.repo, &["rev-parse", "HEAD"]), before, "no commit");
    }

    /// S37: Result shape and exit status agree for every outcome
    #[test]
    fn s37_result_shape_and_exit_status_agree_for_every_outcome() {
        let ev_pass = format!("grep -q {} note.txt", MARKER);

        // success
        {
            let fx = fixture();
            let stub = start_stub(ok_responder(Duration::ZERO));
            let o = run_hexa(
                &fx,
                Some(managed_env(&stub, &[])),
                vec![],
                &base_args(&ev_pass, &["--fast", "--attempts", "3"]),
                Duration::from_secs(120),
            );
            check_result(&o);
        }
        // gate failed
        {
            let fx = fixture();
            let stub = start_stub(ok_responder(Duration::ZERO));
            let o = run_hexa(
                &fx,
                Some(managed_env(&stub, &[])),
                vec![],
                &base_args("exit 1", &["--fast", "--attempts", "1"]),
                Duration::from_secs(120),
            );
            let obj = check_result(&o);
            assert_eq!(obj["ok"], json!(false));
        }
        // auth (401) and budget (402)
        for (status, code) in [(401u16, "auth"), (402u16, "budget")] {
            let fx = fixture();
            let stub = start_stub(status_responder(status));
            let o = run_hexa(
                &fx,
                Some(managed_env(&stub, &[])),
                vec![],
                &base_args(&ev_pass, &["--fast", "--attempts", "3"]),
                Duration::from_secs(120),
            );
            let obj = check_result(&o);
            assert_eq!(obj["code"], json!(code), "stderr: {}", o.stderr);
        }
        // timeout
        {
            let fx = fixture();
            let stub = start_stub(ok_responder(Duration::ZERO));
            let deadline = (now_secs() - 60).to_string();
            let o = run_hexa(
                &fx,
                Some(managed_env(&stub, &[("HEXA_MANAGED_DEADLINE", deadline)])),
                vec![],
                &base_args(&ev_pass, &["--fast"]),
                Duration::from_secs(60),
            );
            let obj = check_result(&o);
            assert_eq!(obj["code"], json!("timeout"));
        }
        // config: managed mode without a URL
        {
            let fx = fixture();
            let o = run_hexa(
                &fx,
                Some(vec![]),
                vec![],
                &base_args(&ev_pass, &["--fast"]),
                Duration::from_secs(60),
            );
            let obj = check_result(&o);
            assert_eq!(obj["code"], json!("config"));
            assert_eq!(o.status, Some(64));
        }
    }
}
