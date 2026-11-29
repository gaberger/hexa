//! What a gate or evidence command may reach, and what it ran under (ADR-2611291346).
//!
//! The policy and its resolution are the domain's (`domain::confinement`);
//! the `Confinement` port in `hexa-exec` and the verbs reach them here.

pub use crate::domain::confinement::{
    read_confined, resolve_adapter, resolve_policy, Availability, Confined, ConfinedAs, ConfinementError,
    ConfinementPolicy, ContainerSpec, EnvPolicy, GateCommand, Platform, Resolution, SandboxConfig, ADAPTER_NAMES,
    DEFAULT_DENY_READ, DEFAULT_ENV, HARNESS, REMOTE,
};
