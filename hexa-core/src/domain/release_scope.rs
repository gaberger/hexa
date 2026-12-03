//! A release is the set of ADRs that name it, and it ships when they are
//! done (ADR-2612031602). Pure: the adapter reads the ADRs, the evidence and
//! the workplans, and the tags.

use serde::{Deserialize, Serialize};

/// A release version, `YY.M.N` as `scripts/release.sh` tags it (`v` optional).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// `26.12.2` or `v26.12.2`; anything else is `None`.
pub fn parse_version(_s: &str) -> Option<Version> {
    None
}

/// The release an ADR names in its `**Release:**` header line (§1).
pub fn release_of(_adr_text: &str) -> Option<Version> {
    None
}

/// The open release: the lowest named version above the newest tag (§2).
pub fn open_release(_named: &[Version], _latest_tag: Option<&Version>) -> Option<Version> {
    None
}

/// What the adapter reads about one ADR.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ScopedAdr {
    pub id: String,
    pub title: String,
    pub release: Option<Version>,
    /// Completed, or built by the board's evidence with its spec verifying, nothing pending.
    pub done: bool,
    /// What is missing, in words, when not done (spec, sealed tests, scenarios, status).
    pub missing: Vec<String>,
    /// The one command that closes the next missing thing.
    pub next: String,
    /// Releases it was deferred from, by its dated notes.
    pub deferred_from: Vec<Version>,
}

/// What the adapter reads about one workplan.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WorkplanFacts {
    pub id: String,
    pub adr: Option<String>,
    /// Phases not done.
    pub open_phases: Vec<String>,
}

/// One thing that holds a release open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenItem {
    pub adr: String,
    pub title: String,
    pub missing: Vec<String>,
    pub command: String,
}

/// Where a release stands (§2, §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseScope {
    pub release: Version,
    pub done: Vec<String>,
    pub open: Vec<OpenItem>,
    pub deferred: Vec<String>,
}

/// The release's scope: each ADR naming it, done or open, with its
/// workplan's open phases counted against it (§8); and the ADRs deferred from it.
pub fn scope(release: &Version, _adrs: &[ScopedAdr], _plans: &[WorkplanFacts]) -> ReleaseScope {
    ReleaseScope { release: *release, done: Vec::new(), open: Vec::new(), deferred: Vec::new() }
}

/// Workplans no release holds: their ADR names none, or they name no ADR (§8).
pub fn unscheduled_plans(_adrs: &[ScopedAdr], _plans: &[WorkplanFacts]) -> Vec<String> {
    Vec::new()
}
