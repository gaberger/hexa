//! What a gate or evidence command may reach, and what it ran under
//! (ADR-2611291346 §1, §2, §3, §4, §5, §8, §9).
//!
//! `resolve_policy` turns `.hexa/project.json → sandbox`, the worktree, the
//! build caches and the home directory into a [`ConfinementPolicy`];
//! `resolve_adapter` turns the setting, the platform and each adapter's probe
//! into the adapter that wraps the command and the label the run records.
//! Both are pure: no file, no environment, no clock, no process, no network.
//! The caller reads those and passes them in.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The names `sandbox.adapter` accepts.
pub const ADAPTER_NAMES: [&str; 5] = ["none", "landlock", "container", "sandbox-exec", "auto"];

/// The variables every gate keeps (decision 2). A trailing `*` matches a prefix.
pub const DEFAULT_ENV: [&str; 16] = [
    "PATH",
    "HOME",
    "USER",
    "LANG",
    "LC_*",
    "TERM",
    "TZ",
    "TMPDIR",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "CARGO_TARGET_DIR",
    "GOPATH",
    "GOCACHE",
    "HEXA_TEST_*",
    "HEXA_BIN",
    "HEXA_NO_SKIP",
];

/// What no gate reads unless the project says otherwise (decision 2), under `~`.
pub const DEFAULT_DENY_READ: [&str; 10] = [
    "~/.ssh",
    "~/.aws",
    "~/.azure",
    "~/.config/gcloud",
    "~/.kube",
    "~/.docker/config.json",
    "~/.netrc",
    "~/.gnupg",
    "~/.git-credentials",
    "~/.config/gh",
];

/// The label a run records when the project's runner ran it (decision 8).
pub const REMOTE: &str = "remote";
/// The label a run records when the managed harness confines it (decision 8).
pub const HARNESS: &str = "harness";

/// `.hexa/project.json → sandbox`, as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_allow: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow_hosts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub write_allow: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deny_read: Vec<String>,
    /// The container runtime and image the `container` adapter uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<ContainerSpec>,
}

/// `sandbox.container`: which runtime runs the command, in which image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContainerSpec {
    pub runtime: String,
    pub image: String,
}

/// Which variables reach the command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvPolicy {
    /// Only these names; a trailing `*` matches a prefix.
    Allow(Vec<String>),
    /// `env_allow: ["*"]`: the whole environment, and the run says so.
    Inherited,
}

/// What a confined command may reach.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfinementPolicy {
    /// The setting with the default applied: one of [`ADAPTER_NAMES`], or the
    /// unknown name as written, which [`resolve_adapter`] refuses.
    pub adapter: String,
    /// Whether the project named the adapter itself (decision 8).
    pub named: bool,
    pub env: EnvPolicy,
    /// Hosts the egress proxy lets through; loopback is always allowed inside.
    pub allow_hosts: Vec<String>,
    /// Where the command may write, besides its run's temporary directory.
    pub writable: Vec<PathBuf>,
    /// What the command may not read.
    pub deny_read: Vec<PathBuf>,
    pub container: Option<ContainerSpec>,
}

/// One command to start: the shell text, where, its run's temporary
/// directory, and the whole environment it starts with: the caller's
/// variables the policy keeps, and the ones hexa sets on this command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateCommand {
    pub shell: String,
    pub dir: PathBuf,
    pub tmp: PathBuf,
    #[serde(default)]
    pub env: Vec<(String, String)>,
}

impl GateCommand {
    /// The run's control directory, beside `tmp`: the adapter's own, never
    /// writable to the command.
    pub fn ctl(&self) -> PathBuf {
        self.tmp
            .parent()
            .map(|p| p.join("ctl"))
            .unwrap_or_else(|| self.tmp.join("ctl"))
    }
}

/// Whether an adapter can confine on this machine now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Availability {
    Available,
    Unavailable(String),
}

/// A confinement that cannot be applied, with the setting that changes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfinementError {
    pub code: String,
    pub reason: String,
    pub setting: String,
}

impl std::fmt::Display for ConfinementError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: {} (setting: {})",
            self.code, self.reason, self.setting
        )
    }
}

impl std::error::Error for ConfinementError {}

/// The platform `auto` chooses for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    MacOs,
    Other,
}

/// Which adapter wraps the command, and what the run records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    /// The adapter that wraps: "none", "landlock", "container" or "sandbox-exec".
    pub adapter: String,
    /// What the run records after `confined:`.
    pub confined: String,
    /// The first line a run prints when `auto` fell back to `none`.
    pub note: Option<String>,
}

/// What a run says it ran under (decision 5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfinedAs {
    pub confined: String,
    pub env_inherited: bool,
    pub note: Option<String>,
}

/// A record's `confined` field, read (decision 5): only a kernel or
/// container adapter counts as confined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confined {
    By(String),
    Unconfined,
    Remote,
    Harness,
    Unknown,
}

impl Confined {
    /// Whether hexa confined the run itself, with a kernel or container adapter.
    pub fn is_confined(&self) -> bool {
        matches!(self, Confined::By(_))
    }
}

/// `~` and `~/…` under `home`; anything else as written.
fn expand_home(p: &str, home: &Path) -> PathBuf {
    if p == "~" {
        home.to_path_buf()
    } else if let Some(rest) = p.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(p)
    }
}

fn push_unique<T: PartialEq>(v: &mut Vec<T>, x: T) {
    if !v.contains(&x) {
        v.push(x);
    }
}

/// Whether `name` matches `pattern`, where a trailing `*` matches a prefix.
fn env_matches(pattern: &str, name: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => name.starts_with(prefix),
        None => pattern == name,
    }
}

/// Whether `host` is loopback: `localhost`, `127.0.0.0/8` or `::1`.
fn is_loopback(host: &str) -> bool {
    let h = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    h == "localhost"
        || h == "::1"
        || h.split('.').next() == Some("127") && h.split('.').count() == 4
}

/// The policy for `config`, with the defaults of decision 2 and the default
/// adapter of decision 9.
pub fn resolve_policy(
    config: &SandboxConfig,
    worktree: &Path,
    caches: &[PathBuf],
    home: &Path,
) -> ConfinementPolicy {
    let named = config
        .adapter
        .as_deref()
        .is_some_and(|a| !a.trim().is_empty());
    let adapter = if named {
        config
            .adapter
            .clone()
            .unwrap_or_default()
            .trim()
            .to_string()
    } else {
        "auto".to_string()
    };
    let env = if config.env_allow.iter().any(|e| e.trim() == "*") {
        EnvPolicy::Inherited
    } else {
        let mut names: Vec<String> = DEFAULT_ENV.iter().map(|s| s.to_string()).collect();
        for e in &config.env_allow {
            push_unique(&mut names, e.trim().to_string());
        }
        EnvPolicy::Allow(names)
    };
    let mut allow_hosts = Vec::new();
    for h in &config.allow_hosts {
        let h = h.trim().to_ascii_lowercase();
        if !h.is_empty() {
            push_unique(&mut allow_hosts, h);
        }
    }
    let mut writable = vec![worktree.to_path_buf()];
    for c in caches {
        push_unique(&mut writable, c.clone());
    }
    for w in &config.write_allow {
        push_unique(&mut writable, expand_home(w.trim(), home));
    }
    let mut deny_read: Vec<PathBuf> = DEFAULT_DENY_READ
        .iter()
        .map(|p| expand_home(p, home))
        .collect();
    for d in &config.deny_read {
        push_unique(&mut deny_read, expand_home(d.trim(), home));
    }
    ConfinementPolicy {
        adapter,
        named,
        env,
        allow_hosts,
        writable,
        deny_read,
        container: config.container.clone(),
    }
}

impl ConfinementPolicy {
    /// Whether the variable `name` reaches the command.
    pub fn keeps(&self, name: &str) -> bool {
        match &self.env {
            EnvPolicy::Inherited => true,
            EnvPolicy::Allow(names) => names.iter().any(|p| env_matches(p, name)),
        }
    }

    /// The variables of `vars` that reach the command.
    pub fn env_from<I: IntoIterator<Item = (String, String)>>(
        &self,
        vars: I,
    ) -> Vec<(String, String)> {
        vars.into_iter().filter(|(k, _)| self.keeps(k)).collect()
    }

    pub fn env_inherited(&self) -> bool {
        self.env == EnvPolicy::Inherited
    }

    /// Whether a connection to `host` is let through: loopback inside the
    /// confinement always is, any other host only when `allow_hosts` names it.
    pub fn allows_host(&self, host: &str) -> bool {
        is_loopback(host) || self.proxy_allows(host)
    }

    /// Whether the egress proxy lets a connection to `host` out. Only
    /// `allow_hosts` counts: the host's loopback is not the confinement's.
    pub fn proxy_allows(&self, host: &str) -> bool {
        let h = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim_end_matches('.')
            .to_ascii_lowercase();
        self.allow_hosts.contains(&h)
    }

    /// This policy with `hosts` added to `allow_hosts`, for one process alone (decision 6).
    pub fn with_hosts(&self, hosts: &[String]) -> ConfinementPolicy {
        let mut p = self.clone();
        for h in hosts {
            let h = h.trim().to_ascii_lowercase();
            if !h.is_empty() {
                push_unique(&mut p.allow_hosts, h);
            }
        }
        p
    }

    /// This policy with `vars` added to the environment allowlist, for one
    /// process alone: names hexa itself sets on the command.
    pub fn with_env(&self, vars: &[&str]) -> ConfinementPolicy {
        let mut p = self.clone();
        if let EnvPolicy::Allow(names) = &mut p.env {
            for v in vars {
                push_unique(names, v.to_string());
            }
        }
        p
    }

    /// What a run under this policy and `resolution` records.
    pub fn confined_as(&self, resolution: &Resolution) -> ConfinedAs {
        ConfinedAs {
            confined: resolution.confined.clone(),
            env_inherited: self.env_inherited(),
            note: resolution.note.clone(),
        }
    }
}

/// The adapter `auto` tries on `platform`, if any.
fn platform_adapter(platform: Platform) -> Option<&'static str> {
    match platform {
        Platform::Linux => Some("landlock"),
        Platform::MacOs => Some("sandbox-exec"),
        Platform::Other => None,
    }
}

/// The adapter for `policy` on `platform`, given each adapter's probe
/// (decisions 3, 4 and 8). Under managed mode with no adapter named, hexa
/// wraps with none and records that the harness confines.
pub fn resolve_adapter(
    policy: &ConfinementPolicy,
    platform: Platform,
    managed: bool,
    probe: &dyn Fn(&str) -> Availability,
) -> Result<Resolution, ConfinementError> {
    let name = policy.adapter.as_str();
    if !ADAPTER_NAMES.contains(&name) {
        return Err(ConfinementError {
            code: "unknown-adapter".into(),
            reason: format!(
                "`{name}` is not an adapter; the accepted names are {}",
                ADAPTER_NAMES.join(", ")
            ),
            setting: "sandbox.adapter".into(),
        });
    }
    if managed && !policy.named {
        return Ok(Resolution {
            adapter: "none".into(),
            confined: HARNESS.into(),
            note: None,
        });
    }
    match name {
        "none" => Ok(Resolution {
            adapter: "none".into(),
            confined: "none".into(),
            note: None,
        }),
        "auto" => {
            let Some(a) = platform_adapter(platform) else {
                return Ok(Resolution {
                    adapter: "none".into(),
                    confined: "none".into(),
                    note: Some("confinement: none (auto: no adapter for this platform)".into()),
                });
            };
            match probe(a) {
                Availability::Available => Ok(Resolution {
                    adapter: a.into(),
                    confined: a.into(),
                    note: None,
                }),
                Availability::Unavailable(reason) => Ok(Resolution {
                    adapter: "none".into(),
                    confined: "none".into(),
                    note: Some(format!(
                        "confinement: none (auto: {a} unavailable: {reason})"
                    )),
                }),
            }
        }
        named => match probe(named) {
            Availability::Available => Ok(Resolution {
                adapter: named.into(),
                confined: named.into(),
                note: None,
            }),
            Availability::Unavailable(reason) => Err(ConfinementError {
                code: "confinement-unavailable".into(),
                reason: format!("{named} cannot confine here: {reason}"),
                setting: "sandbox.adapter".into(),
            }),
        },
    }
}

impl ConfinedAs {
    /// What a commit's `Gate:` trailer and a run's result say: `confined: <adapter>`,
    /// and `; env: inherited` when the whole environment was handed over.
    pub fn trailer(&self) -> String {
        if self.env_inherited {
            format!("confined: {}; env: inherited", self.confined)
        } else {
            format!("confined: {}", self.confined)
        }
    }
}

/// A record's `confined` value, read; a missing or unknown one is [`Confined::Unknown`].
pub fn read_confined(value: Option<&str>) -> Confined {
    match value.map(str::trim) {
        Some("none") => Confined::Unconfined,
        Some(REMOTE) => Confined::Remote,
        Some(HARNESS) => Confined::Harness,
        Some(a @ ("landlock" | "container" | "sandbox-exec")) => Confined::By(a.to_string()),
        _ => Confined::Unknown,
    }
}
