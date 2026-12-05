//! The panel's HTML view (ADR-2612051106): what the page shows, as one value.
//!
//! `PanelState` is the page's contract. It is built here, purely, from the
//! JSON hexa's own verbs print (`PanelFacts`), the same JSON the terminal pane
//! reads. A source that could not be read is carried as a `Gap` on the part
//! it feeds, so the page says "unavailable" by name and never draws an empty,
//! healthy section. The rules for what may be run from the page
//! (`allowed`, `blocked_reason`) are here too: the server asks them before it
//! runs anything, and the builder asks them before it offers a button.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The order the page draws its sections in: the Road (ADR-2612041155 §1-§6),
/// with what needs the person above the release gauge (its §4 amendment).
pub const LAYOUT: [&str; 8] = [
    "header", "needs", "release", "lanes", "loop", "running", "finish", "activity",
];

/// The verbs behind each source, as the page names them when one is unread.
pub const SOURCE_STATUS: &str = "hexa status --json";
pub const SOURCE_BOARD: &str = "hexa adr board --json";
pub const SOURCE_RELEASE: &str = "hexa release status --json";
pub const SOURCE_ASKS: &str = "hexa ask list --json";
pub const SOURCE_SUPERVISOR: &str = "hexa supervise status --json";
pub const SOURCE_FINISH: &str = "hexa finish --json";
pub const SOURCE_SPECS: &str = "hexa spec list --json";

/// The actions `POST /act` takes, by their wire names: the allow-list.
pub const ALLOW_LIST: [&str; 6] = [
    "accept_spec",
    "accept_adr",
    "answer",
    "task_done",
    "stage_done",
    "read",
];

/// What is said when an acceptance is asked for and no person is named.
pub const NO_PERSON: &str = "No person is named to accept as. Set yours once for this checkout: git config hexa.person \"<your name>\" (or HEXA_PERSON).";

/// The reason recorded with an ADR accepted in one press (the pane's default).
pub const DEFAULT_RATIONALE: &str = "Reviewed and approved";

/// What a `PanelSource` read: each verb's JSON, or why it could not be read.
#[derive(Clone, Debug)]
pub struct PanelFacts {
    pub status: Result<Value, String>,
    pub board: Result<Value, String>,
    pub release: Result<Value, String>,
    pub asks: Result<Value, String>,
    pub supervisor: Result<Value, String>,
    pub finish: Result<Value, String>,
    pub specs: Result<Value, String>,
    /// Who accepts: `HEXA_PERSON`, else `git config hexa.person`. Never `user.name`.
    pub person: Option<String>,
    /// hexa's version, for the header.
    pub version: Option<String>,
    /// What was done from the page, newest first.
    pub activity: Vec<Activity>,
}

impl Default for PanelFacts {
    /// Nothing read yet: every source is a gap.
    fn default() -> Self {
        let unread = || Err("not read".to_string());
        PanelFacts {
            status: unread(),
            board: unread(),
            release: unread(),
            asks: unread(),
            supervisor: unread(),
            finish: unread(),
            specs: unread(),
            person: None,
            version: None,
            activity: Vec::new(),
        }
    }
}

/// A source a part depends on that could not be read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gap {
    /// The verb, as a person would run it.
    pub source: String,
    pub why: String,
}

/// One part of the state: what was read, and every source of it that was not.
/// `value` is `None` when nothing of the part could be read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part<T> {
    pub value: Option<T>,
    pub unavailable: Vec<Gap>,
}

/// One action of the allow-list (decision 4), as `POST /act` takes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    /// Accept a spec, as the named person.
    AcceptSpec { adr: String },
    /// Accept an ADR, as the named person, with the default reason.
    AcceptAdr { adr: String },
    /// Answer an open ask with one of its options, by its label.
    Answer { ask: String, option: String },
    /// `hexa loop task done <n>`.
    TaskDone { n: u64 },
    /// `hexa loop stage done`.
    StageDone,
    /// A read-only hexa verb, as one command line.
    Read { command: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Button {
    pub label: String,
    pub act: Action,
    pub primary: bool,
    /// The command an ask's option carries, shown beside it; the page never runs it.
    pub command: Option<String>,
}

/// The acceptance a need stands for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accepts {
    /// `spec` or `adr`.
    pub kind: String,
    pub id: String,
}

/// One thing that waits on the person, or the one next step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Need {
    /// Unique in the state; the page shows a press's result on the card with this id.
    pub id: String,
    /// `ask`, `accept_spec`, `accept_adr`, `supervisor` or `next`.
    pub kind: String,
    pub ask: Option<String>,
    pub adr: Option<String>,
    pub accepts: Option<Accepts>,
    pub title: String,
    pub detail: Option<String>,
    /// A command shown as text: one the page does not run.
    pub command: Option<String>,
    /// Why there is no button, when hexa would refuse the step.
    pub blocked: Option<String>,
    pub buttons: Vec<Button>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chip {
    pub key: String,
    pub label: String,
    pub value: String,
    /// `ok`, `warn`, `bad`, `you`, `muted` or `unknown`.
    pub tone: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub chips: Vec<Chip>,
}

/// One of an ADR's five steps: accepted, spec, spec accepted, tests, built.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneStep {
    pub step: String,
    pub done: bool,
    pub detail: Option<String>,
}

/// One ADR of the release: one segment of the gauge.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub adr: String,
    pub title: String,
    /// `done`, `open` or `deferred`.
    pub state: String,
    /// How far along, 0 to 1.
    pub fraction: f64,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdrRef {
    pub adr: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Release {
    /// Whether a release is open. When none is, `segments` is empty.
    pub open: bool,
    pub version: Option<String>,
    pub latest_tag: Option<String>,
    pub next_version: Option<String>,
    pub percent: u32,
    pub done: usize,
    pub total: usize,
    pub segments: Vec<Segment>,
    /// ADRs no release names.
    pub unscheduled: Vec<AdrRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phase {
    pub id: String,
    pub title: String,
    pub built: bool,
}

/// One checklist step of a loop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub n: u64,
    pub title: String,
    pub status: String,
    pub closeout: Option<String>,
    pub waiting_on: Option<String>,
    /// What finishes it from the page, when hexa would take it.
    pub act: Option<Action>,
    /// Why it has no button, when hexa would refuse it.
    pub blocked: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    /// `run`, `agent`, `task` or `loop`.
    pub kind: String,
    pub what: String,
    pub target: String,
    pub adr: Option<String>,
    pub age_secs: Option<u64>,
}

/// One ADR in flight: its five steps, its checklist, its running work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lane {
    pub adr: String,
    pub title: String,
    pub status: String,
    pub state: String,
    pub in_release: bool,
    pub steps: Vec<LaneStep>,
    /// What hexa says the ADR misses that is none of the five steps.
    pub notes: Vec<String>,
    pub phases: Vec<Phase>,
    pub built_done: u64,
    pub built_total: u64,
    pub checklist: Vec<Step>,
    pub running: Vec<Running>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtherLoop {
    pub session: String,
    pub adr: String,
    pub stage: String,
    pub age: String,
    pub worktree: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopView {
    pub recorded: bool,
    /// The loop shown is the previous session's, not this one's.
    pub previous: bool,
    pub session: String,
    pub adr: String,
    pub stage: String,
    pub gate: String,
    pub age: String,
    /// Its checklist is drawn in its ADR's lane, not here.
    pub in_lane: bool,
    pub checklist: Vec<Step>,
    /// `hexa loop stage done`, when hexa would take it.
    pub close: Option<Action>,
    pub close_blocked: Option<String>,
    pub others: Vec<OtherLoop>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinishItem {
    pub kind: String,
    pub what: String,
    pub fix: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    pub at: String,
    pub text: String,
    pub ok: bool,
}

/// Everything the page shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PanelState {
    pub layout: Vec<String>,
    pub project: String,
    pub person: Option<String>,
    pub header: Header,
    pub needs: Part<Vec<Need>>,
    pub release: Part<Release>,
    pub lanes: Part<Vec<Lane>>,
    #[serde(rename = "loop")]
    pub loop_: Part<LoopView>,
    pub running: Part<Vec<Running>>,
    pub finish: Part<Vec<FinishItem>>,
    pub activity: Vec<Activity>,
}

// ── reading hexa's JSON ──────────────────────────────────────────────────────

fn text(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

fn opt_text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn count(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn gap(source: &str, read: &Result<Value, String>) -> Option<Gap> {
    read.as_ref().err().map(|why| Gap {
        source: source.to_string(),
        why: why.clone(),
    })
}

/// An ADR's title without its own id in front.
fn clean_title(id: &str, title: &str) -> String {
    title
        .strip_prefix(id)
        .map(|t| t.trim_start_matches(':').trim_start())
        .unwrap_or(title)
        .to_string()
}

// ── what may be run ──────────────────────────────────────────────────────────

/// A command line split as a shell would split it: quotes group, a backslash
/// escapes. Nothing is expanded: the words are run as they are, by no shell.
pub fn split_args(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some('"') if c == '\\' => cur.extend(chars.next()),
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                has = true;
            }
            None if c == '\\' => {
                cur.extend(chars.next());
                has = true;
            }
            None if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                has = false;
            }
            None => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Whether a command still holds a `<placeholder>` for someone to fill in
/// (ADR-2612040806 §3). Such a command is never run and never offered.
pub fn has_placeholder(command: &str) -> bool {
    let mut open = false;
    for c in command.chars() {
        match c {
            '<' => open = true,
            '>' if open => return true,
            _ => {}
        }
    }
    false
}

/// Verbs that only read, by their first two words.
const READ_TWO: [&str; 34] = [
    "adr list",
    "adr board",
    "adr features",
    "adr search",
    "adr status",
    "adr gates",
    "adr schema",
    "adr specs",
    "adr governing",
    "adr doctor",
    "adr abandoned",
    "graph context",
    "graph consumers",
    "graph query",
    "graph path",
    "graph explain",
    "spec list",
    "spec show",
    "spec check",
    "spec verify",
    "spec workplan",
    "plan list",
    "plan status",
    "plan ready",
    "memory search",
    "memory list",
    "agent list",
    "skill list",
    "assets list",
    "gap list",
    "api list",
    "ask list",
    "release status",
    "supervise status",
];

/// Verbs that only read and take what they read about as plain words.
const READ_ONE: [&str; 7] = [
    "status", "go", "finish", "analyze", "verify", "describe", "spend",
];

/// Flags that turn a reading verb into a writing or sending one.
const WRITING_FLAGS: [&str; 7] = [
    "--fix",
    "--send",
    "--write",
    "--apply",
    "--unpark",
    "--prove",
    "--install",
];

/// The words of a read-only hexa verb, without `hexa`, or why it is not one.
/// The page may run these and nothing else by name (decision 4).
pub fn read_only_argv(command: &str) -> Result<Vec<String>, String> {
    let mut argv = split_args(command);
    if argv.first().map(String::as_str) == Some("hexa") {
        argv.remove(0);
    }
    let refuse = |why: &str| Err(format!("`{}` {why}", command.trim()));
    let Some(verb) = argv.first().cloned() else {
        return refuse("names no verb");
    };
    if argv.iter().any(|a| {
        WRITING_FLAGS
            .iter()
            .any(|w| a == w || a.starts_with(&format!("{w}=")))
    }) {
        return refuse("carries a flag that writes or sends");
    }
    if argv.len() == 1 && (verb == "--version" || verb == "--help") {
        return Ok(argv);
    }
    let two = argv.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
    let flags_only = argv.iter().skip(1).all(|a| a.starts_with('-'));
    let reads = READ_TWO.contains(&two.as_str())
        || READ_ONE.contains(&verb.as_str())
        || (verb == "loop" && flags_only);
    if reads {
        Ok(argv)
    } else {
        refuse("is not a read-only hexa verb")
    }
}

/// What a refused `POST /act` is told: the allow-list, by name.
pub fn allow_list_text() -> String {
    format!(
        "not on the allow-list. The page may ask for: {} (a spec or an ADR, as the named person), {} (an open ask, with one of its options), {}, {}, and {} (a read-only hexa verb)",
        ALLOW_LIST[..2].join(", "),
        ALLOW_LIST[2],
        ALLOW_LIST[3],
        ALLOW_LIST[4],
        ALLOW_LIST[5]
    )
}

/// The acceptance a command asks for: `hexa spec accept <id>` or `hexa adr accept <id>`.
pub fn accept_target(command: &str) -> Option<Accepts> {
    let argv = split_args(command);
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    match argv.as_slice() {
        ["hexa", kind @ ("spec" | "adr"), "accept", id, ..] if id.starts_with("ADR-") => {
            Some(Accepts {
                kind: (*kind).to_string(),
                id: (*id).to_string(),
            })
        }
        _ => None,
    }
}

/// Whether `id` is an ADR id and nothing else: it is passed to hexa as one word.
pub fn is_adr_id(id: &str) -> bool {
    id.strip_prefix("ADR-").is_some_and(|rest| {
        !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

// ── the loop and its checklist ───────────────────────────────────────────────

struct LoopFacts<'a> {
    entry: &'a Value,
    previous: bool,
    others: Vec<&'a Value>,
}

/// This session's loop, else the previous session's, and the other live ones.
fn loop_facts(status: &Value) -> Option<LoopFacts<'_>> {
    let l = status.get("loop")?;
    let session = text(l, "session");
    let loops = list(l, "loops");
    let this = loops.iter().find(|x| {
        x.get("this_session") == Some(&Value::Bool(true))
            || (!session.is_empty() && text(x, "session") == session)
    });
    let (entry, previous) = match this {
        Some(e) => (e, false),
        None => match l.get("previous").filter(|p| p.is_object()) {
            Some(p) => (p, true),
            // An older shape: the loop's own fields, with no list of loops.
            None if l.get("adr").is_some() || !list(l, "checklist").is_empty() => (l, false),
            None => return None,
        },
    };
    let mine = text(entry, "session");
    let others = loops
        .iter()
        .filter(|x| x.get("alive") == Some(&Value::Bool(true)) && text(x, "session") != mine)
        .collect();
    Some(LoopFacts {
        entry,
        previous,
        others,
    })
}

/// What `hexa finish` says stands between the work and main.
fn off_main(finish: Option<&Value>) -> Vec<FinishItem> {
    finish
        .map(finish_items)
        .unwrap_or_default()
        .into_iter()
        .filter(|f| f.kind == "uncommitted" || f.kind == "unlanded")
        .collect()
}

fn finish_items(finish: &Value) -> Vec<FinishItem> {
    list(finish, "open")
        .iter()
        .map(|x| FinishItem {
            kind: text(x, "kind"),
            what: text(x, "what"),
            fix: text(x, "fix"),
        })
        .collect()
}

const PREVIOUS_LOOP: &str = "this is the previous session's loop: `hexa loop resume` carries it into a session, which can then finish it";

/// One checklist step, with the button hexa would take or the reason it would
/// refuse (loop_cmd.rs `TaskAction::Done`; the pane's `blockedReason`).
fn checklist_step(
    c: &Value,
    adr: &str,
    previous: bool,
    adr_completed: bool,
    off: &[FinishItem],
) -> Step {
    let n = count(c, "n");
    let title = text(c, "title");
    let status = text(c, "status");
    let closeout = opt_text(c, "closeout");
    let blocked = if status == "done" {
        None
    } else if previous {
        Some(PREVIOUS_LOOP.to_string())
    } else {
        match closeout.as_deref() {
            Some("close") if !adr_completed => Some(format!("\"{title}\" is closed by hexa loop stage done, which checks that everything is on main, runs the gate and sets {adr} Completed")),
            Some("land") if !off.is_empty() => Some(format!("\"{title}\" is done once the work is all on main: {}", off[0].what)),
            _ => None,
        }
    };
    let act = (status != "done" && blocked.is_none()).then_some(Action::TaskDone { n });
    Step {
        n,
        title,
        status,
        closeout,
        waiting_on: opt_text(c, "waiting_on"),
        act,
        blocked,
    }
}

// ── the release and the lanes ────────────────────────────────────────────────

/// An open ADR's five steps, from what `hexa release status` says it misses.
/// What hexa says that is none of the five is returned beside them.
fn release_steps(missing: &[String]) -> (Vec<LaneStep>, Vec<String>) {
    let find = |pred: &dyn Fn(&str) -> bool| missing.iter().find(|m| pred(m)).cloned();
    let not_accepted = find(&|m| m.starts_with("not accepted") || m.starts_with("status is"));
    let no_spec = find(&|m| m.starts_with("no spec"));
    let spec_not = find(&|m| m.starts_with("spec "));
    let tests = find(&|m| m.contains("scenarios have no test"));
    let built = find(&|m| m.starts_with("built ") || m.starts_with("not built"));
    let blocked = not_accepted.is_some() || no_spec.is_some();
    let step = |name: &str, done: bool, detail: Option<String>| LaneStep {
        step: name.to_string(),
        done,
        detail,
    };
    let steps = vec![
        step("accepted", not_accepted.is_none(), None),
        step("spec", !blocked, None),
        step("spec accepted", !blocked && spec_not.is_none(), None),
        match &tests {
            Some(t) => step(
                "tests",
                false,
                Some(t.replace(" scenarios have no test", " have none")),
            ),
            None => step("tests", !blocked, None),
        },
        match &built {
            Some(b) => step(
                "built",
                false,
                Some(b.trim_start_matches("built ").to_string()),
            ),
            None => step("built", not_accepted.is_none(), None),
        },
    ];
    let named = [&not_accepted, &no_spec, &spec_not, &tests, &built];
    let extra = missing
        .iter()
        .filter(|m| !named.iter().any(|n| n.as_ref() == Some(*m)))
        .cloned()
        .collect();
    (steps, extra)
}

fn ratio(done: u64, total: u64) -> Option<f64> {
    (total > 0).then(|| (done.min(total) as f64) / (total as f64))
}

/// How far an open ADR is: its five steps, the last two by their counts.
fn open_fraction(steps: &[LaneStep], progress: Option<&Value>) -> f64 {
    let mut sum = 0.0;
    for s in steps {
        let partial = match (s.step.as_str(), progress) {
            ("tests", Some(p)) if !s.done => ratio(count(p, "tested"), count(p, "scenarios")),
            ("built", Some(p)) if !s.done => ratio(count(p, "built_done"), count(p, "built_total")),
            _ => None,
        };
        sum += partial.unwrap_or(if s.done { 1.0 } else { 0.0 });
    }
    sum / (steps.len().max(1) as f64)
}

fn open_summary(steps: &[LaneStep], progress: Option<&Value>, extra: &[String]) -> String {
    let at = |name: &str| steps.iter().find(|s| s.step == name);
    let done = |name: &str| at(name).is_some_and(|s| s.done);
    let spec = if !done("accepted") {
        "ADR not accepted"
    } else if !done("spec") {
        "no spec"
    } else if !done("spec accepted") {
        "spec waits on you"
    } else {
        "spec ✓"
    };
    let counted = |name: &str, d: &str, t: &str| -> String {
        if done(name) {
            return format!("{name} ✓");
        }
        match progress.filter(|p| count(p, t) > 0) {
            Some(p) => format!("{name} {} of {}", count(p, d), count(p, t)),
            None => name.to_string(),
        }
    };
    let mut parts = vec![
        spec.to_string(),
        counted("tests", "tested", "scenarios"),
        counted("built", "built_done", "built_total"),
    ];
    parts.extend(extra.iter().cloned());
    parts.join(" · ")
}

fn build_release(j: &Value) -> Release {
    let refs = |key: &str| {
        list(j, key)
            .iter()
            .filter(|x| x.get("adr").is_some_and(Value::is_string))
            .map(|x| AdrRef {
                adr: text(x, "adr"),
                title: text(x, "title"),
            })
            .collect::<Vec<_>>()
    };
    let open = j.get("is_open") == Some(&Value::Bool(true))
        && j.get("version").is_some_and(Value::is_string);
    let mut segments = Vec::new();
    if open {
        for d in refs("done_items") {
            segments.push(Segment {
                adr: d.adr,
                title: d.title,
                state: "done".to_string(),
                fraction: 1.0,
                summary: "done".to_string(),
            });
        }
        for o in list(j, "open")
            .iter()
            .filter(|x| x.get("adr").is_some_and(Value::is_string))
        {
            let missing: Vec<String> = list(o, "missing")
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            let (steps, extra) = release_steps(&missing);
            let progress = o.get("progress").filter(|p| p.is_object());
            segments.push(Segment {
                adr: text(o, "adr"),
                title: text(o, "title"),
                state: "open".to_string(),
                fraction: open_fraction(&steps, progress),
                summary: open_summary(&steps, progress, &extra),
            });
        }
        for d in list(j, "deferred_items")
            .iter()
            .filter(|x| x.get("adr").is_some_and(Value::is_string))
        {
            let to = opt_text(d, "to").unwrap_or_else(|| "no release".to_string());
            segments.push(Segment {
                adr: text(d, "adr"),
                title: text(d, "title"),
                state: "deferred".to_string(),
                fraction: 0.0,
                summary: format!("deferred to {to}"),
            });
        }
    }
    let counted: Vec<&Segment> = segments.iter().filter(|s| s.state != "deferred").collect();
    let total = counted.len();
    let done = counted.iter().filter(|s| s.state == "done").count();
    let percent = if total == 0 {
        0
    } else {
        (100.0 * counted.iter().map(|s| s.fraction).sum::<f64>() / total as f64).round() as u32
    };
    Release {
        open,
        version: opt_text(j, "version"),
        latest_tag: opt_text(j, "latest_tag"),
        next_version: opt_text(j, "next_version"),
        percent,
        done,
        total,
        segments,
        unscheduled: refs("unscheduled_adrs"),
    }
}

fn board_adr<'a>(board: Option<&'a Value>, id: &str) -> Option<&'a Value> {
    list(board?, "adrs").iter().find(|a| text(a, "id") == id)
}

/// The five steps of an ADR no open release names, from the board and the specs.
fn derived_steps(board: Option<&Value>, specs: Option<&Value>, id: &str) -> Vec<LaneStep> {
    let b = board_adr(board, id);
    let state = b.map(|a| text(a, "state")).unwrap_or_default();
    let status = b.map(|a| text(a, "status")).unwrap_or_default();
    let accepted = b.is_some() && status != "proposed" && state != "proposed";
    let spec = specs
        .and_then(Value::as_array)
        .and_then(|rows| rows.iter().find(|r| text(r, "adr") == id));
    let spec_accepted = spec.is_some_and(|r| text(r, "acceptance") == "holds");
    let units = b.and_then(|a| a.get("units"));
    let (done, total) = units
        .map(|u| (count(u, "done"), count(u, "total")))
        .unwrap_or((0, 0));
    let built = state == "built" || (total > 0 && done >= total);
    let step = |name: &str, done: bool, detail: Option<String>| LaneStep {
        step: name.to_string(),
        done,
        detail,
    };
    vec![
        step("accepted", accepted, None),
        step("spec", accepted && spec.is_some(), None),
        step("spec accepted", accepted && spec_accepted, None),
        step("tests", accepted && spec_accepted && built, None),
        step(
            "built",
            built,
            (!built && total > 0).then(|| format!("{done} of {total}")),
        ),
    ]
}

// ── the state ────────────────────────────────────────────────────────────────

fn chip(key: &str, value: impl Into<String>, tone: &str) -> Chip {
    Chip {
        key: key.to_string(),
        label: key.to_string(),
        value: value.into(),
        tone: tone.to_string(),
    }
}

fn need(id: String, kind: &str, title: String) -> Need {
    Need {
        id,
        kind: kind.to_string(),
        ask: None,
        adr: None,
        accepts: None,
        title,
        detail: None,
        command: None,
        blocked: None,
        buttons: Vec::new(),
    }
}

/// The first ADR id written in a line of text.
fn adr_in(s: &str) -> Option<String> {
    let at = s.find("ADR-")?;
    let id: String = s[at..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let id = id.trim_end_matches('-').to_string();
    is_adr_id(&id).then_some(id)
}

/// The `PanelState` of what was read.
pub fn build_state(facts: &PanelFacts) -> PanelState {
    let status = facts.status.as_ref().ok();
    let board = facts.board.as_ref().ok();
    let release = facts.release.as_ref().ok();
    let asks = facts.asks.as_ref().ok();
    let supervisor = facts.supervisor.as_ref().ok();
    let finish = facts.finish.as_ref().ok();
    let specs = facts.specs.as_ref().ok();
    let gaps = |pairs: &[(&str, &Result<Value, String>)]| {
        pairs
            .iter()
            .filter_map(|(s, r)| gap(s, r))
            .collect::<Vec<Gap>>()
    };

    // ── needs ────────────────────────────────────────────────────────────────
    let mut needs: Vec<Need> = Vec::new();
    for a in asks
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let (id, question) = (text(a, "id"), text(a, "question"));
        let options: Vec<(String, String)> = list(a, "options")
            .iter()
            .filter(|o| o.get("label").is_some_and(Value::is_string))
            .map(|o| (text(o, "label"), text(o, "command")))
            .collect();
        if id.is_empty() || question.is_empty() || options.is_empty() {
            continue;
        }
        let mut n = need(format!("ask:{id}"), "ask", question.clone());
        n.accepts = options.iter().find_map(|(_, c)| accept_target(c));
        n.adr = opt_text(a, "adr")
            .or_else(|| n.accepts.as_ref().map(|t| t.id.clone()))
            .or_else(|| adr_in(&question));
        n.buttons = options
            .iter()
            .enumerate()
            .map(|(i, (label, command))| Button {
                label: label.clone(),
                act: Action::Answer {
                    ask: id.clone(),
                    option: label.clone(),
                },
                primary: i == 0,
                command: Some(command.clone()).filter(|c| !c.is_empty()),
            })
            .collect();
        n.ask = Some(id);
        needs.push(n);
    }
    let waits = |needs: &[Need], kind: &str, id: &str| {
        needs.iter().any(|n| {
            n.accepts
                .as_ref()
                .is_some_and(|t| t.kind == kind && t.id == id)
        })
    };
    let accept_need = |kind: &str, id: &str, title: String| {
        let mut n = need(
            format!("{kind}:{id}"),
            if kind == "spec" {
                "accept_spec"
            } else {
                "accept_adr"
            },
            title,
        );
        n.adr = Some(id.to_string());
        n.accepts = Some(Accepts {
            kind: kind.to_string(),
            id: id.to_string(),
        });
        if facts.person.is_some() {
            let act = if kind == "spec" {
                Action::AcceptSpec {
                    adr: id.to_string(),
                }
            } else {
                Action::AcceptAdr {
                    adr: id.to_string(),
                }
            };
            n.buttons.push(Button {
                label: "Accept it".to_string(),
                act,
                primary: true,
                command: None,
            });
        } else {
            n.blocked = Some(NO_PERSON.to_string());
        }
        n
    };
    for row in specs
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
    {
        let (id, acceptance) = (text(row, "adr"), text(row, "acceptance"));
        if !is_adr_id(&id)
            || !(acceptance == "none" || acceptance == "stale")
            || waits(&needs, "spec", &id)
        {
            continue;
        }
        let scenarios = row
            .get("scenarios")
            .and_then(Value::as_u64)
            .map(|n| format!(" ({n} scenarios)"))
            .unwrap_or_default();
        let feature = text(row, "feature");
        let title = if acceptance == "stale" {
            let by = opt_text(row, "accepted_by")
                .map(|b| format!("{b} accepted it"))
                .unwrap_or_else(|| "it was accepted".to_string());
            format!("Accept the spec of {id} again: {feature} changed since {by}{scenarios}")
        } else {
            format!("Accept the spec of {id}: {feature}{scenarios}")
        };
        let mut n = accept_need("spec", &id, title);
        n.command = Some(format!("hexa spec show {id}"));
        needs.push(n);
    }
    for a in board.map(|b| list(b, "adrs")).unwrap_or(&[]) {
        let id = text(a, "id");
        if text(a, "state") != "proposed"
            || a.get("in_current") == Some(&Value::Bool(false))
            || !is_adr_id(&id)
            || waits(&needs, "adr", &id)
        {
            continue;
        }
        needs.push(accept_need(
            "adr",
            &id,
            format!("Accept {id}: {}?", clean_title(&id, &text(a, "title"))),
        ));
    }
    let items = supervisor
        .and_then(|s| s.get("last"))
        .map(|l| list(l, "items"))
        .unwrap_or(&[]);
    for (i, item) in items
        .iter()
        .filter(|x| text(x, "class") == "person")
        .enumerate()
    {
        let command = item
            .get("action")
            .map(|a| text(a, "command"))
            .unwrap_or_default();
        let target = accept_target(&command);
        if target
            .as_ref()
            .is_some_and(|t| waits(&needs, &t.kind, &t.id))
        {
            continue;
        }
        let key = opt_text(item, "key").unwrap_or_else(|| i.to_string());
        let why = text(item, "why");
        let mut n = match &target {
            Some(t) => {
                let mut n = accept_need(
                    &t.kind,
                    &t.id,
                    if why.is_empty() {
                        format!("Accept {}", t.id)
                    } else {
                        why
                    },
                );
                n.id = format!("sup:{key}");
                n
            }
            None => need(
                format!("sup:{key}"),
                "supervisor",
                if why.is_empty() {
                    "The supervisor waits on you".to_string()
                } else {
                    why
                },
            ),
        };
        if n.id.is_empty() || needs.iter().any(|x| x.id == n.id) {
            n.id = format!("sup:{key}#{i}");
        }
        n.adr = n.adr.or_else(|| opt_text(item, "adr"));
        if target.is_none() && !command.is_empty() {
            if !has_placeholder(&command) && read_only_argv(&command).is_ok() {
                n.buttons.push(Button {
                    label: "Run it".to_string(),
                    act: Action::Read {
                        command: command.clone(),
                    },
                    primary: false,
                    command: None,
                });
            }
            n.command = Some(command);
        }
        needs.push(n);
    }
    if let Some(next) = status
        .and_then(|s| s.get("next"))
        .filter(|n| !text(n, "text").is_empty())
    {
        let command = text(next, "command");
        let mut n = need("next".to_string(), "next", text(next, "text"));
        n.adr = opt_text(next, "adr");
        if !command.is_empty() {
            if has_placeholder(&command) {
                n.blocked = Some(
                    "it has a placeholder to fill in: ask Claude to work out the value and run it"
                        .to_string(),
                );
            } else if read_only_argv(&command).is_ok() {
                n.buttons.push(Button {
                    label: "Run it".to_string(),
                    act: Action::Read {
                        command: command.clone(),
                    },
                    primary: false,
                    command: None,
                });
            }
            n.command = Some(command);
        }
        needs.push(n);
    }
    let need_sources = [
        (SOURCE_ASKS, &facts.asks),
        (SOURCE_SPECS, &facts.specs),
        (SOURCE_BOARD, &facts.board),
        (SOURCE_SUPERVISOR, &facts.supervisor),
        (SOURCE_STATUS, &facts.status),
    ];
    let any_need_source = need_sources.iter().any(|(_, r)| r.is_ok());
    let for_you = needs.iter().filter(|n| n.kind != "next").count();

    // ── the loop ─────────────────────────────────────────────────────────────
    let lf = status.and_then(loop_facts);
    let off = off_main(finish);
    let loop_adr = lf
        .as_ref()
        .map(|l| text(l.entry, "adr"))
        .filter(|a| is_adr_id(a));
    let adr_completed = loop_adr
        .as_deref()
        .and_then(|a| board_adr(board, a))
        .is_some_and(|a| text(a, "status") == "completed");
    let checklist: Vec<Step> = lf
        .as_ref()
        .map(|l| {
            list(l.entry, "checklist")
                .iter()
                .map(|c| {
                    checklist_step(
                        c,
                        loop_adr.as_deref().unwrap_or("the ADR"),
                        l.previous,
                        adr_completed,
                        &off,
                    )
                })
                .collect()
        })
        .unwrap_or_default();

    // ── running work ─────────────────────────────────────────────────────────
    let mut running: Vec<Running> = Vec::new();
    if let Some(s) = status {
        for r in list(s, "runs") {
            let verb = [text(r, "verb"), text(r, "kind"), text(r, "command")]
                .into_iter()
                .find(|v| !v.is_empty())
                .unwrap_or_default();
            let target = [text(r, "target"), text(r, "adr"), text(r, "file")]
                .into_iter()
                .find(|v| !v.is_empty())
                .unwrap_or_default();
            let adr = opt_text(r, "adr").or_else(|| adr_in(&target));
            running.push(Running {
                kind: "run".to_string(),
                what: verb,
                target,
                adr,
                age_secs: r.get("age_secs").and_then(Value::as_u64),
            });
        }
        for a in list(s, "agents") {
            running.push(Running {
                kind: "agent".to_string(),
                what: text(a, "agent_type"),
                target: text(a, "agent_id"),
                adr: None,
                age_secs: a.get("age_secs").and_then(Value::as_u64),
            });
        }
        for t in list(s, "tasks")
            .iter()
            .filter(|t| matches!(text(t, "status").as_str(), "claimed" | "running"))
        {
            let name = text(t, "name");
            let adr = adr_in(&name.to_uppercase());
            running.push(Running {
                kind: "task".to_string(),
                what: name,
                target: text(t, "owner"),
                adr,
                age_secs: t.get("age_secs").and_then(Value::as_u64),
            });
        }
        for o in lf.as_ref().map(|l| l.others.as_slice()).unwrap_or(&[]) {
            let adr = Some(text(o, "adr")).filter(|a| is_adr_id(a));
            running.push(Running {
                kind: "loop".to_string(),
                what: format!("another session, stage {}", text(o, "stage")),
                target: text(o, "worktree"),
                adr,
                age_secs: o.get("age_secs").and_then(Value::as_u64),
            });
        }
    }

    // ── lanes ────────────────────────────────────────────────────────────────
    let release_open = release.is_some_and(|r| r.get("is_open") == Some(&Value::Bool(true)));
    let mut lanes: Vec<Lane> = Vec::new();
    let mut lane_for = |id: &str, release_item: Option<&Value>| {
        if lanes.iter().any(|l| l.adr == id) || !is_adr_id(id) {
            return;
        }
        let b = board_adr(board, id);
        let title = b
            .map(|a| clean_title(id, &text(a, "title")))
            .filter(|t| !t.is_empty())
            .or_else(|| release_item.map(|r| text(r, "title")))
            .unwrap_or_default();
        let (steps, notes) = match release_item {
            Some(r) => release_steps(
                &list(r, "missing")
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>(),
            ),
            None => (derived_steps(board, specs, id), Vec::new()),
        };
        let units = b.and_then(|a| a.get("units"));
        let progress = release_item.and_then(|r| r.get("progress"));
        let built_total = units
            .map(|u| count(u, "total"))
            .or_else(|| progress.map(|p| count(p, "built_total")))
            .unwrap_or(0);
        let built_done = units
            .map(|u| count(u, "done"))
            .or_else(|| progress.map(|p| count(p, "built_done")))
            .unwrap_or(0);
        lanes.push(Lane {
            adr: id.to_string(),
            title,
            status: b.map(|a| text(a, "status")).unwrap_or_default(),
            state: b.map(|a| text(a, "state")).unwrap_or_default(),
            in_release: release_item.is_some(),
            steps,
            notes,
            phases: units
                .map(|u| list(u, "phases"))
                .unwrap_or(&[])
                .iter()
                .map(|p| Phase {
                    id: text(p, "id"),
                    title: text(p, "title"),
                    built: p.get("built") == Some(&Value::Bool(true)),
                })
                .collect(),
            built_done,
            built_total,
            checklist: Vec::new(),
            running: Vec::new(),
        });
    };
    if release_open {
        for o in release.map(|r| list(r, "open")).unwrap_or(&[]) {
            lane_for(&text(o, "adr"), Some(o));
        }
    }
    if let Some(a) = &loop_adr {
        lane_for(a, None);
    }
    for o in lf.as_ref().map(|l| l.others.as_slice()).unwrap_or(&[]) {
        lane_for(&text(o, "adr"), None);
    }
    if !release_open {
        // With no release open, the ADRs in flight are the road: being built, or waiting to be accepted.
        for a in board.map(|b| list(b, "adrs")).unwrap_or(&[]) {
            if matches!(text(a, "state").as_str(), "building" | "proposed") {
                lane_for(&text(a, "id"), None);
            }
        }
    }
    let mut in_lane = false;
    if let Some(l) = loop_adr
        .as_deref()
        .and_then(|a| lanes.iter_mut().find(|l| l.adr == a))
    {
        l.checklist = checklist.clone();
        in_lane = true;
    }
    let (laned, loose): (Vec<Running>, Vec<Running>) = running.into_iter().partition(|r| {
        r.adr
            .as_deref()
            .is_some_and(|a| lanes.iter().any(|l| l.adr == a))
    });
    for r in laned {
        if let Some(l) = lanes
            .iter_mut()
            .find(|l| Some(l.adr.as_str()) == r.adr.as_deref())
        {
            l.running.push(r);
        }
    }
    let lane_gaps = gaps(&[
        (SOURCE_RELEASE, &facts.release),
        (SOURCE_BOARD, &facts.board),
        (SOURCE_STATUS, &facts.status),
    ]);

    // ── the loop's own card ──────────────────────────────────────────────────
    let loop_view = status.map(|_| match &lf {
        None => LoopView {
            recorded: false,
            previous: false,
            session: String::new(),
            adr: "none".to_string(),
            stage: String::new(),
            gate: "none".to_string(),
            age: String::new(),
            in_lane: false,
            checklist: Vec::new(),
            close: None,
            close_blocked: Some("no loop is recorded".to_string()),
            others: Vec::new(),
        },
        Some(l) => {
            let open: Vec<&Step> = checklist
                .iter()
                .filter(|c| c.status != "done" && c.closeout.is_none())
                .collect();
            let close_blocked = if l.previous {
                Some(PREVIOUS_LOOP.to_string())
            } else if let Some(first) = open.first() {
                Some(format!(
                    "{} checklist step{} not done (first: {})",
                    open.len(),
                    if open.len() == 1 { " is" } else { "s are" },
                    first.title
                ))
            } else {
                off.first()
                    .map(|f| format!("the work is not all on main yet: {}", f.what))
            };
            LoopView {
                recorded: true,
                previous: l.previous,
                session: text(l.entry, "session"),
                adr: Some(text(l.entry, "adr"))
                    .filter(|a| !a.is_empty())
                    .unwrap_or_else(|| "none".to_string()),
                stage: text(l.entry, "stage"),
                gate: Some(text(l.entry, "gate"))
                    .filter(|g| !g.is_empty())
                    .unwrap_or_else(|| "none".to_string()),
                age: text(l.entry, "age"),
                in_lane,
                checklist: if in_lane {
                    Vec::new()
                } else {
                    checklist.clone()
                },
                close: close_blocked.is_none().then_some(Action::StageDone),
                close_blocked,
                others: l
                    .others
                    .iter()
                    .map(|o| OtherLoop {
                        session: text(o, "session"),
                        adr: text(o, "adr"),
                        stage: text(o, "stage"),
                        age: text(o, "age"),
                        worktree: text(o, "worktree"),
                    })
                    .collect(),
            }
        }
    });

    // ── the header ───────────────────────────────────────────────────────────
    let mut chips = vec![match &facts.version {
        Some(v) => chip("hexa", v.clone(), "muted"),
        None => chip("hexa", "?", "unknown"),
    }];
    match status {
        Some(s) => {
            let g = s.get("git").cloned().unwrap_or(Value::Null);
            let (ahead, dirty) = (count(&g, "ahead"), count(&g, "dirty"));
            let mut value = String::new();
            if ahead > 0 {
                value.push_str(&format!("↑{ahead}"));
            }
            if dirty > 0 {
                value.push_str(&format!(
                    "{}{dirty} changed",
                    if value.is_empty() { "" } else { " · " }
                ));
            }
            let branch = Some(text(&g, "branch"))
                .filter(|b| !b.is_empty())
                .unwrap_or_else(|| "branch".to_string());
            chips.push(Chip {
                key: "branch".to_string(),
                label: branch,
                value: if value.is_empty() {
                    "✓".to_string()
                } else {
                    value
                },
                tone: if ahead > 0 || dirty > 0 { "warn" } else { "ok" }.to_string(),
            });
            let gate = lf
                .as_ref()
                .map(|l| text(l.entry, "gate"))
                .filter(|g| !g.is_empty());
            if let Some(passed) =
                gate.and_then(|g| s.get("gates")?.get(&g)?.get("passed")?.as_bool())
            {
                chips.push(chip(
                    "gate",
                    if passed { "green" } else { "red" },
                    if passed { "ok" } else { "bad" },
                ));
            }
        }
        None => chips.push(chip("branch", "?", "unknown")),
    }
    chips.push(match supervisor {
        Some(s) => {
            let on = s.get("service").and_then(|x| x.get("running")) == Some(&Value::Bool(true));
            chip(
                "supervisor",
                if on { "on" } else { "off" },
                if on { "ok" } else { "muted" },
            )
        }
        None => chip("supervisor", "?", "unknown"),
    });
    let n_running = loose.len() + lanes.iter().map(|l| l.running.len()).sum::<usize>();
    chips.push(match status {
        Some(_) => chip("running", n_running.to_string(), "muted"),
        None => chip("running", "?", "unknown"),
    });
    chips.push(if any_need_source {
        chip(
            "for you",
            for_you.to_string(),
            if for_you > 0 { "you" } else { "muted" },
        )
    } else {
        chip("for you", "?", "unknown")
    });

    PanelState {
        layout: LAYOUT.iter().map(|s| (*s).to_string()).collect(),
        project: status.map(|s| text(s, "project")).unwrap_or_default(),
        person: facts.person.clone(),
        header: Header { chips },
        needs: Part {
            value: any_need_source.then_some(needs),
            unavailable: gaps(&need_sources),
        },
        release: Part {
            value: release.map(build_release),
            unavailable: gaps(&[(SOURCE_RELEASE, &facts.release)]),
        },
        lanes: Part {
            value: (status.is_some() || board.is_some() || release.is_some()).then_some(lanes),
            unavailable: lane_gaps,
        },
        loop_: Part {
            value: loop_view,
            unavailable: gaps(&[(SOURCE_STATUS, &facts.status)]),
        },
        running: Part {
            value: status.map(|_| loose),
            unavailable: gaps(&[(SOURCE_STATUS, &facts.status)]),
        },
        finish: Part {
            value: finish.map(finish_items),
            unavailable: gaps(&[(SOURCE_FINISH, &facts.finish)]),
        },
        activity: facts.activity.clone(),
    }
}

fn steps_of(state: &PanelState) -> impl Iterator<Item = &Step> {
    let in_lanes = state
        .lanes
        .value
        .iter()
        .flatten()
        .flat_map(|l| l.checklist.iter());
    let in_loop = state.loop_.value.iter().flat_map(|l| l.checklist.iter());
    in_lanes.chain(in_loop)
}

/// Why hexa would refuse `action` in this state, or `None` when it may run.
/// The rules are hexa's own (loop_cmd.rs, finish::not_on_main) and the
/// pane's `blockedReason`; the builder applies the same ones to every button.
pub fn blocked_reason(action: &Action, state: &PanelState) -> Option<String> {
    match action {
        Action::TaskDone { n } => match steps_of(state).find(|s| s.n == *n) {
            None => Some(format!("this loop's checklist has no step {n}")),
            Some(s) => s.blocked.clone(),
        },
        Action::StageDone => match &state.loop_.value {
            None => Some(format!("the loop could not be read ({SOURCE_STATUS})")),
            Some(l) => l.close_blocked.clone(),
        },
        Action::Read { command } => has_placeholder(command).then(|| {
            format!("`{command}` has a placeholder to fill in: it is never run as it stands")
        }),
        Action::AcceptSpec { .. } | Action::AcceptAdr { .. } => {
            state.person.is_none().then(|| NO_PERSON.to_string())
        }
        Action::Answer { ask, option } => {
            let needs = state.needs.value.as_deref().unwrap_or(&[]);
            match needs
                .iter()
                .find(|n| n.ask.as_deref() == Some(ask.as_str()))
            {
                None => Some(format!("no open ask `{ask}`")),
                Some(n) if !n.buttons.iter().any(|b| &b.label == option) => {
                    Some(format!("`{ask}` does not offer \"{option}\""))
                }
                Some(_) => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_split_as_a_shell_would_and_nothing_is_expanded() {
        assert_eq!(
            split_args("hexa loop gate 'cargo test --test x'"),
            ["hexa", "loop", "gate", "cargo test --test x"]
        );
        assert_eq!(
            split_args("hexa status; touch x"),
            ["hexa", "status;", "touch", "x"]
        );
        assert_eq!(split_args("a \"b \\\" c\" ''"), ["a", "b \" c", ""]);
    }

    #[test]
    fn only_reading_verbs_are_read_only() {
        for ok in [
            "hexa status",
            "status --json",
            "hexa adr board --json",
            "hexa spec verify ADR-1",
            "hexa ask list",
            "hexa loop",
            "hexa --version",
            "hexa spend --runs",
        ] {
            assert!(read_only_argv(ok).is_ok(), "{ok}");
        }
        for no in [
            "touch x",
            "hexa plan drafts clear",
            "hexa loop gate true",
            "hexa spec accept ADR-1",
            "hexa status; touch x",
            "",
            "hexa",
            "hexa adr doctor --fix",
            "git push",
            "hexa spec verify --prove ADR-1",
            "hexa loop task done 1",
        ] {
            assert!(read_only_argv(no).is_err(), "{no}");
        }
    }

    #[test]
    fn a_placeholder_is_seen_wherever_it_is() {
        assert!(has_placeholder("hexa loop gate '<test command>'"));
        assert!(has_placeholder("hexa spec tests ADR-1 --crate <dir>"));
        assert!(!has_placeholder("hexa spec verify ADR-1"));
        assert!(!has_placeholder("a > b"));
    }

    #[test]
    fn the_allow_list_text_names_every_action() {
        let t = allow_list_text();
        for a in ALLOW_LIST {
            assert!(t.contains(a), "{a}: {t}");
        }
    }

    #[test]
    fn nothing_read_is_every_part_unavailable_and_none_empty() {
        let s = build_state(&PanelFacts::default());
        assert!(s.needs.value.is_none() && s.needs.unavailable.len() == 5);
        assert!(
            s.release.value.is_none()
                && s.lanes.value.is_none()
                && s.loop_.value.is_none()
                && s.running.value.is_none()
                && s.finish.value.is_none()
        );
        assert!(
            s.header
                .chips
                .iter()
                .filter(|c| c.tone == "unknown")
                .count()
                >= 4
        );
    }

    #[test]
    fn an_unaccepted_spec_has_no_button_when_no_person_is_named() {
        let f = PanelFacts {
            specs: Ok(
                serde_json::json!([{"adr": "ADR-1", "feature": "f", "acceptance": "none", "scenarios": 2}]),
            ),
            ..PanelFacts::default()
        };
        let s = build_state(&f);
        let n = &s.needs.value.as_ref().unwrap()[0];
        assert!(n.buttons.is_empty() && n.blocked.as_deref() == Some(NO_PERSON));
        let named = build_state(&PanelFacts {
            person: Some("A Person".into()),
            ..f
        });
        assert_eq!(
            named.needs.value.unwrap()[0].buttons[0].act,
            Action::AcceptSpec {
                adr: "ADR-1".into()
            }
        );
    }

    #[test]
    fn an_unknown_action_does_not_parse() {
        assert!(serde_json::from_str::<Action>(r#"{"action":"shell","command":"x"}"#).is_err());
        assert!(
            serde_json::from_str::<Action>(r#"{"action":"read","command":"x","extra":1}"#).is_err()
        );
        assert_eq!(
            serde_json::from_str::<Action>(r#"{"action":"task_done","n":3}"#).unwrap(),
            Action::TaskDone { n: 3 }
        );
        assert_eq!(
            serde_json::to_string(&Action::StageDone).unwrap(),
            r#"{"action":"stage_done"}"#
        );
    }
}
