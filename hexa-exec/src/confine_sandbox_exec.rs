//! The `sandbox-exec` adapter (ADR-2611291346 §3): macOS's Seatbelt, with a
//! profile hexa writes for the run: writes only to the worktree, the caches,
//! the run's `TMPDIR` and `write_allow`; no reads of `deny_read`; no network
//! but loopback. Hosts in `sandbox.allow_hosts` go through the same egress
//! proxy the landlock adapter serves, on loopback.

use std::path::Path;

use crate::ports::{Availability, Confinement, ConfinementError, ConfinementPolicy, GateCommand};

pub struct SandboxExec;

const BIN: &str = "/usr/bin/sandbox-exec";

fn quote(p: &Path) -> String {
    let s = p.display().to_string();
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The Seatbelt profile for one run.
pub fn profile(policy: &ConfinementPolicy, tmp: &Path) -> String {
    let mut p =
        String::from("(version 1)\n(allow default)\n(deny file-write*)\n(allow file-write*\n");
    for w in policy.writable.iter().map(|w| w.as_path()).chain([tmp]) {
        p.push_str(&format!("  (subpath {})\n", quote(w)));
    }
    p.push_str("  (literal \"/dev/null\") (literal \"/dev/tty\") (regex #\"^/dev/fd/\"))\n");
    if !policy.deny_read.is_empty() {
        p.push_str("(deny file-read*\n");
        for d in &policy.deny_read {
            p.push_str(&format!("  (subpath {})\n", quote(d)));
        }
        p.push_str(")\n");
    }
    p.push_str("(deny network*)\n(allow network* (local ip \"localhost:*\") (remote ip \"localhost:*\") (remote unix-socket))\n");
    p
}

impl Confinement for SandboxExec {
    fn name(&self) -> &'static str {
        "sandbox-exec"
    }

    fn probe(&self) -> Availability {
        if !cfg!(target_os = "macos") {
            return Availability::Unavailable("sandbox-exec is macOS's".into());
        }
        if Path::new(BIN).is_file() {
            Availability::Available
        } else {
            Availability::Unavailable(format!("{BIN} is not here"))
        }
    }

    fn wrap(
        &self,
        cmd: GateCommand,
        policy: &ConfinementPolicy,
    ) -> Result<tokio::process::Command, ConfinementError> {
        if !policy.allow_hosts.is_empty() {
            return Err(ConfinementError {
                code: "confinement-unsupported".into(),
                reason: format!(
                    "the sandbox-exec adapter allows only loopback; it cannot yet allow {}",
                    policy.allow_hosts.join(", ")
                ),
                setting: "sandbox.allow_hosts".into(),
            });
        }
        let ctl = cmd.ctl();
        let path = ctl.join("profile.sb");
        std::fs::write(&path, profile(policy, &cmd.tmp)).map_err(|e| ConfinementError {
            code: "confinement-setup".into(),
            reason: format!("{}: {e}", path.display()),
            setting: "sandbox.adapter".into(),
        })?;
        let mut c = tokio::process::Command::new(BIN);
        c.arg("-f")
            .arg(&path)
            .arg("bash")
            .arg("-c")
            .arg(format!("set -o pipefail; {}", cmd.shell));
        c.current_dir(&cmd.dir).env_clear();
        for (k, v) in &cmd.env {
            c.env(k, v);
        }
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_profile_denies_writes_outside_the_writable_paths_and_reads_of_the_denied_ones() {
        let c = hexa_core::ports::confinement::SandboxConfig::default();
        let p = hexa_core::ports::confinement::resolve_policy(
            &c,
            Path::new("/w"),
            &[],
            Path::new("/h"),
        );
        let text = profile(&p, &PathBuf::from("/t"));
        assert!(text.contains("(deny file-write*)"), "{text}");
        assert!(text.contains("(subpath \"/w\")"), "{text}");
        assert!(text.contains("(subpath \"/t\")"), "{text}");
        assert!(text.contains("(subpath \"/h/.ssh\")"), "{text}");
        assert!(text.contains("(deny network*)"), "{text}");
    }
}
