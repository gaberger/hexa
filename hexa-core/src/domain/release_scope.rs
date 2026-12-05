//! A release is the set of ADRs that name it, and it ships when they are
//! done (ADR-2612031602). Pure: the adapter reads the ADRs, the evidence and
//! the workplans, and the tags.

use serde::{Deserialize, Serialize};

/// A release version, MAJOR.MINOR.PATCH: hexa tags `YY.M.N` with `scripts/release.sh`, other projects use any semver (`v` optional).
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
pub fn parse_version(s: &str) -> Option<Version> {
    let s = s.trim();
    let s = s.strip_prefix('v').unwrap_or(s);
    let mut it = s.split('.');
    let mut num = || -> Option<u32> {
        let p = it.next()?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        p.parse().ok()
    };
    let v = Version { major: num()?, minor: num()?, patch: num()? };
    it.next().is_none().then_some(v)
}

/// The release an ADR names in its `**Release:**` header line (§1).
pub fn release_of(adr_text: &str) -> Option<Version> {
    adr_text.lines().find_map(|l| l.strip_prefix("**Release:**")).and_then(|rest| parse_version(rest.trim().trim_matches('`')))
}

/// The open release: the lowest named version above the newest tag (§2).
pub fn open_release(named: &[Version], latest_tag: Option<&Version>) -> Option<Version> {
    named.iter().filter(|v| latest_tag.is_none_or(|t| *v > t)).min().copied()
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
pub fn scope(release: &Version, adrs: &[ScopedAdr], plans: &[WorkplanFacts]) -> ReleaseScope {
    let mut out = ReleaseScope { release: *release, done: Vec::new(), open: Vec::new(), deferred: Vec::new() };
    for a in adrs {
        if a.release != Some(*release) {
            if a.deferred_from.contains(release) {
                out.deferred.push(a.id.clone());
            }
            continue;
        }
        let phases: Vec<(&WorkplanFacts, &String)> = plans
            .iter()
            .filter(|p| p.adr.as_deref() == Some(a.id.as_str()))
            .flat_map(|p| p.open_phases.iter().map(move |ph| (p, ph)))
            .collect();
        if a.done && phases.is_empty() {
            out.done.push(a.id.clone());
            continue;
        }
        let mut missing = a.missing.clone();
        missing.extend(phases.iter().map(|(p, ph)| format!("workplan {} phase {ph} is not done", p.id)));
        let command = if !a.done && !a.next.is_empty() {
            a.next.clone()
        } else if let Some((p, _)) = phases.first() {
            format!("hexa plan reconcile {}", p.id)
        } else {
            a.next.clone()
        };
        out.open.push(OpenItem { adr: a.id.clone(), title: a.title.clone(), missing, command });
    }
    out
}

/// Workplans no release holds: their ADR names none, or they name no ADR (§8).
pub fn unscheduled_plans(adrs: &[ScopedAdr], plans: &[WorkplanFacts]) -> Vec<String> {
    plans
        .iter()
        .filter(|p| match &p.adr {
            None => true,
            Some(id) => adrs.iter().find(|a| &a.id == id).is_none_or(|a| a.release.is_none()),
        })
        .map(|p| p.id.clone())
        .collect()
}
