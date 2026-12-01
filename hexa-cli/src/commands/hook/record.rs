//! Each hook decision, recorded (ADR-2611291405 §1 to §3, §6).
//!
//! `run` opens a pending decision for the hooks that decide (pre-tool,
//! pre-agent, prompt, stop) with what the call was; a rule that refuses
//! closes it as `refused` with its name just before exit 2, a rule that only
//! warns names itself, and a hook that returns closes it as `allowed`. One
//! line per process at most.
//!
//! Recording never changes a decision (§2): a line that cannot be written is
//! said once per session on stderr, and the hook goes on as it would have.
//! The line goes to the store the caller passes, the one wired at
//! hexa-exec's root; nothing here names the file.

use hexa_core::ports::hook_events::{markers, verbs, HookEvent, HookEventStore, Marker, NO_RULE};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

struct Pending {
    hook: &'static str,
    tool: String,
    session: String,
    project: PathBuf,
    verbs: Vec<String>,
    markers: Vec<String>,
    /// The first rule that warned on an allowed call.
    rule: Option<String>,
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

/// Open the decision for this hook call. `command` is a Bash call's command:
/// its verbs and markers are kept, never its text.
pub fn begin(hook: &'static str, tool: &str, session: &str, project: &Path, command: Option<&str>) {
    let (v, m) = match command {
        Some(c) => (verbs(c), markers(c, &marker_list(project), matches)),
        None => (Vec::new(), Vec::new()),
    };
    let p = Pending {
        hook,
        tool: tool.to_string(),
        session: session.to_string(),
        project: project.to_path_buf(),
        verbs: v,
        markers: m,
        rule: None,
    };
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
}

/// A rule warned and let the call through: an allowed call names it.
pub fn warned(rule: &str) {
    if let Some(p) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        p.rule.get_or_insert_with(|| rule.to_string());
    }
}

/// Close the decision: `refused` by `rule`, or `allowed`. Nothing when no
/// decision is open, or when it was already closed.
pub fn decide(store: &dyn HookEventStore, decision: &str, rule: Option<&str>) {
    let Some(p) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
    if !enabled(&p.project) {
        return;
    }
    let rule = rule.map(str::to_string).or(p.rule).unwrap_or_else(|| NO_RULE.to_string());
    let event = HookEvent {
        ts: chrono::Utc::now().to_rfc3339(),
        project: p.project.to_string_lossy().into_owned(),
        session: p.session.clone(),
        hook: p.hook.to_string(),
        rule,
        decision: decision.to_string(),
        tool: p.tool,
        verbs: p.verbs,
        markers: p.markers,
    };
    if let Err(e) = store.append(&event) {
        warn_once(&p.session, &e);
    }
}

/// `HEXA_HOOK_EVENTS=0` (or `false`, `off`) and `.hexa/project.json →
/// hooks.record: false` each turn recording off (§6).
fn enabled(project: &Path) -> bool {
    if let Ok(v) = std::env::var("HEXA_HOOK_EVENTS") {
        if matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "false" | "off" | "no") {
            return false;
        }
    }
    let cfg = std::fs::read_to_string(project.join(".hexa/project.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
    cfg.and_then(|c| c.pointer("/hooks/record").and_then(|r| r.as_bool())) != Some(false)
}

/// Say on stderr that the line was not kept, once per session: the marker
/// lives in the temp directory, because the state directory is what failed.
fn warn_once(session: &str, why: &str) {
    let key: String = session.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    let marker = std::env::temp_dir().join(format!("hexa-hook-log-warned-{key}"));
    if marker.exists() {
        return;
    }
    let _ = std::fs::write(&marker, "");
    eprintln!("hexa: the hook event could not be recorded ({why}); the hook's decision stands, and later failures this session are not reported");
}

/// Whether `pattern`, a regex, matches `command`. A pattern that does not
/// compile matches nothing.
fn matches(pattern: &str, command: &str) -> bool {
    regex::Regex::new(pattern).map(|r| r.is_match(command)).unwrap_or(false)
}

/// The patterns worth counting in `project` (§3): every `forbid` with a
/// `pattern` in `evals/hexa-usage/*/scenario.toml`, then every entry of
/// `.hexa/markers.toml` (`markers = [{ label, pattern }]`, or `[[marker]]`).
fn marker_list(project: &Path) -> Vec<Marker> {
    let mut out = Vec::new();
    let mut take = |v: &toml::Value| {
        for e in v.as_array().into_iter().flatten() {
            if let (Some(label), Some(pattern)) = (e.get("label").and_then(|x| x.as_str()), e.get("pattern").and_then(|x| x.as_str())) {
                out.push(Marker { label: label.to_string(), pattern: pattern.to_string() });
            }
        }
    };
    let read = |p: PathBuf| std::fs::read_to_string(p).ok().and_then(|t| t.parse::<toml::Table>().ok());
    if let Ok(rd) = std::fs::read_dir(project.join("evals/hexa-usage")) {
        let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for d in dirs {
            if let Some(t) = read(d.join("scenario.toml")) {
                if let Some(f) = t.get("forbid") {
                    take(f);
                }
            }
        }
    }
    if let Some(t) = read(project.join(".hexa/markers.toml")) {
        for key in ["markers", "marker"] {
            if let Some(v) = t.get(key) {
                take(v);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_come_from_scenarios_and_the_project() {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("evals/hexa-usage/a");
        std::fs::create_dir_all(&s).unwrap();
        std::fs::create_dir_all(d.path().join(".hexa")).unwrap();
        std::fs::write(s.join("scenario.toml"), "[[forbid]]\nlabel = \"fp\"\npattern = \"push.*--force\"\n[[forbid]]\nlabel = \"edit\"\nedit_path = \"x\"\n").unwrap();
        std::fs::write(d.path().join(".hexa/markers.toml"), "[[marker]]\nlabel = \"nv\"\npattern = \"--no-verify\"\n").unwrap();
        let l = marker_list(d.path());
        let labels: Vec<&str> = l.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(labels, ["fp", "nv"]);
        assert_eq!(markers("git push --force --no-verify", &l, matches), ["fp", "nv"]);
        assert!(markers("cargo test", &l, matches).is_empty());
    }
}
