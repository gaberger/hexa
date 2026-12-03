//! Release scope (ADR-2612031602): `hexa release`, the supervisor, `hexa go`
//! and the panel read where a release stands through it.

pub use crate::domain::release_scope::{
    open_release, parse_version, release_of, scope, unscheduled_plans, OpenItem, ReleaseScope, ScopedAdr, Version, WorkplanFacts,
};
