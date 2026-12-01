//! The `container` adapter (ADR-2611291346 §3): the gate runs in a throwaway
//! container with no network, the worktree and the caches mounted, and only
//! the allowed environment passed in.
//!
//! A container has no network at all here, so it cannot honour
//! `sandbox.allow_hosts`: a project that names hosts and this adapter is
//! refused, loudly, rather than run with a policy it does not have.

use crate::ports::{Availability, Confinement, ConfinementError, ConfinementPolicy, GateCommand};

pub struct Container;

/// The runtime to use: the project's, else the first of podman and docker on PATH.
fn runtime(policy: &ConfinementPolicy) -> Option<String> {
    if let Some(r) = policy
        .container
        .as_ref()
        .map(|c| c.runtime.clone())
        .filter(|r| !r.is_empty())
    {
        return Some(r);
    }
    ["podman", "docker"]
        .iter()
        .find(|r| on_path(r))
        .map(|r| r.to_string())
}

fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}

fn image(policy: &ConfinementPolicy) -> Option<String> {
    policy
        .container
        .as_ref()
        .map(|c| c.image.clone())
        .filter(|i| !i.is_empty())
}

impl Confinement for Container {
    fn name(&self) -> &'static str {
        "container"
    }

    fn probe(&self) -> Availability {
        if ["podman", "docker"].iter().any(|r| on_path(r)) {
            Availability::Available
        } else {
            Availability::Unavailable("neither podman nor docker is on PATH".into())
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
                    "the container adapter runs with no network and cannot allow {}; use landlock, or drop sandbox.allow_hosts",
                    policy.allow_hosts.join(", ")
                ),
                setting: "sandbox.allow_hosts".into(),
            });
        }
        let rt = runtime(policy).ok_or_else(|| ConfinementError {
            code: "confinement-unavailable".into(),
            reason: "no container runtime: name sandbox.container.runtime, or put podman or docker on PATH".into(),
            setting: "sandbox.container.runtime".into(),
        })?;
        let img = image(policy).ok_or_else(|| ConfinementError {
            code: "confinement-unavailable".into(),
            reason: "the container adapter needs an image with the project's toolchain".into(),
            setting: "sandbox.container.image".into(),
        })?;
        let mut c = tokio::process::Command::new(rt);
        c.args(["run", "--rm", "-i", "--network", "none"]);
        let mut mounts = policy.writable.clone();
        mounts.push(cmd.tmp.clone());
        for m in mounts.iter().filter(|m| m.exists()) {
            c.arg("-v").arg(format!("{0}:{0}", m.display()));
        }
        c.arg("-w").arg(&cmd.dir);
        for (k, _) in &cmd.env {
            c.arg("-e").arg(k);
        }
        c.arg(img)
            .arg("bash")
            .arg("-c")
            .arg(format!("set -o pipefail; {}", cmd.shell));
        c.current_dir(&cmd.dir).env_clear();
        // The runtime itself needs PATH to find its helpers; the container
        // receives only the names passed with -e, valued from here.
        for (k, v) in &cmd.env {
            c.env(k, v);
        }
        Ok(c)
    }
}
