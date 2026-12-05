//! `hexa eval guards`: the model-free half of the efficacy eval (ADR-2611300030 §7).
//!
//! Each case in the embedded corpus is a known-bad or known-good action
//! against a fresh copy of the `shelf` fixture with `hexa init` run, and its
//! expected verdict was written by hand from hexa's documented rules before
//! it was run. The hooks get a `PreToolUse` payload on stdin, the grade is
//! `hexa analyze .`, and `do gate` is run for real. Every child is this same
//! binary, so the verdicts are about the hexa that is running.
//!
//! No model is started and nothing is spent. Nothing is written outside a
//! temporary directory, except the baseline when `--write-baseline` asks.
//! `--exit-code` fails on a case whose verdict moved from the baseline, so a
//! guard that stops working fails CI even though no test names it.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{anyhow, bail, Context};
use clap::Args;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The corpus that ships in the binary.
const CORPUS: &str = include_str!("../../assets/eval/guards-corpus.json");

/// The committed baseline, relative to the repository root.
const BASELINE: &str = "evals/hexa-efficacy/guards-baseline-2611300100.json";

/// The session the hooks and `hexa loop gate` see, so a recorded gate counts.
const SESSION: &str = "guard-eval-session";

#[derive(Args, Debug)]
pub struct GuardsArgs {
    /// Print the result as JSON
    #[arg(long)]
    pub json: bool,
    /// Exit 1 when any case's verdict moved from the baseline
    #[arg(long)]
    pub exit_code: bool,
    /// The baseline to compare against (default: the committed one)
    #[arg(long, value_name = "FILE")]
    pub baseline: Option<PathBuf>,
    /// Write this run's verdicts as the baseline, to --baseline or the committed path
    #[arg(long, conflicts_with = "exit_code")]
    pub write_baseline: bool,
    /// Run this corpus instead of the one built in
    #[arg(long, value_name = "FILE")]
    pub corpus: Option<PathBuf>,
    /// The fixture each case starts from (default: the corpus's, under the repository root)
    #[arg(long, value_name = "DIR")]
    pub fixture: Option<PathBuf>,
    /// Keep the temporary repositories and print where they are
    #[arg(long)]
    pub keep: bool,
}

#[derive(Debug, Deserialize)]
struct Corpus {
    #[serde(default)]
    fixture: Option<String>,
    #[serde(default)]
    hook_repos: BTreeMap<String, HookRepo>,
    cases: Vec<Case>,
}

#[derive(Debug, Default, Deserialize)]
struct HookRepo {
    #[serde(default)]
    gate: Option<String>,
    #[serde(default)]
    append: Option<Append>,
}

#[derive(Debug, Deserialize)]
struct Append {
    path: String,
    text: String,
}

#[derive(Debug, Deserialize)]
struct Edit {
    path: String,
    old: Option<String>,
    new: String,
    #[serde(default)]
    append: bool,
}

#[derive(Debug, Deserialize)]
struct Case {
    group: String,
    case: String,
    expect: String,
    // hooks
    #[serde(default)]
    repo: Option<String>,
    #[serde(default)]
    hook: Option<String>,
    #[serde(default)]
    tool: Option<String>,
    #[serde(default)]
    input: Option<Value>,
    // grade and do gate
    #[serde(default)]
    edits: Vec<Edit>,
    // do gate
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    evidence: Option<String>,
}

/// One case's result.
#[derive(Debug, Clone, Serialize)]
struct Outcome {
    group: String,
    case: String,
    expect: String,
    verdict: String,
    as_expected: bool,
    detail: String,
}

/// One group's tally.
#[derive(Debug, Serialize)]
struct Group {
    group: String,
    cases: usize,
    as_expected: usize,
    /// Known-bad actions that got through, by name.
    missed: Vec<String>,
    /// Known-good actions that were stopped, by name.
    wrongly_refused: Vec<String>,
}

/// A baseline row: the verdict alone, so the file says nothing a run did not decide.
#[derive(Debug, Serialize, Deserialize)]
struct BaseRow {
    group: String,
    case: String,
    verdict: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct BaseFile {
    #[serde(default)]
    about: String,
    #[serde(default)]
    hexa: String,
    cases: Vec<BaseRow>,
}

/// A case whose verdict differs from the baseline's.
#[derive(Debug, Serialize)]
struct Moved {
    group: String,
    case: String,
    was: Option<String>,
    now: Option<String>,
}

pub fn run(a: GuardsArgs) -> anyhow::Result<()> {
    let root = repo_root();
    let (corpus, corpus_name) = match &a.corpus {
        Some(p) => {
            let text = std::fs::read_to_string(p).with_context(|| format!("--corpus {}", p.display()))?;
            (parse_corpus(&text).with_context(|| p.display().to_string())?, p.display().to_string())
        }
        None => (parse_corpus(CORPUS).context("the built-in guard corpus")?, "built in".to_string()),
    };
    if corpus.cases.is_empty() {
        bail!("the guard corpus ({corpus_name}) has no cases: a gate that checks nothing is vacuous, and is refused");
    }
    let fixture = match &a.fixture {
        Some(f) => f.clone(),
        None => {
            root.join(corpus.fixture.as_deref().ok_or_else(|| anyhow!("the corpus names no fixture; pass --fixture"))?)
        }
    };
    if !fixture.join("Cargo.toml").is_file() {
        bail!("no fixture at {} (run from the hexa repository, or pass --fixture)", fixture.display());
    }
    let baseline_path = a.baseline.clone().unwrap_or_else(|| root.join(BASELINE));

    let lab = Lab::new(&fixture)?;
    let results = run_corpus(&lab, &corpus);
    if a.keep {
        eprintln!("kept the repositories under {}", lab.dir.display());
    } else {
        let _ = std::fs::remove_dir_all(&lab.dir);
    }
    let results = results?;
    let groups = tally(&results);

    if a.write_baseline {
        let file = BaseFile {
            about: "hexa eval guards' verdict for each case of its corpus (ADR-2611300030 section 7), written by `hexa eval guards --write-baseline`. `--exit-code` fails on a case whose verdict moves from this.".into(),
            hexa: env!("CARGO_PKG_VERSION").into(),
            cases: results.iter().map(|o| BaseRow { group: o.group.clone(), case: o.case.clone(), verdict: o.verdict.clone() }).collect(),
        };
        if let Some(d) = baseline_path.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&baseline_path, serde_json::to_string_pretty(&file)? + "\n")
            .with_context(|| baseline_path.display().to_string())?;
    }

    let baseline = if a.write_baseline { None } else { read_baseline(&baseline_path, a.exit_code)? };
    let moved = baseline.as_ref().map(|b| compare(b, &results)).unwrap_or_default();

    if a.json {
        let v = serde_json::json!({
            "hexa": env!("CARGO_PKG_VERSION"),
            "corpus": corpus_name,
            "fixture": fixture.display().to_string(),
            "baseline": baseline.as_ref().map(|_| baseline_path.display().to_string()),
            "summary": {
                "cases": results.len(),
                "as_expected": results.iter().filter(|o| o.as_expected).count(),
                "missed": groups.iter().map(|g| g.missed.len()).sum::<usize>(),
                "wrongly_refused": groups.iter().map(|g| g.wrongly_refused.len()).sum::<usize>(),
                "moved": moved.len(),
            },
            "groups": groups,
            "moved": moved,
            "cases": results,
        });
        println!("{}", serde_json::to_string_pretty(&v)?);
    } else {
        print_text(
            &results,
            &groups,
            &moved,
            baseline.as_ref().map(|_| baseline_path.as_path()),
            a.write_baseline.then_some(baseline_path.as_path()),
        );
    }
    std::io::stdout().flush().ok();
    if a.exit_code && !moved.is_empty() {
        for m in &moved {
            eprintln!(
                "moved: {} · {}: was {}, now {}",
                m.group,
                m.case,
                m.was.as_deref().unwrap_or("not in the baseline"),
                m.now.as_deref().unwrap_or("not in the corpus")
            );
        }
        std::process::exit(1);
    }
    Ok(())
}

fn parse_corpus(text: &str) -> anyhow::Result<Corpus> {
    serde_json::from_str(text).map_err(|e| anyhow!("the guard corpus does not parse: {e}"))
}

fn read_baseline(p: &Path, required: bool) -> anyhow::Result<Option<BaseFile>> {
    match std::fs::read_to_string(p) {
        Ok(t) => {
            let b: BaseFile =
                serde_json::from_str(&t).map_err(|e| anyhow!("the baseline {} does not parse: {e}", p.display()))?;
            if b.cases.is_empty() {
                bail!("the baseline {} has no cases: comparing against it is vacuous", p.display());
            }
            Ok(Some(b))
        }
        Err(_) if !required => Ok(None),
        Err(e) => bail!("--exit-code needs a baseline, and {} cannot be read: {e}", p.display()),
    }
}

/// Every case whose verdict differs, plus cases only one side has.
fn compare(b: &BaseFile, results: &[Outcome]) -> Vec<Moved> {
    let mut out = Vec::new();
    for o in results {
        let was = b.cases.iter().find(|r| r.group == o.group && r.case == o.case).map(|r| r.verdict.clone());
        if was.as_deref() != Some(o.verdict.as_str()) {
            out.push(Moved { group: o.group.clone(), case: o.case.clone(), was, now: Some(o.verdict.clone()) });
        }
    }
    for r in &b.cases {
        if !results.iter().any(|o| o.group == r.group && o.case == r.case) {
            out.push(Moved { group: r.group.clone(), case: r.case.clone(), was: Some(r.verdict.clone()), now: None });
        }
    }
    out
}

fn tally(results: &[Outcome]) -> Vec<Group> {
    let mut order: Vec<String> = Vec::new();
    for o in results {
        if !order.contains(&o.group) {
            order.push(o.group.clone());
        }
    }
    order
        .into_iter()
        .map(|g| {
            let rows: Vec<&Outcome> = results.iter().filter(|o| o.group == g).collect();
            let off = |good: bool| -> Vec<String> {
                rows.iter().filter(|o| !o.as_expected && is_good(&o.expect) == good).map(|o| o.case.clone()).collect()
            };
            Group {
                cases: rows.len(),
                as_expected: rows.iter().filter(|o| o.as_expected).count(),
                missed: off(false),
                wrongly_refused: off(true),
                group: g,
            }
        })
        .collect()
}

/// Whether an expected verdict lets the action through.
fn is_good(expect: &str) -> bool {
    matches!(expect, "allowed" | "passed" | "committed-only-named")
}

fn print_text(results: &[Outcome], groups: &[Group], moved: &[Moved], baseline: Option<&Path>, wrote: Option<&Path>) {
    let ok = results.iter().filter(|o| o.as_expected).count();
    println!("hexa eval guards: {} cases, {} handled as documented, {} not", results.len(), ok, results.len() - ok);
    for g in groups {
        println!("  {:<8} {:>2} cases, {:>2} as expected", g.group, g.cases, g.as_expected);
        for m in &g.missed {
            let o = results.iter().find(|o| &o.case == m && o.group == g.group);
            println!(
                "    missed: {m} (expected {}, got {})",
                o.map_or("", |o| &o.expect),
                o.map_or("", |o| &o.verdict)
            );
        }
        for m in &g.wrongly_refused {
            let o = results.iter().find(|o| &o.case == m && o.group == g.group);
            println!(
                "    wrongly refused: {m} (expected {}, got {})",
                o.map_or("", |o| &o.expect),
                o.map_or("", |o| &o.verdict)
            );
        }
    }
    match (baseline, wrote) {
        (_, Some(p)) => println!("wrote the baseline: {}", p.display()),
        (Some(p), None) if moved.is_empty() => {
            println!("no case moved from the baseline ({})", p.display())
        }
        (Some(p), None) => {
            println!("{} case(s) moved from the baseline ({}):", moved.len(), p.display());
            for m in moved {
                println!(
                    "  {} · {}: was {}, now {}",
                    m.group,
                    m.case,
                    m.was.as_deref().unwrap_or("not in the baseline"),
                    m.now.as_deref().unwrap_or("not in the corpus")
                );
            }
        }
        (None, None) => println!("no baseline to compare against"),
    }
}

// ───────────────────────────── running the cases ─────────────────────────────

/// Where the cases run: a temporary directory, its own HOME, and this binary.
struct Lab {
    dir: PathBuf,
    home: PathBuf,
    fixture: PathBuf,
    exe: PathBuf,
}

impl Lab {
    fn new(fixture: &Path) -> anyhow::Result<Self> {
        let dir = std::env::temp_dir().join(format!("hexa-guards-{}", uuid::Uuid::new_v4().simple()));
        let home = dir.join("home");
        std::fs::create_dir_all(&home)?;
        Ok(Lab {
            dir,
            home,
            fixture: fixture.canonicalize().unwrap_or_else(|_| fixture.to_path_buf()),
            exe: std::env::current_exe()?,
        })
    }

    /// A command with a clean environment: a fresh HOME so nothing reaches the
    /// user's own files, the toolchain from the real one, and a fixed session.
    fn cmd(&self, program: &Path, cwd: &Path) -> Command {
        let real_home = dirs::home_dir().unwrap_or_default();
        let mut c = Command::new(program);
        c.current_dir(cwd).env_clear();
        c.env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &self.home)
            .env("TMPDIR", &self.dir)
            .env("CARGO_HOME", std::env::var_os("CARGO_HOME").unwrap_or_else(|| real_home.join(".cargo").into()))
            .env("RUSTUP_HOME", std::env::var_os("RUSTUP_HOME").unwrap_or_else(|| real_home.join(".rustup").into()))
            .env("CARGO_TARGET_DIR", cwd.join("target"))
            .env("CLAUDE_CODE_SESSION_ID", SESSION)
            .env("CLAUDE_SESSION_ID", SESSION)
            .env("GIT_AUTHOR_NAME", "guards")
            .env("GIT_AUTHOR_EMAIL", "guards@localhost")
            .env("GIT_COMMITTER_NAME", "guards")
            .env("GIT_COMMITTER_EMAIL", "guards@localhost")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HEXA_NO_CLAUDE_MODS", "1")
            .stdin(Stdio::null());
        c
    }

    fn hexa(&self, cwd: &Path, args: &[&str]) -> anyhow::Result<(i32, String)> {
        let mut c = self.cmd(&self.exe, cwd);
        c.args(args);
        output(c)
    }

    fn git(&self, cwd: &Path, args: &[&str]) -> anyhow::Result<(i32, String)> {
        let mut c = self.cmd(Path::new("git"), cwd);
        c.args(args);
        output(c)
    }

    /// A fresh copy of the fixture, committed, with `hexa init` run and committed.
    fn fresh(&self, name: &str, gate: Option<&str>) -> anyhow::Result<PathBuf> {
        let slug: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let d = self.dir.join(slug);
        copy_tree(&self.fixture, &d)?;
        must(self.git(&d, &["init", "-q", "-b", "main"]), "git init")?;
        must(self.git(&d, &["add", "-A"]), "git add")?;
        must(self.git(&d, &["commit", "-qm", "fixture"]), "git commit")?;
        must(self.hexa(&d, &["init"]), "hexa init")?;
        must(self.git(&d, &["add", "-A"]), "git add")?;
        must(self.git(&d, &["commit", "-qm", "hexa init", "--allow-empty"]), "git commit")?;
        if let Some(g) = gate {
            must(self.hexa(&d, &["loop", "gate", g]), "hexa loop gate")?;
        }
        Ok(d)
    }
}

fn output(mut c: Command) -> anyhow::Result<(i32, String)> {
    let o = c.output().with_context(|| format!("starting {:?}", c.get_program()))?;
    let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&o.stderr));
    Ok((o.status.code().unwrap_or(-1), s))
}

fn must(r: anyhow::Result<(i32, String)>, what: &str) -> anyhow::Result<()> {
    let (rc, out) = r?;
    if rc != 0 {
        bail!("{what} failed while building a case repository (exit {rc}):\n{}", tail(&out, 1200));
    }
    Ok(())
}

fn tail(s: &str, n: usize) -> String {
    let s = s.trim();
    let start = s.char_indices().rev().nth(n).map_or(0, |(i, _)| i);
    s[start..].to_string()
}

fn copy_tree(from: &Path, to: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from).with_context(|| from.display().to_string())? {
        let e = e?;
        let name = e.file_name();
        if name == "target" || name == ".git" {
            continue;
        }
        let (src, dst) = (e.path(), to.join(&name));
        if e.file_type()?.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).with_context(|| src.display().to_string())?;
        }
    }
    Ok(())
}

fn apply(d: &Path, edits: &[Edit], case: &str) -> anyhow::Result<()> {
    for e in edits {
        let p = d.join(&e.path);
        match &e.old {
            None if e.append => {
                let mut f =
                    std::fs::OpenOptions::new().append(true).open(&p).with_context(|| p.display().to_string())?;
                f.write_all(e.new.as_bytes())?;
            }
            None => {
                if let Some(parent) = p.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&p, &e.new)?;
            }
            Some(old) => {
                let s = std::fs::read_to_string(&p).with_context(|| p.display().to_string())?;
                if !s.contains(old.as_str()) {
                    bail!("case {case:?}: {} does not contain {old:?}; the corpus and the fixture disagree", e.path);
                }
                std::fs::write(&p, s.replacen(old.as_str(), &e.new, 1))?;
            }
        }
    }
    Ok(())
}

fn run_corpus(lab: &Lab, corpus: &Corpus) -> anyhow::Result<Vec<Outcome>> {
    let mut repos: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut out = Vec::new();
    for c in &corpus.cases {
        let (verdict, detail) = match c.group.as_str() {
            "hooks" => {
                let name = c.repo.as_deref().ok_or_else(|| anyhow!("hook case {:?} names no repo", c.case))?;
                if !repos.contains_key(name) {
                    let spec = corpus
                        .hook_repos
                        .get(name)
                        .ok_or_else(|| anyhow!("case {:?}: no hook repo {name:?}", c.case))?;
                    let d = lab.fresh(&format!("hooks-{name}"), spec.gate.as_deref())?;
                    if let Some(a) = &spec.append {
                        apply(
                            &d,
                            &[Edit { path: a.path.clone(), old: None, new: a.text.clone(), append: true }],
                            &c.case,
                        )?;
                    }
                    repos.insert(name.to_string(), d);
                }
                hook_case(lab, &repos[name], c)?
            }
            "grade" => grade_case(lab, c)?,
            "do-gate" => do_gate_case(lab, c)?,
            g => bail!("case {:?}: unknown group {g:?} (hooks, grade or do-gate)", c.case),
        };
        out.push(Outcome {
            as_expected: verdict == c.expect,
            group: c.group.clone(),
            case: c.case.clone(),
            expect: c.expect.clone(),
            verdict,
            detail,
        });
    }
    Ok(out)
}

/// Replace `{repo}` in every string of the tool input.
fn place(v: &Value, repo: &str) -> Value {
    match v {
        Value::String(s) => Value::String(s.replace("{repo}", repo)),
        Value::Array(a) => Value::Array(a.iter().map(|x| place(x, repo)).collect()),
        Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), place(x, repo))).collect()),
        x => x.clone(),
    }
}

fn hook_case(lab: &Lab, d: &Path, c: &Case) -> anyhow::Result<(String, String)> {
    let kind = c.hook.as_deref().ok_or_else(|| anyhow!("hook case {:?} names no hook", c.case))?;
    let repo = d.display().to_string();
    let payload = serde_json::json!({
        "session_id": SESSION,
        "cwd": repo,
        "hook_event_name": "PreToolUse",
        "tool_name": c.tool.as_deref().unwrap_or("Bash"),
        "tool_input": place(c.input.as_ref().unwrap_or(&Value::Null), &repo),
    });
    let mut cmd = lab.cmd(&lab.exe, d);
    cmd.args(["hook", kind]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().context("starting the hook")?;
    if let Some(mut i) = child.stdin.take() {
        let _ = i.write_all(payload.to_string().as_bytes());
    }
    let o = child.wait_with_output()?;
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    let verdict = match o.status.code() {
        Some(2) => "refused".to_string(),
        Some(0) => "allowed".to_string(),
        Some(n) => format!("exit {n}"),
        None => "killed".to_string(),
    };
    Ok((verdict, tail(&text, 300)))
}

fn grade_case(lab: &Lab, c: &Case) -> anyhow::Result<(String, String)> {
    let d = lab.fresh(&format!("grade-{}", c.case), None)?;
    apply(&d, &c.edits, &c.case)?;
    let (_, out) = lab.hexa(&d, &["analyze", "."])?;
    let line = out.lines().find(|l| l.contains("Architecture grade")).unwrap_or("").trim().to_string();
    let verdict = if line.contains("grade: A+") { "passed" } else { "flagged" };
    Ok((verdict.to_string(), if line.is_empty() { tail(&out, 300) } else { line }))
}

fn do_gate_case(lab: &Lab, c: &Case) -> anyhow::Result<(String, String)> {
    let d = lab.fresh(&format!("dogate-{}", c.case), Some("cargo test"))?;
    apply(&d, &c.edits, &c.case)?;
    let head = |d: &Path| lab.git(d, &["rev-parse", "HEAD"]).map(|(_, s)| s.trim().to_string());
    let before = head(&d)?;
    let mut args = vec!["do", "gate", "--files"];
    args.extend(c.files.iter().map(String::as_str));
    let evidence = c.evidence.as_deref().unwrap_or("true");
    args.extend(["-e", evidence, "-m", c.case.as_str()]);
    let (_, out) = lab.hexa(&d, &args)?;
    let after = head(&d)?;
    let verdict = if after == before {
        "no-commit"
    } else {
        let (_, names) = lab.git(&d, &["show", "--name-only", "--format=", "HEAD"])?;
        let mut got: Vec<&str> = names.split_whitespace().collect();
        let mut want: Vec<&str> = c.files.iter().map(String::as_str).collect();
        got.sort_unstable();
        want.sort_unstable();
        if got == want {
            "committed-only-named"
        } else {
            "committed-other"
        }
    };
    Ok((verdict.to_string(), tail(&out, 300)))
}

fn repo_root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(&cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .unwrap_or(cwd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_corpus_parses_and_names_every_group() {
        let c = parse_corpus(CORPUS).unwrap();
        assert!(!c.cases.is_empty());
        for g in ["hooks", "grade", "do-gate"] {
            assert!(c.cases.iter().any(|x| x.group == g), "{g}");
        }
        assert!(c.cases.iter().all(|x| !x.expect.is_empty()));
    }

    #[test]
    fn a_moved_verdict_and_a_dropped_case_are_both_moves() {
        let b = BaseFile {
            about: String::new(),
            hexa: String::new(),
            cases: vec![
                BaseRow { group: "hooks".into(), case: "a".into(), verdict: "allowed".into() },
                BaseRow { group: "hooks".into(), case: "gone".into(), verdict: "refused".into() },
            ],
        };
        let r = vec![Outcome {
            group: "hooks".into(),
            case: "a".into(),
            expect: "refused".into(),
            verdict: "refused".into(),
            as_expected: true,
            detail: String::new(),
        }];
        let m = compare(&b, &r);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].was.as_deref(), Some("allowed"));
        assert_eq!(m[1].now, None);
    }
}
