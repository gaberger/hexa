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

/// The `PanelState` of what was read.
pub fn build_state(_facts: &PanelFacts) -> PanelState {
    todo!("ADR-2612051106")
}

/// Why hexa would refuse `action` in this state, or `None` when it may run.
pub fn blocked_reason(_action: &Action, _state: &PanelState) -> Option<String> {
    todo!("ADR-2612051106")
}
