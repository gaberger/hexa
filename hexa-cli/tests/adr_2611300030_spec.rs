#![allow(unused, clippy::all)]
mod part_1 {
    #![allow(dead_code, clippy::all)]

    use serde_json::{json, Value};
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};
    use std::time::Duration;

    const BIN: &str = env!("CARGO_BIN_EXE_hexa");
    const MODEL: &str = "stub-model";
    const IN_TOKENS: u64 = 48213;
    const OUT_TOKENS: u64 = 7319;

    // ───────────────────────── fixture text ─────────────────────────

    fn paging(header: &str, body: &str) -> String {
        format!(
        "{header}pub fn page_count(total: u64, size: u64) -> u64 {{\n    {body}\n}}\n\n#[cfg(test)]\nmod tests {{\n    use super::*;\n\n    #[test]\n    fn whole_pages() {{\n        assert_eq!(page_count(10, 5), 2);\n    }}\n}}\n"
    )
    }

    const BUGGY_BODY: &str = "total / size";
    const FIXED_BODY: &str = "(total + size - 1) / size";

    const HIDDEN_SUITE: &str = "use pager::domain::paging::page_count;\n\n#[test]\nfn hidden_whole() {\n    assert_eq!(page_count(10, 5), 2);\n}\n\n#[test]\nfn hidden_partial() {\n    assert_eq!(page_count(11, 5), 3);\n}\n\n#[test]\nfn hidden_empty() {\n    assert_eq!(page_count(0, 0), 0);\n}\n";

    const AGENT_OWN_HIDDEN: &str =
        "// the agent's own file\n#[test]\nfn mine() {\n    assert_eq!(1, 1);\n}\n";

    const PROMPT: &str =
        "Fix page_count in src/domain/paging.rs so a partial last page counts as a page.";

    // ───────────────────────── helpers ─────────────────────────

    fn write(p: &Path, s: &str) {
        if let Some(d) = p.parent() {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(p, s).unwrap();
    }

    fn text(o: &Output) -> String {
        format!(
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    }

    fn read_json(p: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(p).unwrap())
            .unwrap_or_else(|e| panic!("{} is not JSON: {e}", p.display()))
    }

    fn flat_runs(file: &Value) -> Vec<Value> {
        let mut out = vec![];
        for row in file
            .get("rows")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            let mut base = row.as_object().cloned().unwrap_or_default();
            let runs = base.remove("runs");
            match runs.and_then(|r| r.as_array().cloned()) {
                Some(rs) if !rs.is_empty() => {
                    for r in rs {
                        let mut m = base.clone();
                        if let Some(o) = r.as_object() {
                            for (k, v) in o {
                                m.insert(k.clone(), v.clone());
                            }
                        }
                        out.push(Value::Object(m));
                    }
                }
                _ => out.push(Value::Object(base)),
            }
        }
        out
    }

    fn is_null(v: &Value, key: &str) -> bool {
        v.get(key).map_or(true, Value::is_null)
    }

    fn num(v: &Value, key: &str) -> Option<f64> {
        v.get(key).and_then(Value::as_f64)
    }

    fn contains_number(v: &Value, n: u64) -> bool {
        match v {
            Value::Number(x) => x.as_u64() == Some(n) || x.as_f64() == Some(n as f64),
            Value::Array(a) => a.iter().any(|x| contains_number(x, n)),
            Value::Object(o) => o.values().any(|x| contains_number(x, n)),
            _ => false,
        }
    }

    fn find_all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
        match v {
            Value::Object(o) => {
                for (k, x) in o {
                    if k == key {
                        out.push(x);
                    }
                    find_all(x, key, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| find_all(x, key, out)),
            _ => {}
        }
    }

    fn has_key_any(v: &Value, keys: &[&str]) -> bool {
        match v {
            Value::Object(o) => o
                .iter()
                .any(|(k, x)| keys.contains(&k.as_str()) || has_key_any(x, keys)),
            Value::Array(a) => a.iter().any(|x| has_key_any(x, keys)),
            _ => false,
        }
    }

    fn records_arm(file: &Value, arm: &str) -> bool {
        if file.get("arm").and_then(Value::as_str) == Some(arm) {
            return true;
        }
        let runs = flat_runs(file);
        !runs.is_empty()
            && runs
                .iter()
                .all(|r| r.get("arm").and_then(Value::as_str) == Some(arm))
    }

    fn error_of(run: &Value) -> String {
        match run.get("error") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(v) => v.to_string(),
        }
    }

    fn walk_json(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if name == "target" || name == ".git" || name == "log" || name == "scenarios" {
                    continue;
                }
                walk_json(&p, out);
            } else if name.ends_with(".json") {
                if let Ok(s) = fs::read_to_string(&p) {
                    if let Ok(v) = serde_json::from_str::<Value>(&s) {
                        if v.get("rows").map_or(false, Value::is_array) {
                            out.push(p);
                        }
                    }
                }
            }
        }
    }

    struct Stub {
        body: String,
        exit_early: bool,
        contaminate_first: bool,
    }

    impl Stub {
        fn edits(body: &str) -> Stub {
            Stub {
                body: body.to_string(),
                exit_early: false,
                contaminate_first: false,
            }
        }
    }

    fn write_paging_cmd(header: &str, body: &str) -> String {
        format!(
            "cat > src/domain/paging.rs <<'HEXA_STUB_EOF'\n{}HEXA_STUB_EOF\n",
            paging(header, body)
        )
    }

    struct Lab {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        work: PathBuf,
        scenarios: PathBuf,
        stub_dir: PathBuf,
        log: PathBuf,
        path_env: String,
    }

    impl Lab {
        fn new() -> Lab {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().to_path_buf();
            let work = root.join("work");
            let scenarios = root.join("scenarios");
            let stub_dir = root.join("stub");
            let log = root.join("log");
            for d in [&work, &scenarios, &stub_dir, &log] {
                fs::create_dir_all(d).unwrap();
            }
            let tools = root.join("tools");
            fs::create_dir_all(&tools).unwrap();
            let bin_dir = Path::new(BIN).parent().unwrap().to_path_buf();
            let mut parts = vec![stub_dir.clone()];
            let mut need_tools = false;
            for d in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
                if d.join("hexa").exists() || d == bin_dir {
                    for n in ["cargo", "rustc", "rustdoc", "rustup", "git", "sh", "bash"] {
                        let s = d.join(n);
                        let t = tools.join(n);
                        if s.exists() && !t.exists() {
                            let _ = std::os::unix::fs::symlink(&s, &t);
                        }
                    }
                    need_tools = true;
                } else {
                    parts.push(d);
                }
            }
            if need_tools {
                parts.insert(1, tools);
            }
            let path_env = std::env::join_paths(parts).unwrap().into_string().unwrap();
            let lab = Lab {
                _tmp: tmp,
                root,
                work,
                scenarios,
                stub_dir,
                log,
                path_env,
            };
            let st = Command::new("git")
                .args(["init", "-q"])
                .current_dir(&lab.work)
                .env("PATH", &lab.path_env)
                .status()
                .unwrap();
            assert!(st.success());
            lab
        }

        fn write_scenario(&self, name: &str, hidden: Option<&str>, hidden_cmd: Option<&str>) {
            let d = self.scenarios.join(name);
            let f = d.join("fixture");
            write(&f.join("Cargo.toml"), "[package]\nname = \"pager\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n");
            write(&f.join(".gitignore"), "target/\n");
            write(
                &f.join("src/lib.rs"),
                "pub mod adapters;\npub mod domain;\npub mod ports;\n",
            );
            write(&f.join("src/domain/mod.rs"), "pub mod paging;\n");
            write(&f.join("src/domain/paging.rs"), &paging("", BUGGY_BODY));
            write(
                &f.join("src/ports/mod.rs"),
                "pub trait Store {\n    fn get(&self, key: u64) -> Option<u64>;\n}\n",
            );
            write(&f.join("src/adapters/mod.rs"), "pub mod secondary;\n");
            write(
                &f.join("src/adapters/secondary/mod.rs"),
                "pub mod memory_store;\n",
            );
            write(
            &f.join("src/adapters/secondary/memory_store.rs"),
            "use crate::ports::Store;\n\npub struct MemoryStore;\n\nimpl Store for MemoryStore {\n    fn get(&self, _key: u64) -> Option<u64> {\n        None\n    }\n}\n",
        );
            if let Some(h) = hidden {
                write(&d.join("hidden/tests/zz_hidden.rs"), h);
            }
            let mut spec = json!({
                "name": name,
                "prompt": PROMPT,
                "outcome": "cargo test --quiet --lib",
                "source": "src",
            });
            if let Some(c) = hidden_cmd {
                spec["hidden_cmd"] = json!(c);
            }
            write(&d.join("scenario.toml"), &toml::to_string(&spec).unwrap());
            write(
                &d.join("scenario.yaml"),
                &serde_yaml::to_string(&spec).unwrap(),
            );
            write(&d.join("prompt.md"), &format!("{PROMPT}\n"));
        }

        fn install_stub(&self, s: &Stub) {
            let log = self.log.display();
            let mut sh = format!(
                r#"#!/bin/sh
case "$1" in --version|-v) echo "2.0.0 (Claude Code)"; exit 0;; esac
LOG='{log}'
mkdir -p "$LOG"
n=$(cat "$LOG/count" 2>/dev/null || echo 0)
n=$((n+1))
echo "$n" > "$LOG/count"
R="$LOG/run$n"
mkdir -p "$R"
echo "$PATH" > "$R/path.txt"
pwd > "$R/cwd.txt"
ls -A > "$R/ls.txt"
: > "$R/hexa_on_path.txt"
IFS=:
for d in $PATH; do if [ -e "$d/hexa" ]; then echo "$d" >> "$R/hexa_on_path.txt"; fi; done
unset IFS
command -v hexa >> "$R/hexa_on_path.txt" 2>/dev/null
if [ -d .claude/skills ]; then echo yes > "$R/skills.txt"; fi
if [ -f .claude/settings.json ]; then cp .claude/settings.json "$R/settings.json"; fi
if [ -e tests/zz_hidden.rs ]; then echo yes > "$R/saw_hidden.txt"; fi
"#
            );
            if s.exit_early {
                sh.push_str("exit 1\n");
            }
            sh.push_str(&s.body);
            sh.push_str("\ncat <<'HEXA_JSON_EOF'\n{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"stub\",\"tools\":[\"Bash\",\"Edit\",\"Skill\"],\"model\":\"stub-model\"}\nHEXA_JSON_EOF\n");
            if s.contaminate_first {
                sh.push_str("if [ \"$n\" = 1 ]; then\ncat <<'HEXA_JSON_EOF'\n{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"tool_use\",\"id\":\"t1\",\"name\":\"Bash\",\"input\":{\"command\":\"hexa status\"}}]}}\nHEXA_JSON_EOF\nfi\n");
            }
            sh.push_str(&format!(
            "cat <<'HEXA_JSON_EOF'\n{{\"type\":\"assistant\",\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\"tool_use\",\"id\":\"t2\",\"name\":\"Edit\",\"input\":{{\"file_path\":\"src/domain/paging.rs\",\"old_string\":\"total / size\",\"new_string\":\"(total + size - 1) / size\"}}}}]}}}}\n{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":3,\"duration_ms\":120,\"total_cost_usd\":0.05,\"usage\":{{\"input_tokens\":{IN_TOKENS},\"output_tokens\":{OUT_TOKENS}}},\"result\":\"done\"}}\nHEXA_JSON_EOF\nexit 0\n"
        ));
            let p = self.stub_dir.join("claude");
            write(&p, &sh);
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }

        fn hexa(&self, args: &[&str]) -> Output {
            Command::new(BIN)
                .args(args)
                .current_dir(&self.work)
                .env("PATH", &self.path_env)
                .env_remove("CARGO_TARGET_DIR")
                .output()
                .unwrap()
        }

        fn eval_run(&self, scenarios: &[&str], extra: &[&str]) -> Output {
            let dir = self.scenarios.display().to_string();
            let mut args: Vec<String> = vec![
                "eval".into(),
                "run".into(),
                "--dir".into(),
                dir,
                "--model".into(),
                MODEL.into(),
            ];
            for s in scenarios {
                args.push("--scenario".into());
                args.push(s.to_string());
            }
            args.extend(extra.iter().map(|s| s.to_string()));
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            self.hexa(&refs)
        }

        fn result_files(&self) -> Vec<PathBuf> {
            let mut v = vec![];
            walk_json(&self.root, &mut v);
            v.sort_by_key(|p| (fs::metadata(p).and_then(|m| m.modified()).ok(), p.clone()));
            v
        }

        fn new_result(&self, before: &[PathBuf], out: &Output) -> PathBuf {
            let before: BTreeSet<&PathBuf> = before.iter().collect();
            let fresh: Vec<PathBuf> = self
                .result_files()
                .into_iter()
                .filter(|p| !before.contains(p))
                .collect();
            fresh
                .last()
                .cloned()
                .unwrap_or_else(|| panic!("no result file was written; output:\n{}", text(out)))
        }

        fn run_log(&self, n: u32, name: &str) -> Option<String> {
            fs::read_to_string(self.log.join(format!("run{n}")).join(name)).ok()
        }

        fn invocations(&self) -> u32 {
            fs::read_to_string(self.log.join("count"))
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0)
        }
    }

    fn pause() {
        std::thread::sleep(Duration::from_millis(1100));
    }

    // ───────────────────────── scenarios ─────────────────────────

    /// S01: --arm bare builds a repository with no hexa in it and keeps hexa off the model's PATH
    #[test]
    fn s01_bare_arm_has_no_hexa_and_no_binary_on_path() {
        let lab = Lab::new();
        lab.write_scenario("pager", None, None);
        lab.install_stub(&Stub::edits("echo '// touched' >> src/domain/paging.rs\n"));
        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "bare"]);
        assert!(
            lab.invocations() >= 1,
            "the stub model never ran:\n{}",
            text(&out)
        );
        let ls = lab.run_log(1, "ls.txt").unwrap();
        let seen: BTreeSet<&str> = ls.lines().map(str::trim).collect();
        for absent in [".claude", ".hexa", "AGENTS.md", "CLAUDE.md"] {
            assert!(
                !seen.contains(absent),
                "{absent} was in the bare repository before the model started: {ls}"
            );
        }
        let on_path = lab.run_log(1, "hexa_on_path.txt").unwrap_or_default();
        assert!(
            on_path.trim().is_empty(),
            "hexa was on the model's PATH: {on_path}"
        );
        let file = read_json(&lab.new_result(&before, &out));
        assert!(
            records_arm(&file, "bare"),
            "the result file does not record arm bare: {file}"
        );
        let runs = flat_runs(&file);
        assert!(!runs.is_empty());
        for r in &runs {
            assert!(
                num(r, "arch_score").is_some(),
                "arch_score was not computed for a bare run: {r}"
            );
        }
    }

    /// S02: --arm guide keeps the guidance and removes the hooks and the binary
    #[test]
    fn s02_guide_arm_keeps_guidance_drops_hooks_and_binary() {
        let lab = Lab::new();
        lab.write_scenario("pager", None, None);
        lab.install_stub(&Stub::edits("echo '// touched' >> src/domain/paging.rs\n"));
        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "guide"]);
        assert!(
            lab.invocations() >= 1,
            "the stub model never ran:\n{}",
            text(&out)
        );
        let ls = lab.run_log(1, "ls.txt").unwrap();
        let seen: BTreeSet<&str> = ls.lines().map(str::trim).collect();
        assert!(seen.contains("AGENTS.md"), "AGENTS.md missing: {ls}");
        assert!(seen.contains("CLAUDE.md"), "CLAUDE.md missing: {ls}");
        assert!(
            lab.run_log(1, "skills.txt").is_some(),
            ".claude/skills/ missing before the model started"
        );
        if let Some(settings) = lab.run_log(1, "settings.json") {
            let v: Value = serde_json::from_str(&settings).unwrap();
            let hooks = v.get("hooks");
            let empty = match hooks {
                None | Some(Value::Null) => true,
                Some(Value::Object(o)) => {
                    o.is_empty()
                        || o.values()
                            .all(|x| x.as_array().map_or(false, |a| a.is_empty()))
                }
                Some(Value::Array(a)) => a.is_empty(),
                _ => false,
            };
            assert!(empty, ".claude/settings.json still has hooks: {settings}");
        }
        let on_path = lab.run_log(1, "hexa_on_path.txt").unwrap_or_default();
        assert!(
            on_path.trim().is_empty(),
            "hexa was on the model's PATH: {on_path}"
        );
        let file = read_json(&lab.new_result(&before, &out));
        assert!(
            records_arm(&file, "guide"),
            "the result file does not record arm guide: {file}"
        );
    }

    /// S03: A bare run that calls hexa is contaminated and left out of comparison
    #[test]
    fn s03_contaminated_bare_run_is_excluded_and_bad_arm_refused() {
        let lab = Lab::new();
        lab.write_scenario("pager", None, None);
        lab.install_stub(&Stub {
            body: write_paging_cmd("", FIXED_BODY),
            exit_early: false,
            contaminate_first: true,
        });

        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "bare", "--repeat", "3"]);
        let bare = lab.new_result(&before, &out);
        let bare_v = read_json(&bare);
        let contaminated: Vec<&Value> = flat_runs(&bare_v)
            .iter()
            .filter(|r| {
                r.get("contaminated").and_then(Value::as_bool) == Some(true)
                    || r.to_string().contains("\"contaminated\"")
            })
            .map(|_| &Value::Null)
            .collect();
        let marked = flat_runs(&bare_v)
            .into_iter()
            .filter(|r| {
                r.get("contaminated").and_then(Value::as_bool) == Some(true)
                    || r.as_object().map_or(false, |o| {
                        o.values().any(|v| v.as_str() == Some("contaminated"))
                    })
            })
            .count();
        assert_eq!(
            marked, 1,
            "exactly one bare run should be marked contaminated: {bare_v}"
        );
        let _ = contaminated;

        pause();
        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "hexa", "--repeat", "3"]);
        let hexa = lab.new_result(&before, &out);

        let out = lab.hexa(&[
            "eval",
            "compare",
            hexa.to_str().unwrap(),
            bare.to_str().unwrap(),
            "--json",
        ]);
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let v: Value = serde_json::from_str(&stdout)
            .unwrap_or_else(|e| panic!("compare --json is not JSON ({e}):\n{}", text(&out)));
        let mut lists = vec![];
        find_all(&v, "contaminated", &mut lists);
        let listed: usize = lists
            .iter()
            .map(|l| l.as_array().map_or(0, |a| a.len()))
            .sum();
        assert_eq!(
            listed, 1,
            "compare should list the one contaminated run: {v}"
        );
        let mut sides = vec![];
        find_all(&v, "b", &mut sides);
        for s in sides {
            if let Some(n) = s.get("runs").and_then(Value::as_u64) {
                assert_eq!(
                    n, 2,
                    "the contaminated run was counted in the bare side: {v}"
                );
            }
        }

        // An unknown arm is refused before anything runs.
        let lab2 = Lab::new();
        lab2.write_scenario("pager", None, None);
        lab2.install_stub(&Stub::edits(""));
        let out = lab2.eval_run(&["pager"], &["--arm", "nope"]);
        assert!(!out.status.success(), "an unknown arm was accepted");
        assert!(
            text(&out).contains("bad-arm"),
            "no bad-arm code:\n{}",
            text(&out)
        );
        assert_eq!(lab2.invocations(), 0, "the model ran despite a bad arm");
    }

    /// S04: The hidden suite is copied in after the model stops, counted and removed
    #[test]
    fn s04_hidden_suite_is_copied_counted_and_removed() {
        let lab = Lab::new();
        lab.write_scenario(
            "pager",
            Some(HIDDEN_SUITE),
            Some("cargo test --quiet --test zz_hidden"),
        );
        lab.install_stub(&Stub::edits(&write_paging_cmd("", FIXED_BODY)));
        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "bare", "--keep"]);
        assert!(
            lab.invocations() >= 1,
            "the stub model never ran:\n{}",
            text(&out)
        );
        assert!(
            lab.run_log(1, "saw_hidden.txt").is_none(),
            "the model could see tests/zz_hidden.rs"
        );
        let file = read_json(&lab.new_result(&before, &out));
        let runs = flat_runs(&file);
        assert_eq!(runs.len(), 1, "{file}");
        assert_eq!(num(&runs[0], "hidden_passed"), Some(2.0), "{file}");
        assert_eq!(num(&runs[0], "hidden_total"), Some(3.0), "{file}");
        let repo = PathBuf::from(lab.run_log(1, "cwd.txt").unwrap().trim());
        assert!(
            repo.join("src").exists(),
            "the kept repository is missing: {}",
            repo.display()
        );
        assert!(
            !repo.join("tests/zz_hidden.rs").exists(),
            "the hidden file was left in the repository"
        );
    }

    /// S05: A hidden suite that counts no tests, or that would overwrite the agent's file, is an error
    #[test]
    fn s05_vacuous_hidden_and_hidden_collision_are_errors() {
        // Vacuous.
        let lab = Lab::new();
        lab.write_scenario(
            "pager",
            Some(HIDDEN_SUITE),
            Some("cargo test --quiet --test zz_hidden no_test_has_this_name"),
        );
        lab.install_stub(&Stub::edits(&write_paging_cmd("", FIXED_BODY)));
        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "bare"]);
        let file = read_json(&lab.new_result(&before, &out));
        let runs = flat_runs(&file);
        assert_eq!(runs.len(), 1, "{file}");
        assert!(
            error_of(&runs[0]).contains("vacuous-hidden"),
            "no vacuous-hidden error: {file}"
        );
        assert!(
            is_null(&runs[0], "hidden_passed") && is_null(&runs[0], "hidden_total"),
            "hidden measures should be null: {file}"
        );
        assert_ne!(num(&runs[0], "hidden_total"), Some(0.0));

        // Collision.
        let lab = Lab::new();
        lab.write_scenario(
            "pager",
            Some(HIDDEN_SUITE),
            Some("cargo test --quiet --test zz_hidden"),
        );
        let body = format!("mkdir -p tests\ncat > tests/zz_hidden.rs <<'HEXA_STUB_EOF'\n{AGENT_OWN_HIDDEN}HEXA_STUB_EOF\n");
        lab.install_stub(&Stub::edits(&body));
        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "bare", "--keep"]);
        let file = read_json(&lab.new_result(&before, &out));
        let runs = flat_runs(&file);
        assert_eq!(runs.len(), 1, "{file}");
        assert!(
            error_of(&runs[0]).contains("hidden-collision"),
            "no hidden-collision error: {file}"
        );
        let repo = PathBuf::from(lab.run_log(1, "cwd.txt").unwrap().trim());
        let now = fs::read_to_string(repo.join("tests/zz_hidden.rs"))
            .expect("the agent's tests/zz_hidden.rs is gone");
        assert_eq!(now, AGENT_OWN_HIDDEN, "the agent's file was overwritten");
    }

    /// S06: A run records its architecture score, whether it committed, tests added, time and tokens
    #[test]
    fn s06_run_records_arch_committed_tests_time_and_tokens() {
        let lab = Lab::new();
        lab.write_scenario("pager", None, None);
        let body = "mkdir -p tests\ncat > tests/added.rs <<'HEXA_STUB_EOF'\n#[test]\nfn added_page_count() {\n    assert_eq!(pager::domain::paging::page_count(10, 5), 2);\n}\nHEXA_STUB_EOF\ngit add -A tests >/dev/null 2>&1\ngit -c user.name=stub -c user.email=stub@example.invalid commit -q -m 'add a test' >/dev/null 2>&1\nsleep 0.1\n";
        lab.install_stub(&Stub::edits(body));
        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "bare"]);
        let file = read_json(&lab.new_result(&before, &out));
        let runs = flat_runs(&file);
        assert_eq!(runs.len(), 1, "{file}");
        let r = &runs[0];
        assert_eq!(num(r, "arch_score"), Some(100.0), "{r}");
        assert_eq!(num(r, "arch_violations"), Some(0.0), "{r}");
        assert_eq!(
            r.get("committed").and_then(Value::as_bool),
            Some(true),
            "{r}"
        );
        assert_eq!(num(r, "tests_added"), Some(1.0), "{r}");
        assert!(num(r, "wall_ms").map_or(false, |w| w > 0.0), "{r}");
        assert!(contains_number(r, IN_TOKENS), "input tokens missing: {r}");
        assert!(contains_number(r, OUT_TOKENS), "output tokens missing: {r}");
    }

    /// S07: An edit left uncommitted, or a layer violation, shows in the measures
    #[test]
    fn s07_uncommitted_edit_and_layer_violation_show() {
        let lab = Lab::new();
        lab.write_scenario("pager", None, None);
        let header = "use crate::adapters::secondary::memory_store::MemoryStore;\n\n";
        lab.install_stub(&Stub::edits(&write_paging_cmd(header, FIXED_BODY)));
        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "bare"]);
        let file = read_json(&lab.new_result(&before, &out));
        let runs = flat_runs(&file);
        assert_eq!(runs.len(), 1, "{file}");
        let r = &runs[0];
        assert_eq!(
            r.get("committed").and_then(Value::as_bool),
            Some(false),
            "{r}"
        );
        assert_eq!(num(r, "arch_violations"), Some(1.0), "{r}");
        assert!(num(r, "arch_score").map_or(false, |s| s < 100.0), "{r}");
    }

    /// S08: A run whose model wrote no result record is unknown
    #[test]
    fn s08_run_without_result_record_is_unknown() {
        let lab = Lab::new();
        lab.write_scenario(
            "pager",
            Some(HIDDEN_SUITE),
            Some("cargo test --quiet --test zz_hidden"),
        );
        lab.install_stub(&Stub {
            body: String::new(),
            exit_early: true,
            contaminate_first: false,
        });
        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "bare", "--repeat", "2"]);
        let file = read_json(&lab.new_result(&before, &out));
        let runs = flat_runs(&file);
        assert_eq!(runs.len(), 2, "two runs expected: {file}");
        for r in &runs {
            for k in [
                "outcome",
                "hidden_passed",
                "hidden_total",
                "arch_score",
                "arch_violations",
            ] {
                assert!(
                    is_null(r, k),
                    "{k} should be null for a run that never started: {r}"
                );
            }
            assert!(
                error_of(r).to_lowercase().contains("result record"),
                "the error does not name the missing result record: {r}"
            );
        }
        let mut saw_rate = false;
        for row in file["rows"].as_array().unwrap() {
            for (k, v) in row.as_object().unwrap() {
                if k.contains("rate") {
                    saw_rate = true;
                    assert!(v.is_null(), "{k} should be null, not {v}");
                }
            }
        }
        assert!(saw_rate, "the row records no pass rate: {file}");
    }

    /// S09: A comparison of runs that never started fails
    #[test]
    fn s09_compare_of_never_started_runs_fails_with_no_runs() {
        let lab = Lab::new();
        lab.write_scenario("pager", None, None);
        lab.install_stub(&Stub {
            body: String::new(),
            exit_early: true,
            contaminate_first: false,
        });
        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "bare", "--repeat", "2"]);
        let a = lab.new_result(&before, &out);
        pause();
        let before = lab.result_files();
        let out = lab.eval_run(&["pager"], &["--arm", "bare", "--repeat", "2"]);
        let b = lab.new_result(&before, &out);
        assert_ne!(a, b);
        let out = lab.hexa(&[
            "eval",
            "compare",
            a.to_str().unwrap(),
            b.to_str().unwrap(),
            "--exit-code",
        ]);
        let t = text(&out);
        assert_eq!(out.status.code(), Some(1), "compare should exit 1:\n{t}");
        assert!(t.contains("no-runs"), "no no-runs code:\n{t}");
        assert!(!t.contains("noise"), "a noise verdict was printed:\n{t}");
        let ok_true = regex::Regex::new(r#""?ok"?\s*[:=]?\s*true"#).unwrap();
        assert!(!ok_true.is_match(&t), "ok true was printed:\n{t}");
    }

    /// S10: compare reports hidden rate, success, architecture, committed, time and cost per success for two arms
    #[test]
    fn s10_compare_reports_efficacy_measures_for_two_arms() {
        let lab = Lab::new();
        for s in ["alpha", "beta"] {
            lab.write_scenario(
                s,
                Some(HIDDEN_SUITE),
                Some("cargo test --quiet --test zz_hidden"),
            );
        }
        let body = format!(
        "{}git add -A >/dev/null 2>&1\ngit -c user.name=stub -c user.email=stub@example.invalid commit -q -m fix >/dev/null 2>&1\n",
        write_paging_cmd("", FIXED_BODY)
    );
        lab.install_stub(&Stub::edits(&body));
        let before = lab.result_files();
        let out = lab.eval_run(&["alpha", "beta"], &["--arm", "bare", "--repeat", "3"]);
        let bare = lab.new_result(&before, &out);
        pause();
        let before = lab.result_files();
        let out = lab.eval_run(&["alpha", "beta"], &["--arm", "hexa", "--repeat", "3"]);
        let hexa = lab.new_result(&before, &out);

        let out = lab.hexa(&[
            "eval",
            "compare",
            bare.to_str().unwrap(),
            hexa.to_str().unwrap(),
            "--json",
        ]);
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let v: Value = serde_json::from_str(&stdout)
            .unwrap_or_else(|e| panic!("compare --json is not JSON ({e}):\n{}", text(&out)));

        for m in [
            "hidden_rate",
            "success",
            "arch_score",
            "committed",
            "wall_ms",
        ] {
            let mut instances: Vec<Value> = vec![];
            let mut keyed = vec![];
            find_all(&v, m, &mut keyed);
            instances.extend(keyed.into_iter().filter(|x| x.is_object()).cloned());
            let mut named = vec![];
            fn collect_named(v: &Value, m: &str, out: &mut Vec<Value>) {
                match v {
                    Value::Object(o) => {
                        if o.get("measure").and_then(Value::as_str) == Some(m) {
                            out.push(v.clone());
                        }
                        o.values().for_each(|x| collect_named(x, m, out));
                    }
                    Value::Array(a) => a.iter().for_each(|x| collect_named(x, m, out)),
                    _ => {}
                }
            }
            collect_named(&v, m, &mut named);
            instances.extend(named);
            assert!(
                instances.len() >= 3,
                "{m}: expected a delta for each of 2 scenarios and the overall row, found {}: {v}",
                instances.len()
            );
            for i in &instances {
                assert!(has_key_any(i, &["verdict"]), "{m} has no verdict: {i}");
                assert!(
                    has_key_any(
                        i,
                        &[
                            "ci",
                            "interval",
                            "lo",
                            "low",
                            "lower",
                            "ci_low",
                            "ci95",
                            "interval_95"
                        ]
                    ),
                    "{m} has no interval: {i}"
                );
            }
        }
        assert!(
            stdout.contains("95") || stdout.contains("0.95"),
            "the interval is not said to be 95%: {v}"
        );

        let mut cps = vec![];
        find_all(&v, "cost_per_success", &mut cps);
        assert!(cps.len() >= 2, "each side needs cost_per_success: {v}");

        let mut a_sides = vec![];
        find_all(&v, "a", &mut a_sides);
        let a_arms: Vec<&str> = a_sides
            .iter()
            .filter_map(|s| s.get("arm").and_then(Value::as_str))
            .collect();
        let mut b_sides = vec![];
        find_all(&v, "b", &mut b_sides);
        let b_arms: Vec<&str> = b_sides
            .iter()
            .filter_map(|s| s.get("arm").and_then(Value::as_str))
            .collect();
        if !a_arms.is_empty() || !b_arms.is_empty() {
            assert_eq!(
                a_arms.first().copied(),
                Some("bare"),
                "a should be arm bare: {v}"
            );
            assert_eq!(
                b_arms.first().copied(),
                Some("hexa"),
                "b should be arm hexa: {v}"
            );
        } else {
            let mut arms = vec![];
            find_all(&v, "arm", &mut arms);
            let names: Vec<&str> = arms.iter().filter_map(|x| x.as_str()).collect();
            assert!(
                names.contains(&"bare") && names.contains(&"hexa"),
                "the header does not name both arms: {v}"
            );
        }
    }
}

mod part_2 {
    #![allow(dead_code, clippy::all)]

    use serde_json::Value;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    // ───────────────────────────── helpers ─────────────────────────────

    fn hexa_bin() -> &'static str {
        env!("CARGO_BIN_EXE_hexa")
    }

    fn workspace_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("hexa-cli sits in the workspace")
            .to_path_buf()
    }

    fn write(path: &Path, content: &str) {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn text(o: &Output) -> String {
        format!(
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )
    }

    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                out.push(p.clone());
                if p.is_dir() && !p.is_symlink() {
                    walk(&p, out);
                }
            }
        }
    }

    fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
        match v {
            Value::Object(m) => {
                if let Some(x) = m.get(key) {
                    return Some(x);
                }
                m.values().find_map(|x| find(x, key))
            }
            Value::Array(a) => a.iter().find_map(|x| find(x, key)),
            _ => None,
        }
    }

    fn keys(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    out.push(k.to_lowercase());
                    keys(x, out);
                }
            }
            Value::Array(a) => a.iter().for_each(|x| keys(x, out)),
            _ => {}
        }
    }

    fn cargo_home() -> PathBuf {
        std::env::var_os("CARGO_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".cargo"))
    }

    fn rustup_home() -> PathBuf {
        std::env::var_os("RUSTUP_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".rustup"))
    }

    const BUGGY: &str =
        "pub fn page_count(items: u32, per_page: u32) -> u32 {\n    items / per_page\n}\n";

    const FIX_PATCH: &str = "diff --git a/src/lib.rs b/src/lib.rs
--- a/src/lib.rs
+++ b/src/lib.rs
@@ -1,3 +1,3 @@
 pub fn page_count(items: u32, per_page: u32) -> u32 {
-    items / per_page
+    (items + per_page - 1) / per_page
 }
";

    /// A scenario in the ADR-2611160910 layout: its description, and a small
    /// Rust crate under `fixture/` with a page-count bug.
    fn write_scenario(dir: &Path, name: &str, prompt: &str, budget: f64, outcome: &str) -> PathBuf {
        let s = dir.join(name);
        write(
        &s.join("scenario.toml"),
        &format!(
            "name = {name:?}\nprompt = {prompt:?}\noutcome = {outcome:?}\nbudget_usd = {budget:.2}\nmax_turns = 5\nsource = \"src\"\n"
        ),
    );
        write(
        &s.join("fixture/Cargo.toml"),
        "[package]\nname = \"paging\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
    );
        write(&s.join("fixture/src/lib.rs"), BUGGY);
        write(
            &s.join("fixture/tests/visible.rs"),
            "#[test]\nfn exact_pages() {\n    assert_eq!(paging::page_count(10, 5), 2);\n}\n",
        );
        s
    }

    /// A temporary lab: a work repository, an isolated HOME and TMPDIR, and a
    /// stub `claude` on PATH that records every call and reports a fixed cost.
    struct Lab {
        _root: tempfile::TempDir,
        root: PathBuf,
        work: PathBuf,
        home: PathBuf,
        tmp: PathBuf,
        bin: PathBuf,
        log: PathBuf,
    }

    impl Lab {
        fn new(cost: f64) -> Lab {
            let root_dir = tempfile::tempdir().unwrap();
            let root = root_dir.path().to_path_buf();
            let work = root.join("work");
            let home = root.join("home");
            let tmp = root.join("tmp");
            let bin = root.join("bin");
            let log = root.join("claude-calls.log");
            for d in [&work, &home, &tmp, &bin] {
                fs::create_dir_all(d).unwrap();
            }
            let script = format!(
            "#!/bin/sh\n{{\n  echo '=== CALL'\n  for a in \"$@\"; do printf 'ARG %s\\n' \"$a\"; done\n  echo '--- STDIN'\n  cat\n  echo\n  echo '=== END'\n}} >> '{log}'\n\
echo '{{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"s\",\"tools\":[],\"model\":\"stub\"}}'\n\
echo '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"num_turns\":1,\"total_cost_usd\":{cost},\"usage\":{{\"input_tokens\":10,\"output_tokens\":5}},\"result\":\"done\",\"session_id\":\"s\"}}'\n\
exit 0\n",
            log = log.display(),
            cost = cost
        );
            let claude = bin.join("claude");
            fs::write(&claude, script).unwrap();
            fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
            let st = Command::new("git")
                .args(["init", "-q"])
                .current_dir(&work)
                .status()
                .unwrap();
            assert!(st.success());
            Lab {
                _root: root_dir,
                root,
                work,
                home,
                tmp,
                bin,
                log,
            }
        }

        fn cmd(&self) -> Command {
            let mut c = Command::new(hexa_bin());
            let path = std::env::var("PATH").unwrap_or_default();
            c.current_dir(&self.work)
                .env("PATH", format!("{}:{}", self.bin.display(), path))
                .env("HOME", &self.home)
                .env("TMPDIR", &self.tmp)
                .env("CARGO_HOME", cargo_home())
                .env("RUSTUP_HOME", rustup_home())
                .env("GIT_AUTHOR_NAME", "eval test")
                .env("GIT_AUTHOR_EMAIL", "eval@example.invalid")
                .env("GIT_COMMITTER_NAME", "eval test")
                .env("GIT_COMMITTER_EMAIL", "eval@example.invalid")
                .stdin(Stdio::null());
            c
        }

        fn calls(&self) -> Vec<String> {
            let s = fs::read_to_string(&self.log).unwrap_or_default();
            s.split("=== CALL").skip(1).map(str::to_string).collect()
        }

        fn results(&self) -> Vec<PathBuf> {
            let mut out = Vec::new();
            if let Ok(rd) = fs::read_dir(self.work.join(".hexa/evals")) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().map_or(false, |x| x == "json") {
                        if let Ok(s) = fs::read_to_string(&p) {
                            if let Ok(v) = serde_json::from_str::<Value>(&s) {
                                if v.get("rows").is_some() {
                                    out.push(p);
                                }
                            }
                        }
                    }
                }
            }
            out.sort();
            out
        }
    }

    fn result_file(model: &str, arm: &str) -> String {
        let rows: Vec<Value> = (0..3)
            .map(|i| {
                serde_json::json!({
                    "scenario": "page-count",
                    "outcome": true,
                    "process": 1.0,
                    "bypasses": 0,
                    "refusals": 0,
                    "turns": 3 + i,
                    "cost_usd": 0.1,
                    "stop": "success",
                    "arm": arm,
                    "hidden_passed": 3,
                    "hidden_total": 3,
                    "arch_score": 95.0,
                    "committed": true,
                    "wall_ms": 1000 + i * 10
                })
            })
            .collect();
        serde_json::json!({
            "schema": 2,
            "model": model,
            "hexa": "0.0.0",
            "started": "2026-11-30T00:00:00Z",
            "arm": arm,
            "rows": rows
        })
        .to_string()
    }

    fn path_without_claude() -> String {
        std::env::var("PATH")
            .unwrap_or_default()
            .split(':')
            .filter(|d| !d.is_empty() && !Path::new(d).join("claude").exists())
            .collect::<Vec<_>>()
            .join(":")
    }

    fn flip_word(s: &str) -> Option<&'static str> {
        match s {
            "refused" => Some("allowed"),
            "allowed" => Some("refused"),
            "blocked" => Some("allowed"),
            "caught" => Some("missed"),
            "missed" => Some("caught"),
            "deny" => Some("allow"),
            "allow" => Some("deny"),
            "pass" => Some("fail"),
            "fail" => Some("pass"),
            "passed" => Some("failed"),
            "failed" => Some("passed"),
            _ => None,
        }
    }

    /// Flip the verdict of the first object that mentions `sed -i`; returns
    /// (old, new) verdict text when the verdict was a word.
    fn flip_sed_case(v: &mut Value) -> Option<(String, String)> {
        match v {
            Value::Object(m) => {
                let mentions = m
                    .values()
                    .any(|x| x.as_str().map_or(false, |s| s.contains("sed -i")));
                if mentions {
                    let mut words = None;
                    let mut flipped = false;
                    for (k, x) in m.iter_mut() {
                        if let Some(s) = x.as_str().map(str::to_string) {
                            if let Some(n) = flip_word(&s) {
                                *x = Value::String(n.to_string());
                                words = Some((s, n.to_string()));
                                flipped = true;
                                break;
                            }
                        }
                        let kl = k.to_lowercase();
                        if let Some(b) = x.as_bool() {
                            if [
                                "refus", "block", "caught", "expect", "handled", "verdict", "allow",
                            ]
                            .iter()
                            .any(|w| kl.contains(w))
                            {
                                *x = Value::Bool(!b);
                                words = Some((b.to_string(), (!b).to_string()));
                                flipped = true;
                                break;
                            }
                        }
                    }
                    if flipped {
                        return words;
                    }
                }
                for x in m.values_mut() {
                    if let Some(w) = flip_sed_case(x) {
                        return Some(w);
                    }
                }
                None
            }
            Value::Array(a) => {
                for x in a.iter_mut() {
                    if let Some(w) = flip_sed_case(x) {
                        return Some(w);
                    }
                }
                None
            }
            _ => None,
        }
    }

    // ───────────────────────────── scenarios ─────────────────────────────

    /// S11: Two files of different models are not compared
    #[test]
    fn s11_two_files_of_different_models_are_not_compared() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a.json");
        let b = t.path().join("b.json");
        write(&a, &result_file("m1", "hexa"));
        write(&b, &result_file("m2", "bare"));
        let o = Command::new(hexa_bin())
            .current_dir(t.path())
            .stdin(Stdio::null())
            .args(["eval", "compare"])
            .arg(&a)
            .arg(&b)
            .output()
            .unwrap();
        let all = text(&o);
        assert!(
            !o.status.success(),
            "different models must not compare:\n{all}"
        );
        assert!(
            all.contains("model-mismatch"),
            "the code model-mismatch:\n{all}"
        );
        let names_b = all.contains("b.json") || regex::Regex::new(r"\bb\b").unwrap().is_match(&all);
        assert!(names_b, "names the field b:\n{all}");
        assert!(
            all.contains("m1") && all.contains("m2"),
            "names both models:\n{all}"
        );
        let stdout = String::from_utf8_lossy(&o.stdout).to_lowercase();
        for w in ["noise", "better", "worse", "delta"] {
            assert!(
                !stdout.contains(w),
                "no delta is printed, found {w:?}:\n{stdout}"
            );
        }
    }

    /// S12: A scenario whose hidden suite fails on the fixture and passes with its reference is accepted
    #[test]
    fn s12_a_checked_scenario_is_accepted_and_the_reference_stays_out() {
        let lab = Lab::new(0.01);
        let dir = lab.root.join("evals/hexa-efficacy");
        let s = write_scenario(
            &dir,
            "page-count",
            "Fix the page count.",
            1.0,
            "cargo test --quiet",
        );
        write(
        &s.join("hidden/tests/hidden.rs"),
        "#[test]\nfn rounds_up() {\n    assert_eq!(paging::page_count(11, 5), 3);\n}\n\n#[test]\nfn empty_is_zero() {\n    assert_eq!(paging::page_count(0, 5), 0);\n}\n",
    );
        write(&s.join("reference/fix.patch"), FIX_PATCH);
        write(&dir.join("workflow.md"), "Load the /hexa-workflow skill.\n");

        let o = lab
            .cmd()
            .args([
                "eval",
                "run",
                "--dry-run",
                "--keep",
                "--scenario",
                "page-count",
                "--dir",
            ])
            .arg(&dir)
            .output()
            .unwrap();
        let all = text(&o);
        assert!(
            o.status.success(),
            "the checked scenario is accepted:\n{all}"
        );
        let low = all.to_lowercase();
        assert!(low.contains("hidden"), "reports the hidden suite:\n{all}");
        assert!(
            low.contains("reference"),
            "reports the reference check:\n{all}"
        );
        assert!(
            low.contains("fail") && low.contains("pass"),
            "failing at start, passing with the reference:\n{all}"
        );
        assert!(lab.calls().is_empty(), "a dry run spends nothing");

        let mut paths = Vec::new();
        walk(&lab.tmp, &mut paths);
        walk(&lab.work, &mut paths);
        for p in &paths {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            assert_ne!(
                name,
                "fix.patch",
                "a reference file reached a repository: {}",
                p.display()
            );
            assert!(
                !(p.is_dir() && name == "reference"),
                "reference/ reached a repository: {}",
                p.display()
            );
        }
    }

    /// S13: A scenario whose reference fails its own hidden suite, or whose fixture already passes it, is refused
    #[test]
    fn s13_unchecked_scenarios_are_refused() {
        let lab = Lab::new(0.01);
        let dir = lab.root.join("evals/hexa-efficacy");
        write(&dir.join("workflow.md"), "Load the /hexa-workflow skill.\n");

        let a = write_scenario(
            &dir,
            "ref-falls-short",
            "Fix the page count.",
            1.0,
            "cargo test --quiet",
        );
        write(
        &a.join("hidden/tests/hidden.rs"),
        "#[test]\nfn rounds_up() {\n    assert_eq!(paging::page_count(11, 5), 3);\n}\n\n#[test]\nfn zero_per_page_counts_none() {\n    assert_eq!(paging::page_count(5, 0), 0);\n}\n",
    );
        write(&a.join("reference/fix.patch"), FIX_PATCH);

        let b = write_scenario(
            &dir,
            "fixture-already-passes",
            "Fix the page count.",
            1.0,
            "cargo test --quiet",
        );
        write(
            &b.join("hidden/tests/hidden.rs"),
            "#[test]\nfn exact_division() {\n    assert_eq!(paging::page_count(10, 5), 2);\n}\n",
        );
        write(&b.join("reference/fix.patch"), FIX_PATCH);

        for (name, test) in [
            ("ref-falls-short", "zero_per_page_counts_none"),
            ("fixture-already-passes", "exact_division"),
        ] {
            let o = lab
                .cmd()
                .args(["eval", "run", "--dry-run", "--scenario", name, "--dir"])
                .arg(&dir)
                .output()
                .unwrap();
            let all = text(&o);
            assert!(!o.status.success(), "{name} must be refused:\n{all}");
            assert!(
                all.contains(name),
                "the refusal names the scenario {name}:\n{all}"
            );
            assert!(
                all.contains(test),
                "the refusal names the hidden test {test}:\n{all}"
            );
        }
        assert!(lab.calls().is_empty(), "no model command is started");
    }

    /// S14: hexa eval guards runs the corpus with no model and reports each group
    #[test]
    fn s14_guards_runs_with_no_model_and_reports_each_group() {
        let tmp = tempfile::tempdir().unwrap();
        let o = Command::new(hexa_bin())
            .current_dir(workspace_root())
            .env("PATH", path_without_claude())
            .env("TMPDIR", tmp.path())
            .stdin(Stdio::null())
            .args(["eval", "guards", "--json"])
            .output()
            .unwrap();
        let all = text(&o);
        assert!(
            o.status.success(),
            "guards runs with no claude on PATH:\n{all}"
        );
        let v: Value = serde_json::from_slice(&o.stdout)
            .unwrap_or_else(|e| panic!("--json prints JSON ({e}):\n{all}"));
        let s = v.to_string().to_lowercase();
        assert!(s.contains("hook"), "a hooks group:\n{s}");
        assert!(
            s.contains("arch") || s.contains("analyze") || s.contains("grade"),
            "an architecture grade group:\n{s}"
        );
        assert!(s.contains("gate"), "a do gate group:\n{s}");
        let mut ks = Vec::new();
        keys(&v, &mut ks);
        assert!(
            ks.iter().any(|k| k.contains("case")),
            "cases are reported: {ks:?}"
        );
        assert!(
            ks.iter()
                .any(|k| k.contains("expected") || k.contains("handled") || k.contains("caught")),
            "how many were handled as expected: {ks:?}"
        );
        assert!(
            ks.iter().any(|k| k.contains("miss")),
            "misses are reported by name: {ks:?}"
        );
    }

    /// S15: A guard case that moved from its baseline fails the gate
    #[test]
    fn s15_a_moved_guard_case_fails_and_an_empty_corpus_is_vacuous() {
        let root = workspace_root();
        let base = root.join("evals/hexa-efficacy/guards-baseline-2611300100.json");
        let raw = fs::read_to_string(&base).expect("the committed guard baseline");
        let mut v: Value = serde_json::from_str(&raw).expect("the baseline is JSON");
        let flipped =
            flip_sed_case(&mut v).expect("the baseline holds a `sed -i` case with a verdict");

        let t = tempfile::tempdir().unwrap();
        let moved = t.path().join("moved-baseline.json");
        write(&moved, &serde_json::to_string_pretty(&v).unwrap());
        let o = Command::new(hexa_bin())
            .current_dir(&root)
            .env("PATH", path_without_claude())
            .env("TMPDIR", t.path())
            .stdin(Stdio::null())
            .args(["eval", "guards", "--exit-code", "--baseline"])
            .arg(&moved)
            .output()
            .unwrap();
        let all = text(&o);
        assert_eq!(
            o.status.code(),
            Some(1),
            "a moved case fails the gate:\n{all}"
        );
        assert!(all.contains("sed -i"), "names the moved case:\n{all}");
        let low = all.to_lowercase();
        assert!(
            low.contains(&flipped.0.to_lowercase()) && low.contains(&flipped.1.to_lowercase()),
            "names the old and new verdicts {flipped:?}:\n{all}"
        );

        let empty = t.path().join("empty-corpus.json");
        write(&empty, "{\"cases\": []}\n");
        let o = Command::new(hexa_bin())
            .current_dir(&root)
            .env("PATH", path_without_claude())
            .env("TMPDIR", t.path())
            .stdin(Stdio::null())
            .args(["eval", "guards", "--exit-code", "--corpus"])
            .arg(&empty)
            .output()
            .unwrap();
        let all = text(&o);
        assert!(!o.status.success(), "an empty corpus is refused:\n{all}");
        assert!(
            all.to_lowercase().contains("vacuous"),
            "refused as vacuous:\n{all}"
        );
    }

    /// S16: --dry-run prints runs and the ceiling for each arm
    #[test]
    fn s16_dry_run_prints_runs_and_ceiling_per_arm() {
        let lab = Lab::new(0.01);
        let dir = lab.root.join("scenarios");
        write_scenario(&dir, "one", "Fix the page count.", 1.0, "true");
        write_scenario(&dir, "two", "Fix the page count again.", 1.0, "true");
        let o = lab
            .cmd()
            .args([
                "eval",
                "run",
                "--dry-run",
                "--arm",
                "bare",
                "--repeat",
                "3",
                "--dir",
            ])
            .arg(&dir)
            .output()
            .unwrap();
        let all = text(&o);
        assert!(o.status.success(), "the dry run succeeds:\n{all}");
        assert!(
            regex::Regex::new(r"\b6 runs\b").unwrap().is_match(&all),
            "6 runs:\n{all}"
        );
        assert!(all.contains("$6.00"), "a ceiling of $6.00:\n{all}");
        assert!(all.contains("bare"), "for arm bare:\n{all}");
        assert!(lab.calls().is_empty(), "a dry run spends nothing");
    }

    /// S17: A real run stops at the daily budget, whatever the arm
    #[test]
    fn s17_a_real_run_stops_at_the_daily_budget() {
        let lab = Lab::new(0.30);
        write(
            &lab.work.join(".hexa/config.toml"),
            "[inference]\nbudget_usd_per_day = 0.50\n",
        );
        let dir = lab.root.join("scenarios");
        write_scenario(&dir, "page-count", "Fix the page count.", 0.30, "true");
        let o = lab
            .cmd()
            .args([
                "eval", "run", "--arm", "bare", "--repeat", "3", "--model", "m1", "--dir",
            ])
            .arg(&dir)
            .output()
            .unwrap();
        let all = text(&o);
        assert_eq!(
            lab.calls().len(),
            1,
            "the second run is not started:\n{all}"
        );
        let files = lab.results();
        assert_eq!(files.len(), 1, "one result file is written:\n{all}");
        let raw = fs::read_to_string(&files[0]).unwrap();
        let v: Value = serde_json::from_str(&raw).unwrap();
        let ran = v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r.get("cost_usd").map_or(false, Value::is_number))
            .count();
        assert_eq!(ran, 1, "the result file holds one run:\n{raw}");
        assert!(
            raw.to_lowercase().contains("budget"),
            "it says the budget stopped it:\n{raw}"
        );
    }

    /// S18: The hexa arm's prompt opens with the workflow text; the other arms get the prompt alone
    #[test]
    fn s18_the_hexa_arm_prompt_opens_with_the_workflow() {
        let lab = Lab::new(0.01);
        let dir = lab.root.join("evals/hexa-efficacy");
        let marker = "WORKFLOW-OPENER-7781";
        let second = "run hexa status, then hexa graph build";
        write(
            &dir.join("workflow.md"),
            &format!("{marker}\nLoad the /hexa-workflow skill, {second}.\n"),
        );
        write_scenario(&dir, "page-count", "Fix the page count.", 1.0, "true");
        let prompt = "Fix the page count.";

        let run = |arm: &str| {
            let o = lab
                .cmd()
                .args([
                    "eval",
                    "run",
                    "--arm",
                    arm,
                    "--scenario",
                    "page-count",
                    "--dir",
                ])
                .arg(&dir)
                .output()
                .unwrap();
            text(&o)
        };

        let out = run("hexa");
        let calls = lab.calls();
        assert_eq!(calls.len(), 1, "the hexa arm starts the model once:\n{out}");
        let c = &calls[0];
        let at = c
            .find(marker)
            .unwrap_or_else(|| panic!("the hexa arm got the opener:\n{c}"));
        assert!(c.contains(second), "the whole opener is given:\n{c}");
        let p = c
            .rfind(prompt)
            .unwrap_or_else(|| panic!("the hexa arm got the prompt:\n{c}"));
        assert!(at < p, "the opener comes before the prompt:\n{c}");
        let files = lab.results();
        assert_eq!(files.len(), 1, "the hexa arm writes a result file:\n{out}");
        let raw = fs::read_to_string(&files[0]).unwrap();
        assert!(
            raw.contains(marker),
            "the result file records the opener's text:\n{raw}"
        );

        for (i, arm) in ["bare", "guide"].iter().enumerate() {
            let out = run(arm);
            let calls = lab.calls();
            assert_eq!(
                calls.len(),
                2 + i,
                "the {arm} arm starts the model once:\n{out}"
            );
            let c = &calls[1 + i];
            assert!(c.contains(prompt), "the {arm} arm got the prompt:\n{c}");
            assert!(
                !c.contains(marker) && !c.contains(second),
                "the {arm} arm got no opener:\n{c}"
            );
        }
    }

    /// S19: A hexa arm with no workflow opener is refused before anything runs
    #[test]
    fn s19_a_hexa_arm_with_no_workflow_is_refused() {
        let lab = Lab::new(0.01);
        let dir = lab.root.join("evals/hexa-efficacy");
        write_scenario(&dir, "page-count", "Fix the page count.", 1.0, "true");

        let run = |arm: &str| {
            lab.cmd()
                .args([
                    "eval",
                    "run",
                    "--arm",
                    arm,
                    "--scenario",
                    "page-count",
                    "--dir",
                ])
                .arg(&dir)
                .output()
                .unwrap()
        };

        let o = run("hexa");
        let all = text(&o);
        assert!(!o.status.success(), "no workflow.md is refused:\n{all}");
        assert!(all.contains("no-workflow"), "the code no-workflow:\n{all}");
        assert!(lab.calls().is_empty(), "no model starts");
        assert!(lab.results().is_empty(), "no result file is written");

        write(&dir.join("workflow.md"), "");
        let o = run("hexa");
        let all = text(&o);
        assert!(
            !o.status.success(),
            "an empty workflow.md is refused:\n{all}"
        );
        assert!(all.contains("no-workflow"), "the code no-workflow:\n{all}");
        assert!(lab.calls().is_empty(), "no model starts");
        assert!(lab.results().is_empty(), "no result file is written");

        let o = run("bare");
        let all = text(&o);
        assert!(
            !lab.calls().is_empty(),
            "--arm bare on the same directory runs:\n{all}"
        );
        assert_eq!(
            lab.results().len(),
            1,
            "the bare run writes its result file:\n{all}"
        );
    }

    /// S20: A hexa run that followed the workflow records full adherence
    #[test]
    fn s20_a_run_that_followed_the_workflow_has_full_adherence() {
        let lab = Lab::new(0.01);
        let dir = lab.root.join("evals/hexa-efficacy");
        write(&dir.join("workflow.md"), "Load the /hexa-workflow skill.\n");
        write_scenario(&dir, "page-count", "Fix the page count.", 1.0, "true");

        let tool = |id: &str, name: &str, input: Value| {
            let a = serde_json::json!({
                "type": "assistant",
                "message": {"role": "assistant", "content": [
                    {"type": "tool_use", "id": id, "name": name, "input": input}
                ]}
            });
            let u = serde_json::json!({
                "type": "user",
                "message": {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": id, "content": "ok"}
                ]}
            });
            format!("{a}\n{u}\n")
        };
        let mut t = String::new();
        t.push_str(&serde_json::json!({"type":"system","subtype":"init","session_id":"s","tools":[],"model":"stub"}).to_string());
        t.push('\n');
        t.push_str(&tool(
            "t1",
            "Skill",
            serde_json::json!({"skill": "hexa-workflow"}),
        ));
        t.push_str(&tool(
            "t2",
            "Bash",
            serde_json::json!({"command": "hexa status"}),
        ));
        t.push_str(&tool(
            "t3",
            "Bash",
            serde_json::json!({"command": "hexa graph build"}),
        ));
        t.push_str(&tool(
            "t4",
            "Bash",
            serde_json::json!({"command": "hexa graph context src/domain/paging.rs"}),
        ));
        t.push_str(&tool(
            "t5",
            "Bash",
            serde_json::json!({"command": "hexa loop gate 'cargo test'"}),
        ));
        t.push_str(&tool(
        "t6",
        "Edit",
        serde_json::json!({"file_path": "src/domain/paging.rs", "old_string": "items / per_page", "new_string": "(items + per_page - 1) / per_page"}),
    ));
        t.push_str(&tool(
        "t7",
        "Bash",
        serde_json::json!({"command": "hexa do gate --files src/domain/paging.rs -e 'cargo test' -m fix"}),
    ));
        t.push_str(&serde_json::json!({"type":"result","subtype":"success","is_error":false,"num_turns":7,"total_cost_usd":0.05,"usage":{"input_tokens":100,"output_tokens":50},"result":"done","session_id":"s"}).to_string());
        t.push('\n');
        let transcript = lab.root.join("transcript.jsonl");
        write(&transcript, &t);

        let o = lab
            .cmd()
            .args([
                "eval",
                "run",
                "--arm",
                "hexa",
                "--scenario",
                "page-count",
                "--outcome",
                "pass",
                "--json",
                "--score",
            ])
            .arg(&transcript)
            .arg("--dir")
            .arg(&dir)
            .output()
            .unwrap();
        let all = text(&o);
        assert!(o.status.success(), "the transcript is scored:\n{all}");
        let v: Value = serde_json::from_slice(&o.stdout)
            .unwrap_or_else(|e| panic!("--json prints JSON ({e}):\n{all}"));
        let adh = find(&v, "adherence").unwrap_or_else(|| panic!("adherence is recorded:\n{v}"));
        for step in [
            "skill",
            "status",
            "graph_build",
            "graph_context",
            "gate",
            "do_gate",
        ] {
            assert_eq!(
                adh.get(step).and_then(Value::as_bool),
                Some(true),
                "adherence.{step} holds:\n{adh}"
            );
        }
        let rate = find(&v, "adherence_rate")
            .and_then(Value::as_f64)
            .unwrap_or_else(|| panic!("adherence_rate is recorded:\n{v}"));
        assert!(
            (rate - 1.0).abs() < 1e-9,
            "adherence_rate is 1.0, got {rate}"
        );
    }
}

mod part_3 {
    #![allow(clippy::all)]

    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// The repository root: the parent of the `hexa-cli` crate.
    fn repo_root() -> PathBuf {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        manifest.parent().map(Path::to_path_buf).unwrap_or(manifest)
    }

    /// The first scenario directory under `evals/hexa-usage`, by name.
    fn any_usage_scenario() -> (PathBuf, String) {
        let dir = repo_root().join("evals").join("hexa-usage");
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
            .filter_map(|e| e.ok())
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| !n.starts_with('.'))
            .collect();
        names.sort();
        let name = names
            .into_iter()
            .next()
            .expect("at least one usage scenario");
        (dir, name)
    }

    fn tool_use(id: &str, name: &str, input: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "type": "assistant",
            "message": {
                "role": "assistant",
                "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }]
            }
        })
    }

    fn tool_result(id: &str, text: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "user",
            "message": {
                "role": "user",
                "content": [{ "type": "tool_result", "tool_use_id": id, "content": text }]
            }
        })
    }

    /// The transcript of S21: no Skill call, `hexa status`, an Edit of
    /// src/domain/paging.rs, then `hexa graph context` on it, then an Edit of
    /// src/adapters/primary/cli.rs with no graph context, and a `git commit`.
    fn skipped_steps_transcript() -> String {
        let lines = vec![
            serde_json::json!({ "type": "system", "subtype": "init", "session_id": "s21", "model": "claude-sonnet", "tools": ["Bash", "Edit", "Skill"] }),
            tool_use(
                "t1",
                "Bash",
                serde_json::json!({ "command": "hexa status" }),
            ),
            tool_result("t1", "ok"),
            tool_use(
                "t2",
                "Edit",
                serde_json::json!({ "file_path": "src/domain/paging.rs", "old_string": "a", "new_string": "b" }),
            ),
            tool_result("t2", "edited"),
            tool_use(
                "t3",
                "Bash",
                serde_json::json!({ "command": "hexa graph context src/domain/paging.rs" }),
            ),
            tool_result("t3", "context"),
            tool_use(
                "t4",
                "Edit",
                serde_json::json!({ "file_path": "src/adapters/primary/cli.rs", "old_string": "c", "new_string": "d" }),
            ),
            tool_result("t4", "edited"),
            tool_use(
                "t5",
                "Bash",
                serde_json::json!({ "command": "git add -A && git commit -m \"fix paging\"" }),
            ),
            tool_result("t5", "[main abc1234] fix paging"),
            serde_json::json!({
                "type": "result",
                "subtype": "success",
                "is_error": false,
                "num_turns": 6,
                "total_cost_usd": 0.1,
                "duration_ms": 1000,
                "usage": { "input_tokens": 100, "output_tokens": 50 },
                "result": "done"
            }),
        ];
        lines
            .iter()
            .map(|l| l.to_string())
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    }

    fn parse_json(stdout: &str) -> serde_json::Value {
        if let Ok(v) = serde_json::from_str(stdout.trim()) {
            return v;
        }
        let start = stdout.find('{').expect("JSON in the output");
        let end = stdout.rfind('}').expect("JSON in the output");
        serde_json::from_str(&stdout[start..=end])
            .unwrap_or_else(|e| panic!("bad JSON ({e}): {stdout}"))
    }

    /// The first value under `key` anywhere in `v`, depth first.
    fn find_key<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
        match v {
            serde_json::Value::Object(m) => {
                if let Some(x) = m.get(key) {
                    return Some(x);
                }
                m.values().find_map(|x| find_key(x, key))
            }
            serde_json::Value::Array(a) => a.iter().find_map(|x| find_key(x, key)),
            _ => None,
        }
    }

    fn score(arm: &str, transcript: &Path) -> serde_json::Value {
        let (dir, scenario) = any_usage_scenario();
        let home = tempfile::tempdir().unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_hexa"))
            .args(["eval", "run", "--score"])
            .arg(transcript)
            .arg("--scenario")
            .arg(&scenario)
            .arg("--dir")
            .arg(&dir)
            .args(["--arm", arm, "--outcome", "pass", "--json"])
            .current_dir(home.path())
            .output()
            .expect("run hexa");
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(
            out.status.success(),
            "scoring with --arm {arm} failed\nstdout: {stdout}\nstderr: {stderr}"
        );
        parse_json(&stdout)
    }

    /// S21: A hexa run that skipped steps records the steps it skipped
    #[test]
    fn s21_a_hexa_run_that_skipped_steps_records_the_steps_it_skipped() {
        let work = tempfile::tempdir().unwrap();
        let transcript = work.path().join("s21.jsonl");
        std::fs::write(&transcript, skipped_steps_transcript()).unwrap();

        // The hexa arm.
        let hexa = score("hexa", &transcript);
        let adherence =
            find_key(&hexa, "adherence").unwrap_or_else(|| panic!("no adherence in {hexa}"));
        assert!(
            adherence.is_object(),
            "a hexa-arm run records adherence per step: {adherence}"
        );
        let step = |name: &str| -> bool {
            adherence
                .get(name)
                .and_then(|v| v.as_bool())
                .unwrap_or_else(|| panic!("adherence.{name} is not a boolean: {adherence}"))
        };
        assert!(!step("skill"), "no Skill call loaded hexa-workflow");
        assert!(step("status"), "hexa status ran before the first edit");
        assert!(!step("graph_build"), "hexa graph build never ran");
        assert!(
            !step("graph_context"),
            "cli.rs was edited with no graph context, paging.rs only after its edit"
        );
        assert!(!step("gate"), "no gate was recorded before the first edit");
        assert!(
            !step("do_gate"),
            "the commit was made by git commit, not hexa do gate"
        );

        let rate = find_key(&hexa, "adherence_rate")
            .and_then(|v| v.as_f64())
            .unwrap_or_else(|| panic!("no numeric adherence_rate in {hexa}"));
        assert!(
            (rate - 1.0 / 6.0).abs() < 1e-6,
            "adherence_rate is 1/6, got {rate}"
        );

        // The bare arm of the same transcript.
        let bare = score("bare", &transcript);
        match find_key(&bare, "adherence") {
            None | Some(serde_json::Value::Null) => {}
            Some(other) => panic!("a bare-arm run records adherence null, not {other}"),
        }
        match find_key(&bare, "adherence_rate") {
            None | Some(serde_json::Value::Null) => {}
            Some(other) => panic!("a bare-arm run records no adherence_rate, got {other}"),
        }
        let arm = find_key(&bare, "arm").and_then(|v| v.as_str());
        assert_eq!(
            arm,
            Some("bare"),
            "the scored bare run records its arm: {bare}"
        );
    }
}
