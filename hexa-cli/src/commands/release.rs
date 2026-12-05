//! `hexa release` (ADR-2612031602): a release is the set of ADRs that name it
//! in a `**Release:**` line, and it ships when they are done. `scope` and
//! `defer` are the person's; `status` and `check` read, and write nothing.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use clap::Subcommand;
use hexa_core::ports::release_scope::{
    open_release, parse_version, release_of, scope, unscheduled_plans, ReleaseScope, ScopedAdr, Version, WorkplanFacts,
};
use serde_json::Value;

#[derive(Subcommand, Debug)]
pub enum ReleaseAction {
    /// Where a release stands: done, open (each with the command that closes it) and deferred. With no version, the open release
    Status {
        /// The version (MAJOR.MINOR.PATCH, as 26.12.3 or 0.2.0); the open release when left out
        version: Option<String>,
        #[arg(long)]
        json: bool,
        /// List the accepted ADRs and the workplans no release holds
        #[arg(long)]
        unscheduled: bool,
    },
    /// The stopping point: exit 1 while anything in the release is open (scripts/release.sh runs it first)
    Check {
        /// The version (MAJOR.MINOR.PATCH, as 26.12.3 or 0.2.0); the open release when left out
        version: Option<String>,
    },
    /// Put an unscheduled ADR in a release (the person's step)
    Scope {
        adr: String,
        /// The version (MAJOR.MINOR.PATCH, as 26.12.3 or 0.2.0), above the newest release tag
        version: String,
    },
    /// Move an ADR to a later release, with a dated note naming who and why (the person's step)
    Defer {
        adr: String,
        /// The version (MAJOR.MINOR.PATCH, as 26.12.3 or 0.2.0), above the newest release tag
        version: String,
        #[arg(long)]
        reason: String,
        /// Who defers it (default: git user.name)
        #[arg(long)]
        by: Option<String>,
    },
}

/// One ADR file as this verb reads it.
struct AdrFile {
    path: PathBuf,
    id: String,
    title: String,
    status: String,
    text: String,
}

fn root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    std::process::Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .current_dir(&cwd)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .unwrap_or(cwd)
}

fn adr_files(root: &Path) -> anyhow::Result<Vec<AdrFile>> {
    let dir = root.join("docs/adrs");
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(&dir) else { return Ok(out) };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md")).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        let Some(id) = adr_id(&name) else { continue };
        let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
        let title = text
            .lines()
            .find_map(|l| l.strip_prefix("# "))
            .map(|t| t.split_once(": ").map(|(_, r)| r).unwrap_or(t).trim().to_string())
            .unwrap_or_default();
        let status = text
            .lines()
            .find_map(|l| l.strip_prefix("**Status:**"))
            .and_then(|s| s.split_whitespace().next())
            .unwrap_or("")
            .to_ascii_lowercase();
        out.push(AdrFile { path, id, title, status, text });
    }
    Ok(out)
}

/// `ADR-<digits>` from the start of a file name.
fn adr_id(name: &str) -> Option<String> {
    let rest = name.strip_prefix("ADR-")?;
    let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!n.is_empty()).then(|| format!("ADR-{n}"))
}

/// The releases an ADR was deferred from, by its `Deferred from <v> to <w>` notes.
fn deferred_from(text: &str) -> Vec<Version> {
    text.lines()
        .filter(|l| l.trim_start().starts_with('>'))
        .filter_map(|l| l.split_once("Deferred from ").and_then(|(_, r)| r.split_whitespace().next()).and_then(parse_version))
        .collect()
}

fn latest_tag(root: &Path) -> Option<Version> {
    let o = std::process::Command::new("git").args(["tag", "--list"]).current_dir(root).output().ok()?;
    String::from_utf8_lossy(&o.stdout).lines().filter_map(parse_version).max()
}

/// What a `--release` argument on an `hexa adr` verb names: one version
/// (`open` resolves to the open release), or ADRs that name none.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Wanted {
    Version(Version),
    Unscheduled,
}

impl Wanted {
    /// Whether the ADR with this text is in what was asked for. A
    /// `**Release:**` line that names no version is in no release.
    pub(crate) fn holds(&self, adr_text: &str) -> bool {
        match self {
            Wanted::Version(v) => release_of(adr_text).as_ref() == Some(v),
            Wanted::Unscheduled => release_of(adr_text).is_none(),
        }
    }
}

/// Read a `--release` argument in the project at `dir`: a version (MAJOR.MINOR.PATCH),
/// `open`, or `unscheduled`. `open` with no release open is refused.
pub(crate) fn wanted(dir: &Path, arg: &str) -> anyhow::Result<Wanted> {
    match arg.trim() {
        "unscheduled" | "none" => Ok(Wanted::Unscheduled),
        "open" => {
            let mut named: Vec<Version> = adr_files(dir)?.iter().filter_map(|a| release_of(&a.text)).collect();
            named.sort();
            named.dedup();
            open_release(&named, latest_tag(dir).as_ref())
                .map(Wanted::Version)
                .with_context(|| "no release is open: no ADR names a version above the newest tag (`hexa release scope <ADR> <V>`)")
        }
        s => parse_version(s)
            .map(Wanted::Version)
            .with_context(|| format!("--release {s}: expected a version (MAJOR.MINOR.PATCH), `open` or `unscheduled`")),
    }
}

/// The release an ADR's text names, for display: the version, `—` for none.
pub(crate) fn shown(adr_text: &str) -> String {
    release_of(adr_text).map(|v| v.to_string()).unwrap_or_else(|| "\u{2014}".into())
}

/// `version`, when an ADR may still be put in it: above the newest tag.
pub(crate) fn schedulable(dir: &Path, version: &str) -> anyhow::Result<Version> {
    let v = parse_version(version).with_context(|| format!("{version} is not a release version (MAJOR.MINOR.PATCH)"))?;
    if let Some(t) = latest_tag(dir) {
        if v <= t {
            bail!("release {v} is at or below the newest release tag {t}: it has shipped; name a later one");
        }
    }
    Ok(v)
}

/// Set the ADR at `path` into release `version`, refused at or below the
/// newest tag: `hexa adr accept --release`.
pub(crate) fn schedule(dir: &Path, path: &Path, version: &str) -> anyhow::Result<Version> {
    let v = schedulable(dir, version)?;
    let text = std::fs::read_to_string(path)?;
    std::fs::write(path, insert_release(&text, &v, None))?;
    Ok(v)
}

/// The board's built state per ADR, from `hexa adr board --json`. `None`
/// when the board cannot be read: every ADR not Completed is then open, with
/// that said, never quietly done.
fn board(root: &Path) -> Option<std::collections::HashMap<String, (String, u64, u64)>> {
    let exe = std::env::current_exe().ok()?;
    let o = std::process::Command::new(exe).args(["adr", "board", "--json"]).current_dir(root).env("NO_COLOR", "1").output().ok()?;
    let text = String::from_utf8_lossy(&o.stdout);
    let json: String = text.lines().skip_while(|l| !l.starts_with('{')).collect::<Vec<_>>().join("\n");
    let v: Value = serde_json::from_str(&json).ok()?;
    Some(
        v["adrs"]
            .as_array()?
            .iter()
            .map(|a| {
                (
                    a["id"].as_str().unwrap_or("").to_string(),
                    (
                        a["state"].as_str().unwrap_or("").to_string(),
                        a["units"]["done"].as_u64().unwrap_or(0),
                        a["units"]["total"].as_u64().unwrap_or(0),
                    ),
                )
            })
            .collect(),
    )
}

/// The crate a test file is in, relative to `root`: the nearest directory
/// above it with a Cargo.toml that is a package. `.` for the root package.
fn crate_dir(root: &Path, file: &str) -> Option<String> {
    let mut dir = Path::new(file).parent();
    loop {
        let d = dir.unwrap_or(Path::new(""));
        let toml = std::fs::read_to_string(root.join(d).join("Cargo.toml")).unwrap_or_default();
        if toml.contains("[package]") {
            let s = d.to_string_lossy().to_string();
            return Some(if s.is_empty() { ".".into() } else { s });
        }
        dir = d.parent();
        if d.as_os_str().is_empty() {
            return None;
        }
    }
}

/// What an ADR not Completed still lacks, and the command for the first of it.
fn missing(root: &Path, a: &AdrFile, board: Option<&std::collections::HashMap<String, (String, u64, u64)>>) -> (Vec<String>, String) {
    let id = &a.id;
    if a.status == "proposed" {
        return (vec!["not accepted".into()], format!("hexa adr accept {id} -r \"<why>\""));
    }
    if a.status != "accepted" {
        return (vec![format!("status is {}", if a.status.is_empty() { "unreadable" } else { &a.status })], format!("hexa adr search {id}"));
    }
    let mut miss = Vec::new();
    let mut next = None;
    let spec_path = root.join(format!("docs/specs/{id}.json"));
    match std::fs::read_to_string(&spec_path).ok().and_then(|t| serde_json::from_str::<hexa_core::ports::spec::Spec>(&t).ok()) {
        None => {
            miss.push("no spec".into());
            next.get_or_insert(format!("hexa spec draft {id}"));
        }
        Some(spec) => {
            if let Err(e) = hexa_exec::spec_author::acceptance_holds(&spec) {
                miss.push(format!("spec {}", e.split(':').next().unwrap_or("not accepted")));
                next.get_or_insert(format!("hexa spec accept {id}"));
            }
            let pending: Vec<&str> = spec.specs.iter().filter(|s| s.test.is_none()).map(|s| s.id.as_str()).collect();
            if !pending.is_empty() {
                miss.push(format!("{} of {} scenarios have no test", pending.len(), spec.specs.len()));
                // The pending ones are written apart (`--only`, a new file), so
                // a sealed file is never regenerated. hexa writes Rust tests
                // only: for any other, the person or agent writes them.
                let files: Vec<&str> = spec.specs.iter().filter_map(|s| s.test.as_deref()).filter_map(|t| t.split("::").next()).collect();
                let rust = files.iter().all(|f| f.ends_with(".rs"));
                let krate = files.first().and_then(|f| crate_dir(root, f)).or_else(|| (files.is_empty()).then(|| crate_dir(root, "x")).flatten());
                match (rust, krate) {
                    (true, Some(k)) => {
                        next.get_or_insert(format!("hexa spec tests {id} --crate {k} --only {}", pending.join(",")));
                    }
                    _ => {
                        miss.push(format!(
                            "write a failing test for {} beside {}, commit it with `hexa do gate --expect-red`, bind it with `hexa spec red {id} <commit> --test <scenario>=<file>::<name>`",
                            pending.join(", "),
                            files.first().map(|f| f.rsplit_once('/').map(|(d, _)| d).unwrap_or(".")).unwrap_or("its tests")
                        ));
                        next.get_or_insert(String::new());
                    }
                }
            }
        }
    }
    match board.and_then(|b| b.get(id)) {
        None if board.is_none() => miss.push("the board could not be read (`hexa adr board`)".into()),
        Some((state, done, total)) if state != "built" => {
            miss.push(format!("built {done} of {total}"));
            // Every scenario has its test: a full pass writes the Built line.
            next.get_or_insert(format!("hexa spec verify {id} --built"));
        }
        _ => {}
    }
    let next = next.unwrap_or_else(|| format!("hexa spec verify {id}"));
    (miss, next)
}

struct Read {
    root: PathBuf,
    adrs: Vec<AdrFile>,
    scoped: Vec<ScopedAdr>,
    plans: Vec<WorkplanFacts>,
    tag: Option<Version>,
    /// ADRs the board reads as built; empty when it was not read.
    built: std::collections::HashSet<String>,
    /// The board's (state, done, total) per ADR; empty when it was not read.
    units: std::collections::HashMap<String, (String, u64, u64)>,
}

/// An open ADR's counts: its spec's scenarios and how many have a test, and
/// the board's built units (ADR-2612041155 §8). Zeros where nothing is known.
fn progress(r: &Read, id: &str) -> Value {
    let spec = std::fs::read_to_string(r.root.join(format!("docs/specs/{id}.json")))
        .ok()
        .and_then(|t| serde_json::from_str::<hexa_core::ports::spec::Spec>(&t).ok());
    let (scenarios, tested) = spec.map(|s| (s.specs.len(), s.specs.iter().filter(|x| x.test.is_some()).count())).unwrap_or((0, 0));
    let (done, total) = r.units.get(id).map(|(_, d, t)| (*d, *t)).unwrap_or((0, 0));
    serde_json::json!({"scenarios": scenarios, "tested": tested, "built_done": done, "built_total": total})
}

/// When the tag `v<version>` was made: the tagger's date for an annotated
/// tag, else its commit's, as RFC 3339.
fn tag_time(root: &Path, v: &Version) -> Option<String> {
    let o = std::process::Command::new("git")
        .args(["for-each-ref", "--format=%(creatordate:iso-strict)", &format!("refs/tags/v{v}")])
        .current_dir(root)
        .output()
        .ok()?;
    let t = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (!t.is_empty()).then_some(t)
}

fn read_all() -> anyhow::Result<Read> {
    read_at(root())
}

/// The open release's scope, for `hexa go`, `hexa status` and `hexa finish`
/// (§7). `None` when no ADR names a version above the newest tag, or the
/// ADRs cannot be read.
pub(crate) fn open_scope(dir: &Path) -> Option<ReleaseScope> {
    let r = read_at(dir.to_path_buf()).ok()?;
    let v = open_release(&named(&r), r.tag.as_ref())?;
    Some(scope(&v, &r.scoped, &r.plans))
}

/// What the supervisor reads about releases in the checkout `dir` (§6):
/// each ADR's release, the open one, and whether it is done.
pub(crate) fn supervisor_view(dir: &Path) -> anyhow::Result<hexa_core::ports::supervisor::ReleaseView> {
    let r = read_at(dir.to_path_buf())?;
    let open = open_release(&named(&r), r.tag.as_ref());
    let open_done = open.is_some_and(|v| {
        let s = scope(&v, &r.scoped, &r.plans);
        s.open.is_empty() && !s.done.is_empty()
    });
    Ok(hexa_core::ports::supervisor::ReleaseView {
        release_of: r.scoped.iter().map(|a| (a.id.clone(), a.release)).collect(),
        open,
        open_done,
    })
}

/// `<v>: <done>/<total> done`.
pub(crate) fn count_line(s: &ReleaseScope) -> String {
    format!("{}: {}/{} done", s.release, s.done.len(), s.done.len() + s.open.len())
}

fn read_at(root: PathBuf) -> anyhow::Result<Read> {
    let adrs = adr_files(&root)?;
    let board = board(&root);
    let built = board.iter().flatten().filter(|(_, (s, _, _))| s == "built").map(|(id, _)| id.clone()).collect();
    let scoped = adrs
        .iter()
        .map(|a| {
            let done_status = a.status == "completed";
            let (miss, next) = if done_status { (Vec::new(), String::new()) } else { missing(&root, a, board.as_ref()) };
            ScopedAdr {
                id: a.id.clone(),
                title: a.title.clone(),
                release: release_of(&a.text),
                done: done_status || miss.is_empty(),
                missing: miss,
                next,
                deferred_from: deferred_from(&a.text),
            }
        })
        .collect();
    let plans = workplans(&root)?;
    let tag = latest_tag(&root);
    let units = board.unwrap_or_default();
    Ok(Read { root, adrs, scoped, plans, tag, built, units })
}

fn workplans(root: &Path) -> anyhow::Result<Vec<WorkplanFacts>> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(root.join("docs/workplans")) else { return Ok(out) };
    let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    paths.sort();
    for p in paths {
        let text = std::fs::read_to_string(&p)?;
        let v: Value = serde_json::from_str(&text).with_context(|| format!("{} is not a workplan", p.display()))?;
        let id = v["id"].as_str().map(str::to_string).unwrap_or_else(|| p.file_stem().unwrap_or_default().to_string_lossy().to_string());
        let open_phases = v["phases"]
            .as_array()
            .map(|ps| {
                ps.iter()
                    .filter(|ph| !matches!(ph["status"].as_str(), Some("done" | "completed")))
                    .map(|ph| ph["id"].as_str().unwrap_or("?").to_string())
                    .collect()
            })
            .unwrap_or_default();
        out.push(WorkplanFacts { id, adr: v["adr"].as_str().map(str::to_string), open_phases });
    }
    Ok(out)
}

fn named(r: &Read) -> Vec<Version> {
    let mut v: Vec<Version> = r.scoped.iter().filter_map(|a| a.release).collect();
    v.sort();
    v.dedup();
    v
}

/// The version asked for, or the open release.
fn which(r: &Read, version: Option<&str>) -> anyhow::Result<Option<Version>> {
    match version {
        Some(s) => {
            let v = parse_version(s).with_context(|| format!("{s} is not a release version (MAJOR.MINOR.PATCH)"))?;
            if !named(r).contains(&v) {
                bail!("no ADR names release {v}: `hexa release scope <ADR> {v}` puts one in it");
            }
            Ok(Some(v))
        }
        None => Ok(open_release(&named(r), r.tag.as_ref())),
    }
}

fn next_after(v: &Version) -> Version {
    Version { patch: v.patch + 1, ..*v }
}

fn unscheduled_adrs(r: &Read) -> Vec<&ScopedAdr> {
    r.scoped
        .iter()
        .zip(&r.adrs)
        .filter(|(s, a)| s.release.is_none() && a.status == "accepted" && !r.built.contains(&s.id))
        .map(|(s, _)| s)
        .collect()
}

fn print_scope(s: &ReleaseScope, r: &Read, open: bool) {
    let total = s.done.len() + s.open.len();
    let tag = if open { " (the open release)" } else { "" };
    println!("⬡ release {}{tag}: {}/{} done", s.release, s.done.len(), total);
    let title = |id: &str| r.scoped.iter().find(|a| a.id == id).map(|a| a.title.clone()).unwrap_or_default();
    for id in &s.done {
        println!("  ✓ {id}  {}", title(id));
    }
    for o in &s.open {
        println!("  ○ {}  {}", o.adr, o.title);
        println!("      missing: {}", o.missing.join("; "));
        if o.command.is_empty() {
            println!("      next: by hand, as missing says");
        } else {
            println!("      next: {}", o.command);
        }
    }
    for id in &s.deferred {
        let to = r.scoped.iter().find(|a| &a.id == id).and_then(|a| a.release).map(|v| v.to_string()).unwrap_or_else(|| "unscheduled".into());
        println!("  ↷ {id}  {} (deferred to {to})", title(id));
    }
}

pub fn run(action: ReleaseAction) -> anyhow::Result<()> {
    match action {
        ReleaseAction::Status { version, json, unscheduled } => {
            let r = read_all()?;
            let v = which(&r, version.as_deref())?;
            let un_adrs = unscheduled_adrs(&r);
            let un_plans = unscheduled_plans(&r.scoped, &r.plans);
            let open = open_release(&named(&r), r.tag.as_ref());
            if json {
                let s = v.map(|v| scope(&v, &r.scoped, &r.plans));
                let mut j = match &s {
                    Some(s) => serde_json::to_value(s)?,
                    None => serde_json::json!({"release": null, "done": [], "open": [], "deferred": []}),
                };
                j["version"] = Value::from(v.map(|v| v.to_string()));
                j["is_open"] = Value::from(v.is_some() && v == open);
                j["latest_tag"] = Value::from(r.tag.map(|t| t.to_string()));
                j["unscheduled_adrs"] = serde_json::json!(un_adrs.iter().map(|a| serde_json::json!({"adr": a.id, "title": a.title})).collect::<Vec<_>>());
                j["unscheduled_workplans"] = serde_json::json!(un_plans);
                let title = |id: &str| r.scoped.iter().find(|a| a.id == id).map(|a| a.title.clone()).unwrap_or_default();
                if let Some(sc) = &s {
                    j["done_items"] = serde_json::json!(sc.done.iter().map(|id| serde_json::json!({"adr": id, "title": title(id)})).collect::<Vec<_>>());
                    j["deferred_items"] = serde_json::json!(sc
                        .deferred
                        .iter()
                        .map(|id| serde_json::json!({"adr": id, "title": title(id), "to": r.scoped.iter().find(|a| &a.id == id).and_then(|a| a.release).map(|v| v.to_string())}))
                        .collect::<Vec<_>>());
                    j["next_version"] = Value::from(next_after(&sc.release).to_string());
                }
                // Counts, for a gauge (ADR-2612041155 §8): each open ADR's
                // scenarios and how many have a test, and its built units.
                if let Some(open) = j["open"].as_array_mut() {
                    for o in open {
                        let id = o["adr"].as_str().unwrap_or_default().to_string();
                        o["progress"] = progress(&r, &id);
                    }
                }
                j["latest_tag_at"] = Value::from(r.tag.and_then(|t| tag_time(&r.root, &t)));
                j["later"] = serde_json::json!(named(&r).into_iter().filter(|n| Some(*n) > v && r.tag.is_none_or(|t| *n > t)).map(|n| n.to_string()).collect::<Vec<_>>());
                println!("{}", serde_json::to_string(&j)?);
                return Ok(());
            }
            match v {
                Some(v) => print_scope(&scope(&v, &r.scoped, &r.plans), &r, Some(v) == open),
                None => println!(
                    "⬡ no release is open: no ADR names a version above {}. `hexa release scope <ADR> <MAJOR.MINOR.PATCH>` starts one",
                    r.tag.map(|t| t.to_string()).unwrap_or_else(|| "the newest tag (none yet)".into())
                ),
            }
            if unscheduled {
                println!("  accepted, unbuilt and unscheduled ADRs ({}):", un_adrs.len());
                for a in &un_adrs {
                    println!("    {}  {}", a.id, a.title);
                }
                println!("  unscheduled workplans ({}):", un_plans.len());
                for p in &un_plans {
                    println!("    {p}");
                }
            } else if !un_adrs.is_empty() || !un_plans.is_empty() {
                println!(
                    "  {} accepted unbuilt ADR(s) and {} workplan(s) are in no release: `hexa release status --unscheduled`",
                    un_adrs.len(),
                    un_plans.len()
                );
            }
            Ok(())
        }
        ReleaseAction::Check { version } => {
            let r = read_all()?;
            let v = match version.as_deref() {
                Some(s) => {
                    let v = parse_version(s).with_context(|| format!("{s} is not a release version (MAJOR.MINOR.PATCH)"))?;
                    if !named(&r).contains(&v) {
                        eprintln!("✗ release {v} holds nothing: no ADR names it, and an empty release is not a stopping point");
                        std::process::exit(1);
                    }
                    v
                }
                None => match open_release(&named(&r), r.tag.as_ref()) {
                    Some(v) => v,
                    None => {
                        eprintln!("✗ no release is open: no ADR names a version above the newest tag");
                        std::process::exit(1);
                    }
                },
            };
            let s = scope(&v, &r.scoped, &r.plans);
            if s.open.is_empty() {
                println!("✓ release {v}: {} of {} done, nothing open. Tag it with scripts/release.sh {v}", s.done.len(), s.done.len());
                return Ok(());
            }
            eprintln!("✗ release {v}: {} open of {}", s.open.len(), s.open.len() + s.done.len());
            for o in &s.open {
                eprintln!("  ○ {}  {}: {}", o.adr, o.title, o.missing.join("; "));
                if !o.command.is_empty() {
                    eprintln!("      close: {}", o.command);
                }
                eprintln!("      or defer: hexa release defer {} {} --reason \"<why>\"", o.adr, next_after(&v));
            }
            std::process::exit(1);
        }
        ReleaseAction::Scope { adr, version } => {
            let r = read_all()?;
            let v = above_tag(&r, &version)?;
            let a = find(&r, &adr)?;
            if let Some(cur) = release_of(&a.text) {
                bail!("{} is already in release {cur}: `hexa release defer {} {v} --reason \"<why>\"` moves it", a.id, a.id);
            }
            let text = insert_release(&a.text, &v, None);
            std::fs::write(&a.path, text)?;
            println!("✓ {} is in release {v} ({})", a.id, rel(&r.root, &a.path));
            Ok(())
        }
        ReleaseAction::Defer { adr, version, reason, by } => {
            if reason.trim().is_empty() {
                bail!("--reason is required: say why it moves");
            }
            let r = read_all()?;
            let v = above_tag(&r, &version)?;
            let a = find(&r, &adr)?;
            let Some(cur) = release_of(&a.text) else {
                bail!("{} is in no release: `hexa release scope {} {v}` puts it in one", a.id, a.id);
            };
            if cur == v {
                bail!("{} is already in release {v}", a.id);
            }
            let by = by.unwrap_or_else(git_user);
            let note = format!("> {} Deferred from {cur} to {v} by {by}: {}", chrono::Local::now().format("%Y-%m-%d"), reason.trim());
            let text = insert_release(&a.text, &v, Some(&note));
            std::fs::write(&a.path, text)?;
            println!("✓ {} moved from release {cur} to {v} ({})", a.id, rel(&r.root, &a.path));
            Ok(())
        }
    }
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).display().to_string()
}

fn git_user() -> String {
    std::process::Command::new("git")
        .args(["config", "user.name"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

fn above_tag(r: &Read, s: &str) -> anyhow::Result<Version> {
    let v = parse_version(s).with_context(|| format!("{s} is not a release version (MAJOR.MINOR.PATCH)"))?;
    if let Some(t) = r.tag {
        if v <= t {
            bail!("release {v} is at or below the newest release tag {t}: it has shipped; name a later one");
        }
    }
    Ok(v)
}

fn find<'a>(r: &'a Read, adr: &str) -> anyhow::Result<&'a AdrFile> {
    let want = adr_id(adr).unwrap_or_else(|| adr.to_string());
    r.adrs.iter().find(|a| a.id == want).with_context(|| format!("no ADR with id {want} under docs/adrs/"))
}

/// The ADR text with its `**Release:**` line set to `v` (replacing one at the
/// margin, else after `**Date:**`, else after `**Status:**`), and `note` under it.
fn insert_release(text: &str, v: &Version, note: Option<&str>) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let line = format!("**Release:** {v}");
    let at = if let Some(i) = lines.iter().position(|l| l.starts_with("**Release:**")) {
        lines[i] = line;
        i
    } else {
        let anchor = lines
            .iter()
            .position(|l| l.starts_with("**Date:**"))
            .or_else(|| lines.iter().position(|l| l.starts_with("**Status:**")))
            .unwrap_or(0);
        // After the anchor's own dated notes.
        let mut i = anchor + 1;
        while i < lines.len() && lines[i].starts_with("> ") {
            i += 1;
        }
        lines.insert(i, line);
        i
    };
    if let Some(n) = note {
        let mut i = at + 1;
        while i < lines.len() && lines[i].starts_with("> ") {
            i += 1;
        }
        lines.insert(i, n.to_string());
    }
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defer_replaces_the_line_and_notes_it_under_the_line() {
        let t = "# ADR-1: X\n\n**Status:** Accepted\n**Date:** 2026-12-03\n**Release:** 26.12.2\n> 2026-12-03 Scoped.\n**Drivers:** d\n";
        let v = Version { major: 26, minor: 12, patch: 3 };
        let out = insert_release(t, &v, Some("> 2026-12-04 Deferred from 26.12.2 to 26.12.3 by G: later"));
        assert_eq!(release_of(&out), Some(v));
        assert_eq!(deferred_from(&out), vec![Version { major: 26, minor: 12, patch: 2 }]);
        assert!(out.contains("> 2026-12-03 Scoped.\n> 2026-12-04 Deferred"), "{out}");
        assert!(out.ends_with("**Drivers:** d\n"), "{out}");
    }

    #[test]
    fn scope_goes_after_the_date_and_its_notes() {
        let t = "# ADR-1: X\n\n**Status:** Accepted\n> accepted note\n**Date:** 2026-12-03\n**Drivers:** d\n";
        let out = insert_release(t, &Version { major: 26, minor: 12, patch: 2 }, None);
        assert!(out.contains("**Date:** 2026-12-03\n**Release:** 26.12.2\n**Drivers:**"), "{out}");
    }
}
