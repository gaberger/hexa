//! The `none` adapter (ADR-2611291346 §3): no kernel confinement. The
//! environment allowlist still holds, because the command starts with only
//! the variables the builder resolved, and a temporary directory of its own.

use crate::ports::{Availability, Confinement, ConfinementError, ConfinementPolicy, GateCommand};

pub struct NoConfinement;

/// `bash -c` with `pipefail`, so a pipe's exit is its first failure, not its
/// last command's: `cargo test | tail` must not read a failing test as passed.
pub fn bash(cmd: &GateCommand) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("bash");
    c.arg("-c")
        .arg(format!("set -o pipefail; {}", cmd.shell))
        .current_dir(&cmd.dir)
        .env_clear();
    for (k, v) in &cmd.env {
        c.env(k, v);
    }
    c
}

impl Confinement for NoConfinement {
    fn name(&self) -> &'static str {
        "none"
    }

    fn probe(&self) -> Availability {
        Availability::Available
    }

    fn wrap(
        &self,
        cmd: GateCommand,
        _policy: &ConfinementPolicy,
    ) -> Result<tokio::process::Command, ConfinementError> {
        Ok(bash(&cmd))
    }
}
