//! Two switches the scenario tests use in place of a machine
//! (ADR-2611291346, the spec's S01, S12, S13, S16, S17, S22):
//!
//! - `HEXA_TEST_CONFINEMENT_RECORD=<file>`: each adapter is wrapped by one
//!   that appends a JSON line per command it wraps (`adapter`, `shell`,
//!   `dir`, `allow_hosts`) and marks the command it returns with
//!   `HEXA_TEST_CONFINEMENT_WRAPPED=recorded`.
//! - `HEXA_TEST_CONFINEMENT_PROBE=<adapter>=unavailable:<reason>[;…]`: that
//!   adapter's probe fails with the reason.
//!
//! Neither can make an adapter look available or loosen a policy: the
//! recorder still wraps through the adapter it fronts, and the probe switch
//! only takes availability away.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

use crate::ports::{Availability, Confinement, ConfinementError, ConfinementPolicy, GateCommand};

pub struct Switched {
    inner: Arc<dyn Confinement>,
    record: Option<PathBuf>,
    unavailable: Option<String>,
}

/// `adapters`, each behind the switches the environment sets; unchanged when none is set.
pub fn switched(adapters: Vec<Arc<dyn Confinement>>) -> Vec<Arc<dyn Confinement>> {
    let record = std::env::var_os("HEXA_TEST_CONFINEMENT_RECORD")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let probes = std::env::var("HEXA_TEST_CONFINEMENT_PROBE").unwrap_or_default();
    if record.is_none() && probes.trim().is_empty() {
        return adapters;
    }
    adapters
        .into_iter()
        .map(|inner| {
            let unavailable = probes.split(';').find_map(|entry| {
                let (name, state) = entry.split_once('=')?;
                let reason = state.trim().strip_prefix("unavailable:")?;
                (name.trim() == inner.name()).then(|| reason.trim().to_string())
            });
            Arc::new(Switched {
                inner,
                record: record.clone(),
                unavailable,
            }) as Arc<dyn Confinement>
        })
        .collect()
}

impl Confinement for Switched {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn probe(&self) -> Availability {
        match &self.unavailable {
            Some(reason) => Availability::Unavailable(reason.clone()),
            None => self.inner.probe(),
        }
    }

    fn wrap(
        &self,
        cmd: GateCommand,
        policy: &ConfinementPolicy,
    ) -> Result<tokio::process::Command, ConfinementError> {
        if let Some(path) = &self.record {
            let line = serde_json::json!({
                "adapter": self.inner.name(),
                "shell": cmd.shell,
                "dir": cmd.dir,
                "allow_hosts": policy.allow_hosts,
                "env": cmd.env.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
            });
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = writeln!(f, "{line}");
            }
        }
        let mut c = self.inner.wrap(cmd, policy)?;
        if self.record.is_some() {
            c.env("HEXA_TEST_CONFINEMENT_WRAPPED", "recorded");
        }
        Ok(c)
    }
}
