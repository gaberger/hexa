//! `hexa plan add` — one task of an accepted ADR into a plan, through a verb
//! (ADR-2612011643 §6).
//!
//! Every check runs before anything is written, and `--dry-run` runs them all
//! and writes nothing. A refusal is an object with `code`, `message`, `hint`,
//! `field` and `retryable`, exits 1, and leaves the plan byte-identical. The
//! write is the ledger's: an exclusive advisory lock, then a temp file renamed
//! over the plan.
//!
//! The helpers `plan ready` shares (the project root, an ADR's status, a
//! spec's acceptance, the plan's tasks) live here too.

use std::collections::BTreeSet;
use std::io::IsTerminal;
use std::path::{Component, Path, PathBuf};

use hexa_core::ports::ledger::covers;
use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::commands::task_ledger;

// ── the refusal ──────────────────────────────────────────────────────────────

/// What went wrong, in the shape an agent can act on without guessing: every
/// field is always present in the JSON form.
#[derive(Debug, Clone, Serialize)]
pub(super) struct PlanError {
    /// Stable machine name, such as `adr_not_accepted` or `task_duplicate`.
    pub(super) code: String,
    pub(super) message: String,
    /// The next step, as a sentence a model can follow.
    pub(super) hint: String,
    /// The argument that caused it (`adr`, `task`, `deps`, `files`, `gate`, `plan`).
    pub(super) field: Option<String>,
    /// Whether the same call may succeed later without a change of arguments.
    pub(super) retryable: bool,
}

impl PlanError {
    pub(super) fn new(
        code: &str,
        message: impl Into<String>,
        hint: impl Into<String>,
        field: Option<&str>,
        retryable: bool,
    ) -> Self {
        PlanError {
            code: code.to_string(),
            message: message.into(),
            hint: hint.into(),
            field: field.map(str::to_string),
            retryable,
        }
    }
}

/// JSON when asked, and whenever stdout is not a terminal (ADR-2611051850 §7).
pub(super) fn want_json(flag: bool) -> bool {
    flag || !std::io::stdout().is_terminal()
}

/// Print the result or the refusal. A refusal exits 1; in JSON mode it is the
/// only thing printed.
pub(super) fn finish(
    r: Result<Value, PlanError>,
    json: bool,
    render: fn(&Value) -> String,
) -> anyhow::Result<()> {
    match r {
        Ok(v) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                print!("{}", render(&v));
            }
            Ok(())
        }
        Err(e) => {
            if json {
                let mut v = serde_json::to_value(&e)?;
                v["ok"] = json!(false);
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                eprintln!("\u{2717} {}\n  hint: {}", e.message, e.hint);
                eprintln!(
                    "  code: {}  field: {}  retryable: {}",
                    e.code,
                    e.field.as_deref().unwrap_or("-"),
                    e.retryable
                );
            }
            crate::commands::events::exit(1);
        }
    }
}

// ── the project, its ADRs and specs ──────────────────────────────────────────

const ADR_DIRS: [&str; 2] = ["docs/adrs", "docs/adr"];

fn git_out(dir: &Path, args: &[&str]) -> Option<String> {
    let o = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !s.is_empty()).then_some(s)
}

/// The checkout `cwd` is in (its ADRs, specs and files), else `cwd`.
pub(super) fn project_root(cwd: &Path) -> PathBuf {
    git_out(cwd, &["rev-parse", "--show-toplevel"])
        .map(PathBuf::from)
        .unwrap_or_else(|| cwd.to_path_buf())
}

/// The plan argument as a path: absolute as given, else under `cwd`.
pub(super) fn plan_path(cwd: &Path, arg: &str) -> PathBuf {
    let p = PathBuf::from(arg);
    if p.is_absolute() {
        p
    } else {
        cwd.join(p)
    }
}

/// `ADR-…` from a full id or bare digits.
pub(super) fn normalise_adr(id: &str) -> String {
    let id = id.trim();
    if id.starts_with("ADR-") {
        id.to_string()
    } else {
        format!("ADR-{id}")
    }
}

/// The id is the filename up to the slug: `ADR-<10 digits>` or the whole stem.
fn adr_id_of(stem: &str) -> String {
    let digits: String = stem
        .trim_start_matches("ADR-")
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if digits.len() == 10 {
        format!("ADR-{digits}")
    } else {
        stem.to_string()
    }
}

fn status_of(text: &str) -> String {
    text.lines()
        .find_map(|l| l.trim_start().strip_prefix("**Status:**"))
        .and_then(|s| s.split_whitespace().next())
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// One ADR as the plan verbs see it.
pub(super) struct AdrInfo {
    pub(super) id: String,
    pub(super) path: PathBuf,
    /// Lowercase first word of `**Status:**`.
    pub(super) status: String,
}

impl AdrInfo {
    /// Accepted and Completed decisions bind; the rest may not be planned.
    pub(super) fn accepted(&self) -> bool {
        matches!(self.status.as_str(), "accepted" | "completed")
    }
}

/// The ADR with this id in `docs/adrs/` (or `docs/adr/`), if there is one.
pub(super) fn find_adr(root: &Path, id: &str) -> Option<AdrInfo> {
    let id = normalise_adr(id);
    for dir in ADR_DIRS {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            if p.extension().is_none_or(|x| x != "md") {
                continue;
            }
            let Some(stem) = p.file_stem().map(|s| s.to_string_lossy().to_string()) else {
                continue;
            };
            if !stem.starts_with("ADR-") || adr_id_of(&stem) != id {
                continue;
            }
            let status = status_of(&std::fs::read_to_string(&p).unwrap_or_default());
            return Some(AdrInfo {
                id: id.clone(),
                path: p,
                status,
            });
        }
    }
    None
}

/// Where an ADR's spec may be kept, in the order `hexa spec` looks.
fn spec_homes(root: &Path, id: &str) -> [PathBuf; 4] {
    [
        root.join("docs/specs").join(format!("{id}.json")),
        root.join(".hexa/specs").join(format!("{id}.json")),
        root.join("docs/adr").join(format!("{id}.spec.json")),
        root.join("docs/adrs").join(format!("{id}.spec.json")),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SpecState {
    /// The ADR has no spec (or only a retired one).
    Absent,
    Accepted,
    NotAccepted,
}

/// A spec is accepted when it carries an `accepted` record, or says so in
/// `status`.
fn spec_accepted(v: &Value) -> bool {
    v.get("accepted").is_some_and(|a| a.is_object())
        || matches!(
            v.get("status").and_then(Value::as_str),
            Some("accepted") | Some("sealed")
        )
}

/// Whether the ADR's spec, if it has one, is accepted. A spec that cannot be
/// read is not accepted: hexa will not guess that a person approved it.
pub(super) fn spec_state(root: &Path, id: &str) -> SpecState {
    let id = normalise_adr(id);
    let Some(path) = spec_homes(root, &id).into_iter().find(|p| p.exists()) else {
        return SpecState::Absent;
    };
    let Ok(v) = std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()))
    else {
        return SpecState::NotAccepted;
    };
    if v.get("retired").is_some() {
        SpecState::Absent
    } else if spec_accepted(&v) {
        SpecState::Accepted
    } else {
        SpecState::NotAccepted
    }
}

/// The paths a spec lists when it is sealed: its `sealed` map's keys, its
/// `files`, and its `tests` (strings or objects with `path` or `file`).
fn listed_by_sealed_spec(v: &Value) -> Vec<String> {
    let sealed = match v.get("sealed") {
        Some(Value::Bool(b)) => *b,
        Some(Value::Object(m)) => !m.is_empty(),
        _ => false,
    };
    if !sealed || v.get("retired").is_some() {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    if let Some(m) = v.get("sealed").and_then(Value::as_object) {
        out.extend(m.keys().cloned());
    }
    if let Some(a) = v.get("files").and_then(Value::as_array) {
        out.extend(a.iter().filter_map(Value::as_str).map(str::to_string));
    }
    if let Some(a) = v.get("tests").and_then(Value::as_array) {
        for t in a {
            match t {
                Value::String(s) => out.push(s.clone()),
                Value::Object(m) => {
                    if let Some(s) = m
                        .get("path")
                        .or_else(|| m.get("file"))
                        .and_then(Value::as_str)
                    {
                        out.push(s.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// Every path a sealed spec lists: the ledger's set (HEAD's `docs/specs`
/// seals, as `hexa agent register` refuses them) and every sealed spec in the
/// working tree's `docs/specs/` and `.hexa/specs/`. Repo-relative.
pub(super) fn sealed_files(root: &Path, cwd: &Path) -> Vec<String> {
    let mut out: BTreeSet<String> = task_ledger::sealed(cwd).into_iter().collect();
    for dir in ["docs/specs", ".hexa/specs"] {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Some(v) = std::fs::read_to_string(&p)
                .ok()
                .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            else {
                continue;
            };
            for f in listed_by_sealed_spec(&v) {
                // A test reference may carry `::fn`; the file is the part before it.
                let f = f.split("::").next().unwrap_or(&f).to_string();
                if let Some(rel) = lexical_relative(&f) {
                    out.insert(rel);
                }
            }
        }
    }
    out.into_iter().collect()
}

// ── paths ────────────────────────────────────────────────────────────────────

/// A relative path with `.` dropped and `..` resolved, `/`-separated. `None`
/// when it is absolute, empty, or climbs above where it starts.
fn lexical_relative(raw: &str) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for c in Path::new(raw.trim()).components() {
        match c {
            Component::Normal(s) => parts.push(s.to_string_lossy().to_string()),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// `raw` as a path inside the project `root`, repo-relative. A relative path
/// is read from the project root, as a lease is. `None` when it is empty or
/// leaves the project (`..`, an absolute path elsewhere, a symlink out).
pub(super) fn project_relative(root: &Path, raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let p = Path::new(raw);
    let rel = if p.is_absolute() {
        task_ledger::relative_to(root, p)?
    } else {
        lexical_relative(raw)?
    };
    // Resolve symlinks in the part that exists: a link out of the project is out.
    task_ledger::relative_to(root, &root.join(&rel))
}

/// A plan task's file in canonical form, for comparing with leases. Paths
/// that cannot be read as relative are kept as written.
pub(super) fn canonical_file(raw: &str) -> String {
    lexical_relative(raw).unwrap_or_else(|| raw.trim().to_string())
}

// ── the plan ─────────────────────────────────────────────────────────────────

/// A list given as a JSON array of strings, or one string of comma- or
/// space-separated items.
pub(super) fn str_list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => s
            .split([',', ' '])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// One task of a plan, in plan order.
pub(super) struct PlanTaskRef<'a> {
    pub(super) phase: String,
    pub(super) task: &'a Value,
}

impl PlanTaskRef<'_> {
    pub(super) fn id(&self) -> String {
        self.task
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }
    pub(super) fn name(&self) -> String {
        self.task
            .get("name")
            .or_else(|| self.task.get("title"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    }
    pub(super) fn status(&self) -> String {
        self.task
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_lowercase()
    }
    pub(super) fn files(&self) -> Vec<String> {
        let mut v = str_list(self.task.get("files"));
        if v.is_empty() {
            v = str_list(self.task.get("file"));
        }
        v
    }
    pub(super) fn deps(&self) -> Vec<String> {
        let mut v = str_list(self.task.get("deps"));
        if v.is_empty() {
            v = str_list(self.task.get("dependencies"));
        }
        v
    }
    pub(super) fn adr(&self) -> Option<String> {
        self.task
            .get("adr")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }
    pub(super) fn gate(&self) -> Option<String> {
        self.task
            .get("gate")
            .and_then(Value::as_str)
            .map(str::to_string)
    }
}

/// Every task of the plan in plan order: each phase's tasks in turn, then any
/// top-level `tasks` (whose phase is their `phase` field).
pub(super) fn plan_tasks(plan: &Value) -> Vec<PlanTaskRef<'_>> {
    let mut out = Vec::new();
    if let Some(phases) = plan.get("phases").and_then(Value::as_array) {
        for ph in phases {
            let pid = ph
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if let Some(tasks) = ph.get("tasks").and_then(Value::as_array) {
                for t in tasks.iter().filter(|t| t.is_object()) {
                    out.push(PlanTaskRef {
                        phase: pid.clone(),
                        task: t,
                    });
                }
            }
        }
    }
    if let Some(tasks) = plan.get("tasks").and_then(Value::as_array) {
        for t in tasks.iter().filter(|t| t.is_object()) {
            let pid = t
                .get("phase")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            out.push(PlanTaskRef { phase: pid, task: t });
        }
    }
    out
}

/// Every id the plan already uses: its tasks' and its legacy steps'.
fn plan_ids(plan: &Value) -> BTreeSet<String> {
    let mut ids: BTreeSet<String> = plan_tasks(plan)
        .iter()
        .map(PlanTaskRef::id)
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(steps) = plan.get("steps").and_then(Value::as_array) {
        ids.extend(
            steps
                .iter()
                .filter_map(|s| s.get("id").and_then(Value::as_str))
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        );
    }
    ids
}

fn plan_unreadable(path: &Path, why: impl std::fmt::Display) -> PlanError {
    PlanError::new(
        "plan_unreadable",
        format!("cannot read the plan {}: {why}", path.display()),
        "Fix the plan's JSON (`hexa plan lint <plan>` names what is wrong), or name another plan.",
        Some("plan"),
        false,
    )
}

/// The plan at `path`, which must exist and be a JSON object.
pub(super) fn read_plan(path: &Path) -> Result<Value, PlanError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(PlanError::new(
                "plan_not_found",
                format!("no plan at {}", path.display()),
                "Name an existing plan file, or add its first task with `hexa plan add <plan> --adr <ADR> --phase <id> --task <id> --name <text> --files <paths> --gate <cmd>`, which creates it.",
                Some("plan"),
                false,
            ))
        }
        Err(e) => return Err(plan_unreadable(path, e)),
    };
    let v: Value = serde_json::from_str(&text).map_err(|e| plan_unreadable(path, e))?;
    if !v.is_object() {
        return Err(plan_unreadable(path, "the top level is not a JSON object"));
    }
    Ok(v)
}

/// The plan at `path`, or a new empty one when there is no file yet.
fn read_plan_or_new(path: &Path) -> Result<(Value, bool), PlanError> {
    if path.exists() {
        return read_plan(path).map(|v| (v, false));
    }
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "plan".to_string());
    Ok((json!({ "name": name, "phases": [] }), true))
}

// ── plan add ─────────────────────────────────────────────────────────────────

pub(super) struct AddRequest {
    pub(super) plan: String,
    pub(super) adr: String,
    pub(super) phase: String,
    pub(super) task: String,
    pub(super) name: String,
    pub(super) files: Vec<String>,
    pub(super) deps: Vec<String>,
    pub(super) gate: Option<String>,
    pub(super) agent: Option<String>,
    pub(super) uncounted: bool,
}

fn check_text(value: &str, field: &str, flag: &str) -> Result<String, PlanError> {
    let v = value.trim();
    if v.is_empty() {
        return Err(PlanError::new(
            &format!("{field}_empty"),
            format!("{flag} is empty"),
            format!("Pass a non-empty value: {flag} <value>."),
            Some(field),
            false,
        ));
    }
    Ok(v.to_string())
}

fn check_adr(root: &Path, raw: &str) -> Result<AdrInfo, PlanError> {
    let id = normalise_adr(&check_text(raw, "adr", "--adr")?);
    let Some(adr) = find_adr(root, &id) else {
        return Err(PlanError::new(
            "adr_unknown",
            format!("{id}: no such ADR in docs/adrs/"),
            "Name an ADR that exists (`hexa adr search <topic>` finds one), or write the decision in docs/adrs/ first; `hexa adr list` lists the ADRs there.",
            Some("adr"),
            false,
        ));
    };
    if !adr.accepted() {
        let status = if adr.status.is_empty() {
            "no status"
        } else {
            adr.status.as_str()
        };
        return Err(PlanError::new(
            "adr_not_accepted",
            format!(
                "{} is `{status}`, not accepted ({}); a plan's tasks come only from an accepted decision",
                adr.id,
                adr.path.display()
            ),
            format!(
                "A person accepts the decision first (`hexa adr accept {}`), then add the task again.",
                adr.id
            ),
            Some("adr"),
            true,
        ));
    }
    Ok(adr)
}

fn check_files(root: &Path, cwd: &Path, raw: &[String]) -> Result<Vec<String>, PlanError> {
    let mut files: Vec<String> = Vec::new();
    let sealed = sealed_files(root, cwd);
    for f in raw.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
        let Some(rel) = project_relative(root, f) else {
            return Err(PlanError::new(
                "file_outside_project",
                format!("`{f}` is outside the project {}", root.display()),
                "Name files inside the project, relative to its root, such as `src/a.rs`.",
                Some("files"),
                false,
            ));
        };
        if rel == ".git" || rel.starts_with(".git/") {
            return Err(PlanError::new(
                "file_not_allowed",
                format!("`{f}` is inside .git"),
                "Name the source files the task edits; nothing under .git is a task's file.",
                Some("files"),
                false,
            ));
        }
        if let Some(s) = sealed.iter().find(|s| covers(s, &rel)) {
            return Err(PlanError::new(
                "file_sealed",
                format!("`{rel}` is listed by a sealed spec (`{s}`); a sealed file changes through its spec, never through a task"),
                "Drop the sealed file from --files and name the source files that make its tests pass; a sealed test changes only through `hexa spec amend`.",
                Some("files"),
                false,
            ));
        }
        if !files.contains(&rel) {
            files.push(rel);
        }
    }
    if files.is_empty() {
        return Err(PlanError::new(
            "files_empty",
            "the task names no files",
            "Pass the files the task edits: --files src/a.rs,src/b.rs. They are what `hexa plan ready` checks against leases.",
            Some("files"),
            false,
        ));
    }
    Ok(files)
}

fn check_gate(gate: Option<&str>, uncounted: bool) -> Result<String, PlanError> {
    let g = gate.map(str::trim).unwrap_or("");
    if g.is_empty() && !uncounted {
        return Err(PlanError::new(
            "gate_empty",
            "the task has no gate",
            "Pass the command that proves the task: --gate '<cmd>'. A task with no tests (docs, an ADR, a plan) takes --uncounted instead.",
            Some("gate"),
            false,
        ));
    }
    Ok(g.to_string())
}

/// Put `task` into `plan` under `phase`, after checking that its id is new and
/// every dep exists. Returns whether the phase was created. Nothing changes
/// on an error.
fn insert(
    plan: &mut Value,
    plan_file: &Path,
    phase: &str,
    task: &Value,
    deps: &[String],
) -> Result<bool, PlanError> {
    let id = task["id"].as_str().unwrap_or("").to_string();
    let ids = plan_ids(plan);
    if ids.contains(&id) {
        return Err(PlanError::new(
            "task_duplicate",
            format!("task `{id}` is already in the plan"),
            "Choose an id the plan does not use (`hexa plan ready <plan>` lists them all).",
            Some("task"),
            false,
        ));
    }
    if let Some(d) = deps.iter().find(|d| !ids.contains(*d)) {
        return Err(PlanError::new(
            "dep_unknown",
            format!("dep `{d}` is not a task in the plan"),
            "Add the task it depends on first, or name only ids the plan has.",
            Some("deps"),
            false,
        ));
    }
    let obj = plan
        .as_object_mut()
        .ok_or_else(|| plan_unreadable(plan_file, "the top level is not a JSON object"))?;
    if obj.get("phases").is_some_and(|p| !p.is_array() && !p.is_null()) {
        return Err(plan_unreadable(plan_file, "`phases` is not an array"));
    }
    if obj.get("phases").is_none_or(Value::is_null) {
        if obj
            .get("steps")
            .and_then(Value::as_array)
            .is_some_and(|s| !s.is_empty())
        {
            return Err(PlanError::new(
                "plan_legacy_format",
                format!(
                    "{} is a legacy plan of `steps`; tasks are added to `phases`",
                    plan_file.display()
                ),
                "Add the task to a plan in the phases format, or move this plan's steps into phases first.",
                Some("plan"),
                false,
            ));
        }
        obj.insert("phases".into(), Value::Array(Vec::new()));
    }
    let phases = obj
        .get_mut("phases")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| plan_unreadable(plan_file, "`phases` is not an array"))?;
    let at = phases
        .iter()
        .position(|p| p.get("id").and_then(Value::as_str) == Some(phase));
    let created = at.is_none();
    let at = match at {
        Some(i) => i,
        None => {
            phases.push(json!({ "id": phase, "name": phase, "tasks": [] }));
            phases.len() - 1
        }
    };
    let ph = phases[at]
        .as_object_mut()
        .ok_or_else(|| plan_unreadable(plan_file, format!("phase `{phase}` is not an object")))?;
    if ph.get("tasks").is_none_or(|t| !t.is_array()) {
        if ph.get("tasks").is_some_and(|t| !t.is_null()) {
            return Err(plan_unreadable(
                plan_file,
                format!("phase `{phase}`'s `tasks` is not an array"),
            ));
        }
        ph.insert("tasks".into(), Value::Array(Vec::new()));
    }
    if let Some(tasks) = ph.get_mut("tasks").and_then(Value::as_array_mut) {
        tasks.push(task.clone());
    }
    Ok(created)
}

fn git_common_dir(cwd: &Path) -> Option<PathBuf> {
    let common = git_out(cwd, &["rev-parse", "--git-common-dir"])?;
    let p = PathBuf::from(common);
    Some(if p.is_absolute() { p } else { cwd.join(p) })
}

/// Read-modify-write of the plan under an exclusive advisory lock, written
/// atomically (temp file, then rename), as the ledger is written. The lock
/// lives in the repository's git directory, so it is shared by every worktree
/// and never shows in a checkout. The closure's error leaves the file alone.
fn update_locked<T>(
    cwd: &Path,
    path: &Path,
    f: impl FnOnce(&mut Value, bool) -> Result<T, PlanError>,
) -> Result<T, PlanError> {
    let parent = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| cwd.to_path_buf());
    let lock_path = match git_common_dir(cwd) {
        Some(g) => g.join("hexa-plan.lock"),
        None => {
            std::fs::create_dir_all(&parent).map_err(|e| plan_unreadable(path, e))?;
            parent.join(".hexa-plan.lock")
        }
    };
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| plan_unreadable(path, format!("lock {}: {e}", lock_path.display())))?;
    {
        use std::os::fd::AsRawFd;
        // SAFETY: flock on a descriptor this function owns for its whole body.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(PlanError::new(
                "plan_locked",
                format!(
                    "cannot lock the plan: {}",
                    std::io::Error::last_os_error()
                ),
                "Run the command again; another hexa process may hold the plan's lock.",
                Some("plan"),
                true,
            ));
        }
    }
    let (mut plan, created) = read_plan_or_new(path)?;
    let out = f(&mut plan, created)?;
    let text = serde_json::to_string_pretty(&plan).map_err(|e| plan_unreadable(path, e))?;
    std::fs::create_dir_all(&parent).map_err(|e| plan_unreadable(path, e))?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "plan.json".to_string());
    let tmp = parent.join(format!(".{file_name}.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text + "\n")
        .map_err(|e| plan_unreadable(path, format!("{}: {e}", tmp.display())))?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(plan_unreadable(path, format!("rename: {e}")));
    }
    drop(lock);
    Ok(out)
}

/// `hexa plan add`: every check, then (unless `dry_run`) the write.
pub(super) fn add(cwd: &Path, req: &AddRequest, dry_run: bool) -> Result<Value, PlanError> {
    let root = project_root(cwd);
    let path = plan_path(cwd, &req.plan);
    let task_id = check_text(&req.task, "task", "--task")?;
    let phase = check_text(&req.phase, "phase", "--phase")?;
    let name = check_text(&req.name, "name", "--name")?;
    let adr = check_adr(&root, &req.adr)?;
    let files = check_files(&root, cwd, &req.files)?;
    let gate = check_gate(req.gate.as_deref(), req.uncounted)?;
    let mut deps: Vec<String> = Vec::new();
    for d in req.deps.iter().map(|d| d.trim()).filter(|d| !d.is_empty()) {
        if !deps.iter().any(|x| x == d) {
            deps.push(d.to_string());
        }
    }

    let mut task = Map::new();
    task.insert("id".into(), json!(task_id));
    task.insert("name".into(), json!(name));
    task.insert("adr".into(), json!(adr.id));
    task.insert("files".into(), json!(files));
    task.insert("deps".into(), json!(deps));
    task.insert("gate".into(), json!(gate));
    task.insert("status".into(), json!("todo"));
    if let Some(a) = req
        .agent
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty())
    {
        task.insert("agent".into(), json!(a));
    }
    if req.uncounted {
        task.insert("uncounted".into(), json!(true));
    }
    let task = Value::Object(task);

    let apply = |plan: &mut Value, plan_created: bool| -> Result<Value, PlanError> {
        let phase_created = insert(plan, &path, &phase, &task, &deps)?;
        Ok(json!({
            "ok": true,
            "dry_run": dry_run,
            "plan": req.plan,
            "plan_created": plan_created,
            "phase": phase,
            "phase_created": phase_created,
            "task": task,
            "next": format!("hexa plan ready {}", req.plan),
        }))
    };

    if dry_run {
        let (mut plan, created) = read_plan_or_new(&path)?;
        return apply(&mut plan, created);
    }
    update_locked(cwd, &path, apply)
}

pub(super) fn render_add(v: &Value) -> String {
    let task = &v["task"];
    let id = task["id"].as_str().unwrap_or("?");
    let phase = v["phase"].as_str().unwrap_or("?");
    let plan = v["plan"].as_str().unwrap_or("?");
    let files = str_list(task.get("files")).join(", ");
    let mut s = String::new();
    if v["dry_run"] == true {
        s += &format!("dry run: would add {id} to phase {phase} of {plan}; nothing written\n");
    } else {
        s += &format!("\u{2713} added {id} to phase {phase} of {plan}\n");
    }
    s += &format!(
        "  adr: {}  files: {files}  gate: {}\n",
        task["adr"].as_str().unwrap_or("-"),
        task["gate"].as_str().filter(|g| !g.is_empty()).unwrap_or("(uncounted)")
    );
    if let Some(next) = v["next"].as_str() {
        s += &format!("  next: {next}\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexical_relative_resolves_dots_and_refuses_climbing_out() {
        assert_eq!(lexical_relative("./src//a.rs").as_deref(), Some("src/a.rs"));
        assert_eq!(lexical_relative("src/x/../a.rs").as_deref(), Some("src/a.rs"));
        assert_eq!(lexical_relative("../outside.rs"), None);
        assert_eq!(lexical_relative("/etc/hosts"), None);
        assert_eq!(lexical_relative(""), None);
    }

    #[test]
    fn status_reads_the_first_word_of_the_status_line() {
        assert_eq!(status_of("# x\n\n**Status:** Accepted\n"), "accepted");
        assert_eq!(status_of("**Status:** Proposed (draft)\n"), "proposed");
        assert_eq!(status_of("no status here"), "");
    }

    #[test]
    fn a_spec_is_accepted_by_its_record_or_its_status() {
        assert!(spec_accepted(&json!({"accepted": {"by": "p"}})));
        assert!(spec_accepted(&json!({"status": "accepted"})));
        assert!(!spec_accepted(&json!({"status": "draft"})));
        assert!(!spec_accepted(&json!({"accepted": null})));
    }

    #[test]
    fn only_a_sealed_spec_lists_files() {
        let sealed = json!({"sealed": true, "files": ["src/s.rs"], "tests": [{"path": "t/x.rs"}]});
        assert_eq!(listed_by_sealed_spec(&sealed), vec!["src/s.rs", "t/x.rs"]);
        let map = json!({"sealed": {"tests/a.rs": "abc"}});
        assert_eq!(listed_by_sealed_spec(&map), vec!["tests/a.rs"]);
        assert!(listed_by_sealed_spec(&json!({"files": ["src/s.rs"]})).is_empty());
        let retired = json!({"sealed": true, "files": ["src/s.rs"], "retired": {}});
        assert!(listed_by_sealed_spec(&retired).is_empty());
    }

    fn plan() -> Value {
        json!({"name": "w", "phases": [{"id": "P1", "name": "P1", "tasks": [
            {"id": "T1", "name": "t", "files": ["src/a.rs"], "status": "done"}
        ]}]})
    }

    #[test]
    fn insert_refuses_a_duplicate_or_a_missing_dep_and_changes_nothing() {
        let p = Path::new("plan.json");
        let mut v = plan();
        let before = v.clone();
        let dup = json!({"id": "T1"});
        assert_eq!(insert(&mut v, p, "P1", &dup, &[]).unwrap_err().code, "task_duplicate");
        let t2 = json!({"id": "T2"});
        let e = insert(&mut v, p, "P1", &t2, &["T9".to_string()]).unwrap_err();
        assert_eq!((e.code.as_str(), e.field.as_deref()), ("dep_unknown", Some("deps")));
        assert_eq!(v, before);
    }

    #[test]
    fn insert_appends_to_the_phase_and_creates_a_missing_one() {
        let p = Path::new("plan.json");
        let mut v = plan();
        let t2 = json!({"id": "T2"});
        assert!(!insert(&mut v, p, "P1", &t2, &["T1".to_string()]).unwrap());
        let t3 = json!({"id": "T3"});
        assert!(insert(&mut v, p, "P2", &t3, &[]).unwrap());
        let ids: Vec<(String, String)> = plan_tasks(&v)
            .iter()
            .map(|t| (t.phase.clone(), t.id()))
            .collect();
        assert_eq!(
            ids,
            vec![
                ("P1".to_string(), "T1".to_string()),
                ("P1".to_string(), "T2".to_string()),
                ("P2".to_string(), "T3".to_string()),
            ]
        );
    }

    #[test]
    fn an_empty_gate_needs_uncounted() {
        assert_eq!(check_gate(Some("  "), false).unwrap_err().code, "gate_empty");
        assert_eq!(check_gate(None, true).unwrap(), "");
        assert_eq!(check_gate(Some("cargo test"), false).unwrap(), "cargo test");
    }
}
