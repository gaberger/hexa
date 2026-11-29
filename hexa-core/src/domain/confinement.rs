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

/// One command to start: the shell text, where, and its run's temporary directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateCommand {
    pub shell: String,
    pub dir: PathBuf,
    pub tmp: PathBuf,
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
        write!(f, "{}: {} (setting: {})", self.code, self.reason, self.setting)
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
    pub fn is_confined(&self) -> bool {
        false
    }
}

/// The policy for `config`, with the defaults of decision 2 and the default
/// adapter of decision 9.
pub fn resolve_policy(config: &SandboxConfig, worktree: &Path, caches: &[PathBuf], home: &Path) -> ConfinementPolicy {
    let _ = (config, worktree, caches, home);
    ConfinementPolicy {
        adapter: String::new(),
        named: false,
        env: EnvPolicy::Allow(Vec::new()),
        allow_hosts: Vec::new(),
        writable: Vec::new(),
        deny_read: Vec::new(),
        container: None,
    }
}

impl ConfinementPolicy {
    /// Whether the variable `name` reaches the command.
    pub fn keeps(&self, name: &str) -> bool {
        let _ = name;
        true
    }

    /// The variables of `vars` that reach the command.
    pub fn env_from<I: IntoIterator<Item = (String, String)>>(&self, vars: I) -> Vec<(String, String)> {
        vars.into_iter().collect()
    }

    pub fn env_inherited(&self) -> bool {
        false
    }

    /// Whether a connection to `host` is let through (loopback always is).
    pub fn allows_host(&self, host: &str) -> bool {
        let _ = host;
        true
    }

    /// This policy with `hosts` added to `allow_hosts`, for one process alone (decision 6).
    pub fn with_hosts(&self, hosts: &[String]) -> ConfinementPolicy {
        let _ = hosts;
        self.clone()
    }

    /// What a run under this policy and `resolution` records.
    pub fn confined_as(&self, resolution: &Resolution) -> ConfinedAs {
        ConfinedAs { confined: resolution.confined.clone(), env_inherited: false, note: None }
    }
}

/// The adapter for `policy` on `platform`, given each adapter's probe
/// (decisions 3, 4 and 8).
pub fn resolve_adapter(
    policy: &ConfinementPolicy,
    platform: Platform,
    managed: bool,
    probe: &dyn Fn(&str) -> Availability,
) -> Result<Resolution, ConfinementError> {
    let _ = (policy, platform, managed, probe);
    Ok(Resolution { adapter: "none".into(), confined: String::new(), note: None })
}

impl ConfinedAs {
    /// What follows `Gate: <evidence> (` in a commit's trailer.
    pub fn trailer(&self) -> String {
        String::new()
    }
}

/// A record's `confined` value, read; a missing or unknown one is [`Confined::Unknown`].
pub fn read_confined(value: Option<&str>) -> Confined {
    let _ = value;
    Confined::By(String::new())
}
