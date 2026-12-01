//! Send one inference canary (ADR-2611291408): the use case.
//!
//! The plan is shown before anything is sent (§2); the send records first and
//! then asks the endpoint, so a prompt that reached it is always traceable,
//! even when the reply fails (§4). The reply's text is never kept.

use hexa_core::ports::canary::{CanaryRecord, TemplateError};
use hexa_core::ports::inference::IInferencePort;

use crate::endpoint::Endpoint;
use crate::ports::CanaryLog;

/// What one canary send would send, shown in full before it is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The endpoint id.
    pub endpoint: String,
    /// The model the endpoint is asked for.
    pub model: String,
    /// The fresh token.
    pub token: String,
    /// The canary URL that carries it.
    pub url: String,
    /// The template's host, for the record.
    pub host: String,
    /// The system prompt.
    pub system: String,
    /// The user prompt, which holds the URL.
    pub user: String,
}

/// The plan for sending a canary with `token` to `endpoint`.
pub fn plan(_endpoint: &Endpoint, _template: &str, _token: &str) -> Result<Plan, TemplateError> {
    Err(TemplateError::NoTokenSlot)
}

/// Record `plan` in `log`, then send it on `port`. The reply is discarded.
pub async fn send_canary(
    _port: &dyn IInferencePort,
    _log: &dyn CanaryLog,
    _plan: &Plan,
    _at: &str,
) -> Result<CanaryRecord, String> {
    Err("canary: not built".into())
}
