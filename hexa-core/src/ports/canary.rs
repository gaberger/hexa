//! An inference canary (ADR-2611291408): the domain's reading, reached here
//! by `hexa-infer`, which sends and records it.

pub use crate::domain::canary::{
    canary_url, credential_shaped, find, host_of, prompt, template_in, token_from, CanaryRecord, TemplateError, NO_CANARY_SERVICE,
    TOKEN_BYTES, TOKEN_SLOT,
};
