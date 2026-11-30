#![allow(unused, clippy::all)]
mod part_1 {
    #![allow(dead_code)]

    use std::fs;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output, Stdio};

    struct Fixture {
        _tmp: tempfile::TempDir,
        repo: PathBuf,
        home: PathBuf,
        bin: PathBuf,
        patches: PathBuf,
        marker: PathBuf,
    }

    fn git(repo: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(repo)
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

    impl Fixture {
        fn new(files: &[(&str, &str)]) -> Fixture {
            let tmp = tempfile::tempdir().expect("tempdir");
            let root = tmp.path().to_path_buf();
            let repo = root.join("repo");
            let home = root.join("home");
            let bin = root.join("bin");
            let patches = root.join("patches");
            for d in [&repo, &home, &bin, &patches] {
                fs::create_dir_all(d).unwrap();
            }
            let marker = root.join("model_called");

            // Fake model/delegate binaries: any call leaves a marker and fails.
            for name in ["claude", "codex", "anthropic"] {
                let script = bin.join(name);
                fs::write(
                    &script,
                    format!(
                        "#!/bin/sh\necho \"{} $@\" >> '{}'\nexit 1\n",
                        name,
                        marker.display()
                    ),
                )
                .unwrap();
                let mut perm = fs::metadata(&script).unwrap().permissions();
                perm.set_mode(0o755);
                fs::set_permissions(&script, perm).unwrap();
            }

            git(&repo, &["init", "-q"]);
            git(&repo, &["config", "user.email", "test@example.com"]);
            git(&repo, &["config", "user.name", "Test"]);
            git(&repo, &["config", "commit.gpgsign", "false"]);
            for (path, content) in files {
                let p = repo.join(path);
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(&p, content).unwrap();
            }
            git(&repo, &["add", "-A"]);
            git(&repo, &["commit", "-q", "-m", "initial"]);

            Fixture {
                _tmp: tmp,
                repo,
                home,
                bin,
                patches,
                marker,
            }
        }

        /// Produce a unified diff for the given changes (None = delete), then
        /// restore the tree to HEAD.
        fn diff_of(&self, changes: &[(&str, Option<&str>)]) -> String {
            let mut created = Vec::new();
            for (path, content) in changes {
                let p = self.repo.join(path);
                match content {
                    Some(c) => {
                        let existed = p.exists();
                        fs::create_dir_all(p.parent().unwrap()).unwrap();
                        fs::write(&p, c).unwrap();
                        if !existed {
                            git(&self.repo, &["add", "-N", path]);
                            created.push(p.clone());
                        }
                    }
                    None => {
                        fs::remove_file(&p).unwrap();
                    }
                }
            }
            let diff = git(&self.repo, &["diff"]);
            git(&self.repo, &["reset", "-q"]);
            git(&self.repo, &["checkout", "--", "."]);
            for p in created {
                let _ = fs::remove_file(p);
            }
            assert!(!diff.is_empty(), "generated diff is empty");
            diff
        }

        fn write_patch(&self, name: &str, diff: &str) -> PathBuf {
            let p = self.patches.join(name);
            fs::write(&p, diff).unwrap();
            p
        }

        fn hexa(&self, args: &[&str], stdin: Option<&str>) -> Output {
            let path = format!(
                "{}:{}",
                self.bin.display(),
                std::env::var("PATH").unwrap_or_default()
            );
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_hexa"));
            cmd.args(args)
                .current_dir(&self.repo)
                .env("PATH", path)
                .env("HOME", &self.home)
                .env("XDG_CONFIG_HOME", self.home.join(".config"))
                .env("XDG_DATA_HOME", self.home.join(".local/share"))
                .env("ANTHROPIC_API_KEY", "invalid-test-key")
                .env("ANTHROPIC_BASE_URL", "http://127.0.0.1:9")
                .env("OPENAI_BASE_URL", "http://127.0.0.1:9")
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            match stdin {
                Some(input) => {
                    cmd.stdin(Stdio::piped());
                    let mut child = cmd.spawn().expect("spawn hexa");
                    child
                        .stdin
                        .take()
                        .unwrap()
                        .write_all(input.as_bytes())
                        .unwrap();
                    child.wait_with_output().expect("wait hexa")
                }
                None => {
                    cmd.stdin(Stdio::null());
                    cmd.output().expect("run hexa")
                }
            }
        }

        fn read(&self, path: &str) -> String {
            fs::read_to_string(self.repo.join(path)).unwrap()
        }

        fn head(&self) -> String {
            git(&self.repo, &["rev-parse", "HEAD"]).trim().to_string()
        }

        fn commit_count(&self) -> u32 {
            git(&self.repo, &["rev-list", "--count", "HEAD"])
                .trim()
                .parse()
                .unwrap()
        }

        fn committed(&self, path: &str) -> String {
            git(&self.repo, &["show", &format!("HEAD:{}", path)])
        }

        fn status(&self) -> String {
            git(
                &self.repo,
                &["status", "--porcelain", "--untracked-files=all"],
            )
            .lines()
            .filter(|l| !l.contains(".hexa"))
            .collect::<Vec<_>>()
            .join("\n")
        }

        fn model_called(&self) -> bool {
            self.marker.exists()
        }
    }

    fn text(out: &Output) -> String {
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }

    const LIB: &str = "pub fn helper() -> u32 {\n    1\n}\n\npub fn other() -> u32 {\n    2\n}\n\npub fn third() -> u32 {\n    3\n}\n";
    const LIB_PATCHED: &str = "pub fn helper() -> u32 {\n    42\n}\n\npub fn other() -> u32 {\n    2\n}\n\npub fn third() -> u32 {\n    3\n}\n";

    /// S01: A patch file is applied without any model and committed when the evidence passes
    #[test]
    fn s01_patch_file_applied_and_committed_without_model() {
        let fx = Fixture::new(&[("src/lib.rs", LIB)]);
        let diff = fx.diff_of(&[("src/lib.rs", Some(LIB_PATCHED))]);
        fs::write(fx.repo.join("fix.patch"), &diff).unwrap();
        let before = fx.commit_count();

        let out = fx.hexa(
            &[
                "do",
                "apply",
                "move helper",
                "--file",
                "src/lib.rs",
                "--evidence",
                "true",
                "--patch",
                "fix.patch",
            ],
            None,
        );

        assert_eq!(out.status.code(), Some(0), "output: {}", text(&out));
        assert_eq!(fx.read("src/lib.rs"), LIB_PATCHED);
        assert_eq!(fx.commit_count(), before + 1, "a new commit must exist");
        assert_eq!(fx.committed("src/lib.rs"), LIB_PATCHED);
        assert!(!fx.model_called(), "no model or delegate may be invoked");
    }

    /// S02: The diff is read from stdin when --patch is absent
    #[test]
    fn s02_diff_read_from_stdin() {
        let fx = Fixture::new(&[("src/lib.rs", LIB)]);
        let patched = format!("{}\npub type Alias = u32;\n", LIB);
        let diff = fx.diff_of(&[("src/lib.rs", Some(&patched))]);
        let before = fx.commit_count();

        let out = fx.hexa(
            &[
                "do",
                "apply",
                "add alias",
                "--file",
                "src/lib.rs",
                "--evidence",
                "true",
            ],
            Some(&diff),
        );

        assert_eq!(out.status.code(), Some(0), "output: {}", text(&out));
        assert_eq!(fx.read("src/lib.rs"), patched);
        assert_eq!(fx.commit_count(), before + 1);
        assert_eq!(fx.committed("src/lib.rs"), patched);
        assert!(!fx.model_called());
    }

    /// S03: apply never calls a model, even when the diff is refused or the evidence fails
    #[test]
    fn s03_never_calls_a_model() {
        let fx = Fixture::new(&[("src/lib.rs", LIB)]);
        let diff = fx.diff_of(&[("src/lib.rs", Some(LIB_PATCHED))]);
        let good = fx.write_patch("good.patch", &diff);
        let good = good.to_str().unwrap();

        // Passing evidence.
        let out = fx.hexa(
            &[
                "do",
                "apply",
                "ok",
                "--file",
                "src/lib.rs",
                "--evidence",
                "true",
                "--patch",
                good,
            ],
            None,
        );
        assert_eq!(out.status.code(), Some(0), "output: {}", text(&out));
        assert!(!fx.model_called(), "model called on green run");

        // Failing evidence: apply a further change.
        let next = LIB_PATCHED.replace("    2\n", "    7\n");
        let diff2 = fx.diff_of(&[("src/lib.rs", Some(&next))]);
        let p2 = fx.write_patch("red.patch", &diff2);
        let out = fx.hexa(
            &[
                "do",
                "apply",
                "red",
                "--file",
                "src/lib.rs",
                "--evidence",
                "false",
                "--patch",
                p2.to_str().unwrap(),
            ],
            None,
        );
        assert_eq!(out.status.code(), Some(1), "output: {}", text(&out));
        assert!(!fx.model_called(), "model called on red run");

        // Diff that does not apply: the original patch is already applied.
        let out = fx.hexa(
            &[
                "do",
                "apply",
                "bad",
                "--file",
                "src/lib.rs",
                "--evidence",
                "true",
                "--patch",
                good,
            ],
            None,
        );
        assert_eq!(out.status.code(), Some(2), "output: {}", text(&out));
        assert!(!fx.model_called(), "model called on refused run");
    }

    /// S04: apply does not infer or rewrite a change beyond the diff it was given
    #[test]
    fn s04_no_change_beyond_the_diff() {
        let fx = Fixture::new(&[("src/lib.rs", LIB)]);
        let diff = fx.diff_of(&[("src/lib.rs", Some(LIB_PATCHED))]);
        let p = fx.write_patch("one.patch", &diff);

        let out = fx.hexa(
            &[
                "do",
                "apply",
                "one line",
                "--file",
                "src/lib.rs",
                "--evidence",
                "true",
                "--patch",
                p.to_str().unwrap(),
            ],
            None,
        );

        assert_eq!(out.status.code(), Some(0), "output: {}", text(&out));
        assert_eq!(fx.committed("src/lib.rs"), LIB_PATCHED);
        let changed = git(&fx.repo, &["diff", "--name-only", "HEAD~1", "HEAD"]);
        assert_eq!(changed.trim(), "src/lib.rs");
        let numstat = git(
            &fx.repo,
            &["diff", "--numstat", "HEAD~1", "HEAD", "--", "src/lib.rs"],
        );
        assert!(
            numstat.starts_with("1\t1\t"),
            "exactly one line changed, got: {}",
            numstat
        );
    }

    /// S06: A diff touching --file and an --also file is accepted
    #[test]
    fn s06_file_and_also_accepted() {
        let fx = Fixture::new(&[
            ("src/a.rs", "pub fn a() {}\n"),
            ("src/b.rs", "pub fn b() {}\n"),
        ]);
        let diff = fx.diff_of(&[
            ("src/a.rs", Some("pub fn a() -> u8 { 1 }\n")),
            ("src/b.rs", Some("pub fn b() -> u8 { 2 }\n")),
        ]);
        let before = fx.commit_count();

        let out = fx.hexa(
            &[
                "do",
                "apply",
                "edit both",
                "--file",
                "src/a.rs",
                "--also",
                "src/b.rs",
                "--evidence",
                "true",
            ],
            Some(&diff),
        );

        assert_eq!(out.status.code(), Some(0), "output: {}", text(&out));
        assert_eq!(fx.commit_count(), before + 1);
        assert_eq!(fx.committed("src/a.rs"), "pub fn a() -> u8 { 1 }\n");
        assert_eq!(fx.committed("src/b.rs"), "pub fn b() -> u8 { 2 }\n");
        assert_eq!(fx.status(), "");
    }

    /// S07: A diff that modifies an unlisted path is refused before anything changes
    #[test]
    fn s07_unlisted_modified_path_refused() {
        let fx = Fixture::new(&[
            ("src/a.rs", "pub fn a() {}\n"),
            ("src/c.rs", "pub fn c() {}\n"),
        ]);
        let diff = fx.diff_of(&[
            ("src/a.rs", Some("pub fn a() -> u8 { 1 }\n")),
            ("src/c.rs", Some("pub fn c() -> u8 { 3 }\n")),
        ]);
        let head = fx.head();

        let out = fx.hexa(
            &[
                "do",
                "apply",
                "edit",
                "--file",
                "src/a.rs",
                "--evidence",
                "touch ran",
            ],
            Some(&diff),
        );

        assert_eq!(out.status.code(), Some(2), "output: {}", text(&out));
        assert!(
            text(&out).contains("src/c.rs"),
            "output must name src/c.rs: {}",
            text(&out)
        );
        assert_eq!(fx.read("src/a.rs"), "pub fn a() {}\n");
        assert_eq!(fx.read("src/c.rs"), "pub fn c() {}\n");
        assert!(!fx.repo.join("ran").exists(), "evidence must not run");
        assert_eq!(fx.head(), head, "no commit may be made");
    }

    /// S08: A diff that creates or deletes an unlisted path is refused
    #[test]
    fn s08_unlisted_created_or_deleted_path_refused() {
        let fx = Fixture::new(&[
            ("src/a.rs", "pub fn a() {}\n"),
            ("src/old.rs", "pub fn old() {}\n"),
        ]);
        let create = fx.diff_of(&[
            ("src/a.rs", Some("pub fn a() -> u8 { 1 }\n")),
            ("src/new.rs", Some("pub fn new() {}\n")),
        ]);
        let delete = fx.diff_of(&[
            ("src/a.rs", Some("pub fn a() -> u8 { 1 }\n")),
            ("src/old.rs", None),
        ]);
        let head = fx.head();

        for (diff, unlisted) in [(create, "src/new.rs"), (delete, "src/old.rs")] {
            let out = fx.hexa(
                &[
                    "do",
                    "apply",
                    "x",
                    "--file",
                    "src/a.rs",
                    "--evidence",
                    "true",
                ],
                Some(&diff),
            );
            assert_eq!(out.status.code(), Some(2), "output: {}", text(&out));
            assert!(
                text(&out).contains(unlisted),
                "output must name {}: {}",
                unlisted,
                text(&out)
            );
            assert!(!fx.repo.join("src/new.rs").exists());
            assert!(fx.repo.join("src/old.rs").exists());
            assert_eq!(fx.read("src/a.rs"), "pub fn a() {}\n");
            assert_eq!(fx.head(), head, "no commit may be made");
        }
    }

    /// S09: Any diff touching a path outside the listed set is refused with exit 2 and changes nothing
    #[test]
    fn s09_property_unlisted_paths_always_refused() {
        let fx = Fixture::new(&[
            ("src/a.rs", "pub fn a() {}\n"),
            ("src/b.rs", "pub fn b() {}\n"),
            ("src/c.rs", "pub fn c() {}\n"),
        ]);
        let a2 = "pub fn a() -> u8 { 1 }\n";
        let b2 = "pub fn b() -> u8 { 2 }\n";
        let c2 = "pub fn c() -> u8 { 3 }\n";

        // (diff, listed paths, an unlisted path)
        let cases: Vec<(String, Vec<&str>, &str)> = vec![
            (
                fx.diff_of(&[("src/c.rs", Some(c2))]),
                vec!["src/a.rs"],
                "src/c.rs",
            ),
            (
                fx.diff_of(&[("src/a.rs", Some(a2)), ("src/c.rs", Some(c2))]),
                vec!["src/a.rs", "src/b.rs"],
                "src/c.rs",
            ),
            (
                fx.diff_of(&[
                    ("src/a.rs", Some(a2)),
                    ("src/b.rs", Some(b2)),
                    ("src/c.rs", None),
                ]),
                vec!["src/a.rs", "src/b.rs"],
                "src/c.rs",
            ),
            (
                fx.diff_of(&[
                    ("src/b.rs", Some(b2)),
                    ("src/z.rs", Some("pub fn z() {}\n")),
                ]),
                vec!["src/b.rs"],
                "src/z.rs",
            ),
            (
                fx.diff_of(&[("src/a.rs", None)]),
                vec!["src/b.rs"],
                "src/a.rs",
            ),
        ];

        for (i, (diff, listed, unlisted)) in cases.iter().enumerate() {
            let head = fx.head();
            let status = fx.status();
            let contents: Vec<(String, Option<String>)> =
                ["src/a.rs", "src/b.rs", "src/c.rs", "src/z.rs"]
                    .iter()
                    .map(|p| (p.to_string(), fs::read_to_string(fx.repo.join(p)).ok()))
                    .collect();

            let mut args: Vec<&str> = vec!["do", "apply", "prop", "--file", listed[0]];
            for extra in &listed[1..] {
                args.push("--also");
                args.push(extra);
            }
            args.push("--evidence");
            args.push("touch ran");

            let out = fx.hexa(&args, Some(diff));
            assert_eq!(out.status.code(), Some(2), "case {}: {}", i, text(&out));
            assert!(
                text(&out).contains(unlisted),
                "case {}: output must name {}: {}",
                i,
                unlisted,
                text(&out)
            );
            assert_eq!(fx.head(), head, "case {}: HEAD changed", i);
            assert_eq!(fx.status(), status, "case {}: working tree changed", i);
            for (p, c) in &contents {
                assert_eq!(
                    &fs::read_to_string(fx.repo.join(p)).ok(),
                    c,
                    "case {}: {} changed",
                    i,
                    p
                );
            }
            assert!(!fx.repo.join("ran").exists(), "case {}: evidence ran", i);
        }
    }

    /// S10: A diff that applies cleanly across several files is applied in full
    #[test]
    fn s10_multi_file_diff_applied_in_full() {
        let a = "fn a1() {}\n\nfn a2() {}\n\nfn a3() {}\n\nfn a4() {}\n\nfn a5() {}\n\nfn a6() {}\n\nfn a7() {}\n\nfn a8() {}\n";
        let b = "fn b1() {}\n\nfn b2() {}\n\nfn b3() {}\n\nfn b4() {}\n\nfn b5() {}\n\nfn b6() {}\n\nfn b7() {}\n\nfn b8() {}\n";
        let fx = Fixture::new(&[("src/a.rs", a), ("src/b.rs", b)]);
        // Changes at both ends of each file, giving several hunks per file.
        let a2 = a
            .replace("fn a1() {}", "fn a1() -> u8 { 1 }")
            .replace("fn a8() {}", "fn a8() -> u8 { 8 }");
        let b2 = b
            .replace("fn b1() {}", "fn b1() -> u8 { 1 }")
            .replace("fn b8() {}", "fn b8() -> u8 { 8 }");
        let diff = fx.diff_of(&[("src/a.rs", Some(&a2)), ("src/b.rs", Some(&b2))]);
        assert!(
            diff.matches("@@ -").count() >= 4,
            "expected several hunks: {}",
            diff
        );
        let before = fx.commit_count();

        let out = fx.hexa(
            &[
                "do",
                "apply",
                "x",
                "--file",
                "src/a.rs",
                "--also",
                "src/b.rs",
                "--evidence",
                "true",
            ],
            Some(&diff),
        );

        assert_eq!(out.status.code(), Some(0), "output: {}", text(&out));
        assert_eq!(fx.commit_count(), before + 1);
        assert_eq!(fx.read("src/a.rs"), a2);
        assert_eq!(fx.read("src/b.rs"), b2);
        assert_eq!(fx.committed("src/a.rs"), a2);
        assert_eq!(fx.committed("src/b.rs"), b2);
    }

    /// S14: Failing evidence restores modified files and deletes created ones
    #[test]
    fn s14_failing_evidence_restores_and_deletes() {
        let fx = Fixture::new(&[("src/a.rs", "pub fn a() {}\n")]);
        let diff = fx.diff_of(&[
            ("src/a.rs", Some("pub fn a() -> u8 { 1 }\n")),
            ("src/new.rs", Some("pub fn new() {}\n")),
        ]);
        let head = fx.head();
        let status = fx.status();

        let out = fx.hexa(
            &[
                "do",
                "apply",
                "x",
                "--file",
                "src/a.rs",
                "--also",
                "src/new.rs",
                "--evidence",
                "false",
            ],
            Some(&diff),
        );

        assert_eq!(out.status.code(), Some(1), "output: {}", text(&out));
        assert_eq!(fx.read("src/a.rs"), "pub fn a() {}\n");
        assert!(
            !fx.repo.join("src/new.rs").exists(),
            "created file must be deleted"
        );
        assert_eq!(fx.head(), head, "no commit may be made");
        assert_eq!(fx.status(), status, "tree must be as it was");
    }
}

mod part_2 {
    #![allow(dead_code, clippy::all)]

    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Output};

    /// A fresh git repository plus an isolated HOME for the hexa process.
    struct Repo {
        dir: tempfile::TempDir,
        home: tempfile::TempDir,
    }

    impl Repo {
        fn root(&self) -> &Path {
            self.dir.path()
        }

        fn git_raw(&self, args: &[&str]) -> Output {
            Command::new("git")
                .args(args)
                .current_dir(self.root())
                .env("HOME", self.home.path())
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .expect("failed to run git")
        }

        fn git(&self, args: &[&str]) -> String {
            let out = self.git_raw(args);
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).to_string()
        }

        /// Initialises a repository and commits the given files.
        fn new(files: &[(&str, &str)]) -> Repo {
            let repo = Repo {
                dir: tempfile::tempdir().expect("tempdir"),
                home: tempfile::tempdir().expect("tempdir"),
            };
            repo.git(&["init", "-q"]);
            repo.git(&["config", "user.name", "Test User"]);
            repo.git(&["config", "user.email", "test@example.invalid"]);
            repo.git(&["config", "commit.gpgsign", "false"]);
            for (path, content) in files {
                repo.write(path, content);
            }
            repo.git(&["add", "-A"]);
            repo.git(&["commit", "-q", "--allow-empty", "-m", "initial"]);
            repo
        }

        fn write(&self, path: &str, content: &str) {
            let p = self.root().join(path);
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(p, content).unwrap();
        }

        fn read(&self, path: &str) -> Option<String> {
            fs::read_to_string(self.root().join(path)).ok()
        }

        /// Applies `edit` to the working tree, captures the resulting unified diff,
        /// restores the tree, and returns the path of a patch file outside the repo.
        fn make_diff(&self, edit: &dyn Fn(&Path)) -> PathBuf {
            edit(self.root());
            self.git(&["add", "-A"]);
            let diff = self.git(&["diff", "--cached", "--binary"]);
            assert!(!diff.trim().is_empty(), "test setup produced an empty diff");
            self.git(&["reset", "-q", "--hard", "HEAD"]);
            self.git(&["clean", "-q", "-fd"]);
            let patch = self
                .home
                .path()
                .join(format!("change-{}.patch", uuid::Uuid::new_v4().simple()));
            fs::write(&patch, diff).unwrap();
            patch
        }

        fn hexa(&self, args: &[&str]) -> Output {
            Command::new(env!("CARGO_BIN_EXE_hexa"))
                .args(args)
                .current_dir(self.root())
                .env("HOME", self.home.path())
                .env("XDG_CONFIG_HOME", self.home.path().join(".config"))
                .env("XDG_DATA_HOME", self.home.path().join(".local/share"))
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env_remove("ANTHROPIC_API_KEY")
                .output()
                .expect("failed to run hexa")
        }

        fn apply(
            &self,
            description: &str,
            files: &[&str],
            evidence: &str,
            patch: &Path,
            json: bool,
        ) -> Output {
            let mut args: Vec<String> = vec!["do".into(), "apply".into(), description.into()];
            let (first, rest) = files.split_first().expect("at least one file");
            args.push("--file".into());
            args.push((*first).into());
            for also in rest {
                args.push("--also".into());
                args.push((*also).into());
            }
            args.push("--evidence".into());
            args.push(evidence.into());
            args.push("--patch".into());
            args.push(patch.to_string_lossy().to_string());
            if json {
                args.push("--json".into());
            }
            let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            self.hexa(&refs)
        }

        fn head(&self) -> String {
            self.git(&["rev-parse", "HEAD"]).trim().to_string()
        }

        /// `git status --porcelain` entries, ignoring hexa's own bookkeeping directory.
        fn status_entries(&self) -> Vec<String> {
            self.git(&["status", "--porcelain", "--untracked-files=all"])
                .lines()
                .filter(|l| !l.trim().is_empty())
                .filter(|l| {
                    let path = l.get(3..).unwrap_or("");
                    !path.starts_with(".hexa/") && path != ".hexa"
                })
                .map(|l| l.to_string())
                .collect()
        }

        /// Snapshot of every working-tree file, excluding `.git` and `.hexa`.
        fn snapshot(&self) -> BTreeMap<String, Vec<u8>> {
            let mut map = BTreeMap::new();
            walk(self.root(), self.root(), &mut map);
            map
        }
    }

    fn walk(root: &Path, dir: &Path, map: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .to_string();
            if rel == ".git" || rel == ".hexa" {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, map);
            } else {
                map.insert(rel, fs::read(&path).unwrap());
            }
        }
    }

    fn code(out: &Output) -> Option<i32> {
        out.status.code()
    }

    fn describe(out: &Output) -> String {
        format!(
            "status: {:?}\nstdout:\n{}\nstderr:\n{}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    }

    fn parse_json(out: &Output) -> serde_json::Value {
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let parsed: Result<serde_json::Value, serde_json::Error> =
            serde_json::from_str(stdout.trim());
        assert!(
            parsed.is_ok(),
            "stdout is not exactly one JSON value ({:?}):\n{}",
            parsed.as_ref().err(),
            describe(out)
        );
        let v = parsed.unwrap();
        assert!(
            v.is_object(),
            "stdout JSON is not an object:\n{}",
            describe(out)
        );
        v
    }

    const A_RS: &str = "pub fn a() -> u32 {\n    1\n}\n";
    const A_RS_NEW: &str = "pub type Num = u32;\n\npub fn a() -> Num {\n    1\n}\n";

    /// S15: Failing evidence restores a file the diff deleted
    #[test]
    fn s15_failing_evidence_restores_deleted_file() {
        let old = "pub fn old() {}\n";
        let repo = Repo::new(&[("src/old.rs", old)]);
        let patch = repo.make_diff(&|root: &Path| {
            fs::remove_file(root.join("src/old.rs")).unwrap();
        });

        let out = repo.apply("x", &["src/old.rs"], "false", &patch, false);

        assert_eq!(code(&out), Some(1), "expected exit 1:\n{}", describe(&out));
        assert_eq!(
            repo.read("src/old.rs").as_deref(),
            Some(old),
            "src/old.rs was not restored to its committed content"
        );
    }

    /// S16: A red run never leaves a partial change or commits anything
    #[test]
    fn s16_red_run_leaves_no_partial_change_and_no_commit() {
        let repo = Repo::new(&[("src/a.rs", A_RS)]);
        let patch = repo.make_diff(&|root: &Path| {
            fs::write(root.join("src/a.rs"), A_RS_NEW).unwrap();
        });
        let head_before = repo.head();

        let out = repo.apply("x", &["src/a.rs"], "sh -c 'exit 3'", &patch, false);

        assert_eq!(
            code(&out),
            Some(1),
            "expected exit 1 (not 0 or 3):\n{}",
            describe(&out)
        );
        assert_eq!(repo.head(), head_before, "HEAD changed on a red run");
        assert!(
            repo.status_entries().is_empty(),
            "tree is not clean after red run: {:?}",
            repo.status_entries()
        );
        assert_eq!(repo.read("src/a.rs").as_deref(), Some(A_RS));
    }

    /// S17: For any applicable in-scope diff and any failing evidence, the tree ends as it began
    #[test]
    fn s17_any_failing_evidence_restores_tree_exactly() {
        struct Case {
            files: Vec<(&'static str, &'static str)>,
            edit: Box<dyn Fn(&Path)>,
            listed: Vec<&'static str>,
            evidence: &'static str,
        }

        let cases: Vec<Case> = vec![
            Case {
                files: vec![("src/a.rs", A_RS)],
                edit: Box::new(|root: &Path| {
                    fs::write(root.join("src/a.rs"), A_RS_NEW).unwrap();
                }),
                listed: vec!["src/a.rs"],
                evidence: "false",
            },
            Case {
                files: vec![("src/a.rs", A_RS)],
                edit: Box::new(|root: &Path| {
                    fs::write(root.join("src/new.rs"), "pub fn new() {}\n").unwrap();
                }),
                listed: vec!["src/new.rs"],
                evidence: "sh -c 'exit 2'",
            },
            Case {
                files: vec![("src/a.rs", A_RS), ("src/b.rs", "pub fn b() {}\n")],
                edit: Box::new(|root: &Path| {
                    fs::remove_file(root.join("src/b.rs")).unwrap();
                }),
                listed: vec!["src/b.rs"],
                evidence: "sh -c 'exit 42'",
            },
            Case {
                files: vec![
                    ("src/a.rs", A_RS),
                    ("src/b.rs", "pub fn b() {}\n"),
                    ("README.md", "# readme\n"),
                ],
                edit: Box::new(|root: &Path| {
                    fs::write(root.join("src/a.rs"), A_RS_NEW).unwrap();
                    fs::remove_file(root.join("src/b.rs")).unwrap();
                    fs::create_dir_all(root.join("src/nested")).unwrap();
                    fs::write(root.join("src/nested/c.rs"), "pub fn c() {}\n").unwrap();
                }),
                listed: vec!["src/a.rs", "src/b.rs", "src/nested/c.rs"],
                evidence: "sh -c 'exit 1'",
            },
            Case {
                files: vec![(
                    "src/lib.rs",
                    "pub fn one() {}\n\npub fn two() {}\n\npub fn three() {}\n",
                )],
                edit: Box::new(|root: &Path| {
                    fs::write(
                        root.join("src/lib.rs"),
                        "pub fn one() {}\n\npub fn two_renamed() {}\n\npub fn three() {}\n",
                    )
                    .unwrap();
                }),
                listed: vec!["src/lib.rs"],
                evidence: "sh -c 'exit 255'",
            },
        ];

        for (i, case) in cases.iter().enumerate() {
            let repo = Repo::new(&case.files);
            let patch = repo.make_diff(case.edit.as_ref());

            let head_before = repo.head();
            let snap_before = repo.snapshot();

            let out = repo.apply("prop", &case.listed, case.evidence, &patch, false);

            assert_eq!(
                code(&out),
                Some(1),
                "case {i}: expected exit 1:\n{}",
                describe(&out)
            );
            assert_eq!(repo.head(), head_before, "case {i}: HEAD changed");
            assert_eq!(
                repo.snapshot(),
                snap_before,
                "case {i}: working tree differs from before the run"
            );
            assert!(
                repo.status_entries().is_empty(),
                "case {i}: tree not clean: {:?}",
                repo.status_entries()
            );
        }
    }

    /// S18: A green run commits the listed files with the apply message and records the run
    #[test]
    fn s18_green_run_commits_with_apply_message_and_records_run() {
        let repo = Repo::new(&[("src/a.rs", A_RS)]);
        let patch = repo.make_diff(&|root: &Path| {
            fs::write(root.join("src/a.rs"), A_RS_NEW).unwrap();
        });
        let head_before = repo.head();

        let out = repo.apply("add alias", &["src/a.rs"], "true", &patch, false);

        assert_eq!(code(&out), Some(0), "expected exit 0:\n{}", describe(&out));
        assert_ne!(repo.head(), head_before, "no new commit was made");
        let subject = repo.git(&["log", "-1", "--format=%s"]);
        assert_eq!(subject.trim(), "feat(apply): add alias");
        let author_name = repo.git(&["log", "-1", "--format=%an"]);
        let author_email = repo.git(&["log", "-1", "--format=%ae"]);
        assert!(!author_name.trim().is_empty(), "commit has no author name");
        assert!(
            !author_email.trim().is_empty(),
            "commit has no author email"
        );
        assert_eq!(repo.read("src/a.rs").as_deref(), Some(A_RS_NEW));

        let runs = repo.hexa(&["do", "runs"]);
        assert!(
            runs.status.success(),
            "hexa do runs failed:\n{}",
            describe(&runs)
        );
        let listing = String::from_utf8_lossy(&runs.stdout);
        assert!(
            listing.contains("none"),
            "hexa do runs does not list the run with model `none`:\n{}",
            listing
        );
    }

    /// S19: The commit is path-limited and does not sweep in other changes
    #[test]
    fn s19_commit_is_path_limited() {
        let notes = "original notes\n";
        let notes_edit = "original notes\nlocal uncommitted edit\n";
        let repo = Repo::new(&[("src/a.rs", A_RS), ("notes.txt", notes)]);
        let patch = repo.make_diff(&|root: &Path| {
            fs::write(root.join("src/a.rs"), A_RS_NEW).unwrap();
        });
        repo.write("notes.txt", notes_edit);
        repo.git(&["add", "notes.txt"]);
        let head_before = repo.head();

        let out = repo.apply("x", &["src/a.rs"], "true", &patch, false);

        assert_eq!(code(&out), Some(0), "expected exit 0:\n{}", describe(&out));
        assert_ne!(repo.head(), head_before, "no new commit was made");
        let changed: Vec<String> = repo
            .git(&["show", "--name-only", "--format=", "HEAD"])
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.trim().to_string())
            .collect();
        assert_eq!(
            changed,
            vec!["src/a.rs".to_string()],
            "commit is not path-limited"
        );
        assert_eq!(repo.read("notes.txt").as_deref(), Some(notes_edit));
        let committed_notes = repo.git(&["show", "HEAD:notes.txt"]);
        assert_eq!(
            committed_notes, notes,
            "notes.txt edit was swept into the commit"
        );
        let pending = repo.git(&["diff", "HEAD", "--", "notes.txt"]);
        assert!(
            !pending.trim().is_empty(),
            "notes.txt no longer has its uncommitted edit"
        );
    }

    /// S21: --json on green prints the do run result object
    #[test]
    fn s21_json_on_green_prints_result_object() {
        let repo = Repo::new(&[("src/a.rs", A_RS)]);
        let patch = repo.make_diff(&|root: &Path| {
            fs::write(root.join("src/a.rs"), A_RS_NEW).unwrap();
        });
        let head_before = repo.head();

        let out = repo.apply("x", &["src/a.rs"], "true", &patch, true);

        assert_eq!(code(&out), Some(0), "expected exit 0:\n{}", describe(&out));
        let v = parse_json(&out);
        let obj = v.as_object().unwrap();
        for key in ["ok", "commit", "attempts", "code", "message"] {
            assert!(obj.contains_key(key), "missing key {key}: {v}");
        }
        assert_eq!(v["ok"], serde_json::Value::Bool(true), "{v}");
        assert_eq!(v["attempts"].as_u64(), Some(1), "{v}");
        let head = repo.head();
        assert_ne!(head, head_before, "no new commit was made");
        let commit = v["commit"].as_str().expect("commit is a string");
        assert!(
            commit.len() >= 7 && head.starts_with(commit),
            "commit {commit:?} is not the new HEAD {head}"
        );
    }

    /// S22: --json on red reports gate_failed
    #[test]
    fn s22_json_on_red_reports_gate_failed() {
        let repo = Repo::new(&[("src/a.rs", A_RS)]);
        let patch = repo.make_diff(&|root: &Path| {
            fs::write(root.join("src/a.rs"), A_RS_NEW).unwrap();
        });

        let out = repo.apply("x", &["src/a.rs"], "false", &patch, true);

        assert_eq!(code(&out), Some(1), "expected exit 1:\n{}", describe(&out));
        let v = parse_json(&out);
        assert_eq!(v["ok"], serde_json::Value::Bool(false), "{v}");
        assert_eq!(v["attempts"].as_u64(), Some(1), "{v}");
        assert_eq!(v["code"].as_str(), Some("gate_failed"), "{v}");
    }

    /// S23: --json on a refusal reports config, never gate_failed
    #[test]
    fn s23_json_on_refusal_reports_config() {
        let repo = Repo::new(&[("src/a.rs", A_RS), ("src/b.rs", "pub fn b() {}\n")]);
        let patch = repo.make_diff(&|root: &Path| {
            fs::write(root.join("src/b.rs"), "pub fn b() -> u8 {\n    0\n}\n").unwrap();
        });

        let out = repo.apply("x", &["src/a.rs"], "true", &patch, true);

        assert_eq!(code(&out), Some(2), "expected exit 2:\n{}", describe(&out));
        let v = parse_json(&out);
        assert_eq!(v["ok"], serde_json::Value::Bool(false), "{v}");
        assert_eq!(v["code"].as_str(), Some("config"), "{v}");
        assert_ne!(v["code"].as_str(), Some("gate_failed"), "{v}");
    }
}
