//! The one builder every gate and evidence command goes through
//! (ADR-2611291346 §1, §4, §5, §8).
//!
//! It reads `.hexa/project.json → sandbox` for the directory the command runs
//! in, resolves the policy and the adapter in the domain
//! (`hexa_core::ports::confinement`), and asks the resolved adapter behind the
//! [`Confinement`](crate::ports::Confinement) port to wrap the command. It
//! never falls back in silence: a named adapter that cannot confine is an
//! error, and only `auto` may resolve to `none`, with a note that every run
//! prints first.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use hexa_core::ports::confinement::{
    resolve_adapter, resolve_policy, Availability, ConfinedAs, ConfinementError, ConfinementPolicy,
    GateCommand, Platform, Resolution, SandboxConfig, REMOTE,
};

use crate::ports::Confinement;

/// What a caller adds for one command: hosts its process alone may reach,
/// variables hexa sets on it, and the project whose `sandbox` section
/// applies when it is not the directory the command runs in.
#[derive(Debug, Clone, Default)]
pub struct Extra {
    pub hosts: Vec<String>,
    pub env: Vec<(String, String)>,
    pub config_root: Option<PathBuf>,
    /// Paths this command alone may write, beside the policy's.
    pub writable: Vec<PathBuf>,
    /// The adapter this command alone runs under, in place of the
    /// project's, as a choice the person made: recorded as named, so `none`
    /// is never mistaken for `auto` finding nothing (decision 8).
    pub adapter: Option<String>,
}

/// A run's private directories: `tmp/` (the command's `TMPDIR`, writable to
/// it) and `ctl/` (the adapter's own, never writable to the command).
/// Removed when dropped, so a caller keeps it until the command has ended.
#[derive(Debug)]
pub struct RunDirs {
    base: PathBuf,
}

impl RunDirs {
    fn new() -> Result<RunDirs, ConfinementError> {
        static N: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        // Short: a run nested in another puts its directory under the outer
        // one's `TMPDIR`, and a Unix socket a test makes in a tempdir there
        // must stay under the 104-byte address limit. The low 32 bits of the
        // clock keep a recycled pid from meeting a stale directory.
        let base = std::env::temp_dir().join(format!(
            "hg-{:x}-{:x}{:08x}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            nanos as u32
        ));
        let made = std::fs::create_dir_all(base.join("tmp"))
            .and_then(|_| std::fs::create_dir_all(base.join("ctl")));
        if let Err(e) = made {
            return Err(err(
                "confinement-setup",
                format!("cannot make the run's directory {}: {e}", base.display()),
                "TMPDIR",
            ));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for d in [&base, &base.join("ctl")] {
                let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700));
            }
        }
        Ok(RunDirs { base })
    }

    pub fn tmp(&self) -> PathBuf {
        self.base.join("tmp")
    }

    pub fn ctl(&self) -> PathBuf {
        self.base.join("ctl")
    }
}

impl Drop for RunDirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

/// A wrapped command, what it runs under, and its directories. Keep it
/// alive until the command has ended.
pub struct GateRun {
    pub cmd: tokio::process::Command,
    pub confined: ConfinedAs,
    pub dirs: RunDirs,
}

impl GateRun {
    /// The command as a blocking one, for callers that do not run async.
    pub fn into_std(self) -> (std::process::Command, ConfinedAs, RunDirs) {
        (self.cmd.into_std(), self.confined, self.dirs)
    }
}

fn err(code: &str, reason: String, setting: &str) -> ConfinementError {
    ConfinementError {
        code: code.into(),
        reason,
        setting: setting.into(),
    }
}

fn platform() -> Platform {
    if cfg!(target_os = "linux") {
        Platform::Linux
    } else if cfg!(target_os = "macos") {
        Platform::MacOs
    } else {
        Platform::Other
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// `.hexa/project.json → sandbox` of the nearest project at or above `dir`;
/// the default when there is none. A section that does not parse is an
/// error, never the default.
fn sandbox_config(dir: &Path) -> Result<SandboxConfig, ConfinementError> {
    let mut at = Some(dir);
    while let Some(d) = at {
        let pj = d.join(".hexa/project.json");
        if let Ok(text) = std::fs::read_to_string(&pj) {
            let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
                err(
                    "bad-sandbox",
                    format!("{} is not JSON: {e}", pj.display()),
                    "sandbox",
                )
            })?;
            return match v.get("sandbox") {
                None | Some(serde_json::Value::Null) => Ok(SandboxConfig::default()),
                Some(s) => serde_json::from_value(s.clone())
                    .map_err(|e| err("bad-sandbox", format!("{}: {e}", pj.display()), "sandbox")),
            };
        }
        at = d.parent();
    }
    Ok(SandboxConfig::default())
}

/// The build caches a command in `dir` may write: `target/` (or
/// `CARGO_TARGET_DIR`), the package caches under `CARGO_HOME` and `GOPATH`,
/// Go's build cache, and `node_modules/`.
pub fn caches(dir: &Path, home: &Path) -> Vec<PathBuf> {
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let mut v = vec![dir.join("target"), dir.join("node_modules")];
    v.extend(var("CARGO_TARGET_DIR"));
    v.push(var("CARGO_HOME").unwrap_or_else(|| home.join(".cargo")));
    v.push(var("GOPATH").unwrap_or_else(|| home.join("go")));
    v.push(var("GOCACHE").unwrap_or_else(|| home.join(".cache/go-build")));
    v
}

/// Set by a caller that runs one command unconfined by the person's choice
/// (`hexa adr gates` for an `adr.unconfined` entry), to the reason. A hexa
/// started under it runs its own gates unconfined too, so a gate whose tests
/// start a confinement (`hexa spec verify`) is not refused one level down.
/// Only the process it is set for reads it: the gates it starts get the
/// allowlisted environment, which leaves it out. Inside a confinement it
/// lifts nothing, because the kernel's rules on the outer command still hold.
pub const UNCONFINED_BY: &str = "HEXA_UNCONFINED_BY";

fn unconfined_by() -> Option<String> {
    std::env::var(UNCONFINED_BY)
        .ok()
        .map(|w| w.trim().to_string())
        .filter(|w| !w.is_empty())
}

/// The policy for a command in `dir`, with `extra`'s hosts, and
/// `unconfined`, the reason [`UNCONFINED_BY`] gave.
fn policy_for_with(
    dir: &Path,
    extra: &Extra,
    unconfined: Option<&str>,
) -> Result<ConfinementPolicy, ConfinementError> {
    let root = extra
        .config_root
        .clone()
        .unwrap_or_else(|| dir.to_path_buf());
    let config = sandbox_config(&root)?;
    let home = home();
    let mut policy =
        resolve_policy(&config, dir, &caches(dir, &home), &home).with_hosts(&extra.hosts);
    for w in &extra.writable {
        if !policy.writable.contains(w) {
            policy.writable.push(w.clone());
        }
    }
    if let Some(a) = &extra.adapter {
        policy.adapter = a.clone();
        policy.named = true;
    } else if unconfined.is_some() {
        policy.adapter = "none".into();
        policy.named = true;
    }
    Ok(policy)
}

fn probe_of(adapters: &[Arc<dyn Confinement>], name: &str) -> Availability {
    adapters
        .iter()
        .find(|a| a.name() == name)
        .map(|a| a.probe())
        .unwrap_or_else(|| {
            Availability::Unavailable(format!("this hexa was built without the {name} adapter"))
        })
}

/// `dir` from the process's working directory: a relative one finds no
/// project above it and names nothing an adapter that changes directory
/// can find again.
fn absolute(dir: &Path) -> PathBuf {
    std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf())
}

/// Which adapter a command in `dir` would run under, and what its run would
/// record, without starting anything (decision 4: a refusal comes before
/// the command starts).
pub fn resolve(
    dir: &Path,
    extra: &Extra,
) -> Result<(ConfinementPolicy, Resolution), ConfinementError> {
    resolve_with(dir, extra, unconfined_by().as_deref())
}

fn resolve_with(
    dir: &Path,
    extra: &Extra,
    unconfined: Option<&str>,
) -> Result<(ConfinementPolicy, Resolution), ConfinementError> {
    let policy = policy_for_with(&absolute(dir), extra, unconfined)?;
    let adapters = crate::confinements();
    let managed = hexa_infer::managed::active().is_some();
    let mut r = resolve_adapter(&policy, platform(), managed, &|n| probe_of(&adapters, n))?;
    if let (None, None, Some(why)) = (&extra.adapter, &r.note, unconfined) {
        r.note = Some(format!("runs unconfined: {why}"));
    }
    Ok((policy, r))
}

/// What a command in `dir` would record, or why it cannot run.
pub fn confined_as(dir: &Path) -> Result<ConfinedAs, ConfinementError> {
    resolve(dir, &Extra::default()).map(|(p, r)| p.confined_as(&r))
}

/// What a run on the project's own runner records (decision 8): hexa did
/// not wrap it, and the runner's confinement is the runner's.
pub fn remote() -> ConfinedAs {
    ConfinedAs {
        confined: REMOTE.into(),
        env_inherited: false,
        note: None,
    }
}

/// `shell` in `dir`, wrapped by the resolved adapter.
pub fn gate_command(shell: &str, dir: &Path) -> Result<GateRun, ConfinementError> {
    gate_command_with(shell, dir, &Extra::default())
}

/// `shell` in `dir`, wrapped by the resolved adapter, with `extra`.
pub fn gate_command_with(
    shell: &str,
    dir: &Path,
    extra: &Extra,
) -> Result<GateRun, ConfinementError> {
    let dir = &absolute(dir);
    let (policy, res) = resolve(dir, extra)?;
    let adapters = crate::confinements();
    let adapter = adapters
        .iter()
        .find(|a| a.name() == res.adapter)
        .cloned()
        .ok_or_else(|| {
            err(
                "confinement-unavailable",
                format!("no {} adapter is wired", res.adapter),
                "sandbox.adapter",
            )
        })?;
    let dirs = RunDirs::new()?;
    let managed = hexa_infer::managed::active().is_some();
    let removed = managed_child_env_removals();
    let mut env: Vec<(String, String)> = policy
        .env_from(std::env::vars())
        .into_iter()
        .filter(|(k, _)| !removed.contains(k) && k != "TMPDIR")
        .collect();
    for (k, v) in &extra.env {
        env.retain(|(e, _)| e != k);
        env.push((k.clone(), v.clone()));
    }
    env.push(("TMPDIR".into(), dirs.tmp().display().to_string()));
    // A managed run's command starts with stdin closed, so the lowest
    // descriptor it opens is never one hexa held (ADR-2610281500 §7).
    let shell = if managed {
        format!("exec 0<&-; {shell}")
    } else {
        shell.to_string()
    };
    let cmd = GateCommand {
        shell,
        dir: dir.to_path_buf(),
        tmp: dirs.tmp(),
        env,
    };
    let cmd = adapter.wrap(cmd, &policy)?;
    Ok(GateRun {
        cmd,
        confined: policy.confined_as(&res),
        dirs,
    })
}

/// `shell` in `dir`, confined, run to the end without a runtime: its output
/// (`None` when it could not start, with the reason). Auto's note, when
/// there is one, goes to stderr first, since this caller prints no result
/// line of its own.
pub fn output_blocking(
    shell: &str,
    dir: &Path,
) -> Result<(std::process::Output, ConfinedAs), String> {
    let (mut cmd, confined, dirs) = gate_command(shell, dir)
        .map_err(|e| e.to_string())?
        .into_std();
    if let Some(n) = &confined.note {
        eprintln!("{n}");
    }
    let out = cmd
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("cannot run `{shell}`: {e}"));
    drop(dirs);
    out.map(|o| (o, confined))
}

/// [`output_blocking`], as an exit and the output: stdout then stderr.
pub fn run_blocking(shell: &str, dir: &Path) -> (bool, String) {
    match output_blocking(shell, dir) {
        Ok((o, _)) => (
            o.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
        ),
        Err(e) => (false, e),
    }
}

/// The variables no child process of a managed run may see (ADR-2610281500 §7): the managed
/// settings and every `ANTHROPIC_*` variable. Empty outside managed mode.
pub(crate) fn managed_child_env_removals() -> Vec<String> {
    if hexa_infer::managed::active().is_none() {
        return Vec::new();
    }
    let mut v: Vec<String> = [
        "HEXA_MANAGED_URL",
        "HEXA_MANAGED_TOKEN_FD",
        "HEXA_MANAGED_TIERS",
    ]
    .map(String::from)
    .into();
    v.extend(
        std::env::vars_os()
            .filter_map(|(k, _)| k.into_string().ok())
            .filter(|k| k.starts_with("ANTHROPIC_")),
    );
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gate run inside another puts its run directory under the outer
    /// run's `TMPDIR`, and a test in it makes its own temporary directory
    /// there. A Unix socket made in that directory must still be addressable
    /// (at most 104 bytes on macOS, 108 on Linux), or a test that binds one
    /// fails only when it runs nested, as under `hexa adr gates`.
    #[cfg(unix)]
    #[test]
    fn a_socket_in_a_tempdir_of_a_nested_run_is_addressable() {
        let outer = RunDirs::new().unwrap();
        let name = outer.base.file_name().unwrap().to_owned();
        // The inner run's directory has the same shape of name as the outer's.
        let dir = outer.tmp().join(&name).join("tmp").join(".tmpAbCdEf");
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("n.sock");
        assert!(sock.as_os_str().len() < 104, "{} is {} bytes", sock.display(), sock.as_os_str().len());
        std::os::unix::net::UnixDatagram::bind(&sock).unwrap_or_else(|e| panic!("bind {}: {e}", sock.display()));
    }

    #[test]
    fn under_unconfined_by_a_gate_runs_under_none_and_says_why() {
        let dir = std::env::temp_dir();
        let (p, r) = resolve_with(&dir, &Extra::default(), Some("the owner chose it")).unwrap();
        assert_eq!((p.adapter.as_str(), p.named), ("none", true));
        assert_eq!(
            r.note.as_deref(),
            Some("runs unconfined: the owner chose it")
        );
        let own = Extra {
            adapter: Some("landlock".into()),
            ..Default::default()
        };
        let p = policy_for_with(&dir, &own, Some("x")).unwrap();
        assert_eq!(p.adapter, "landlock", "a caller's own adapter wins");
        let p = policy_for_with(&dir, &Extra::default(), None).unwrap();
        assert!(!(p.adapter == "none" && p.named), "unset lifts nothing");
    }

    #[test]
    fn a_callers_adapter_replaces_the_projects_and_is_recorded_as_named() {
        let dir = std::env::temp_dir();
        let extra = Extra {
            adapter: Some("none".into()),
            ..Default::default()
        };
        let p = policy_for_with(&dir, &extra, None).unwrap();
        assert_eq!(p.adapter, "none");
        assert!(p.named);
        let (_, r) = resolve(&dir, &extra).unwrap();
        assert_eq!((r.adapter.as_str(), r.confined.as_str()), ("none", "none"));
    }
}
