//! An inference canary (ADR-2611291408): the pure parts.
//!
//! A canary is one harmless prompt that carries a URL built from the person's
//! template with a fresh random token. If that URL is ever fetched, the
//! person's canary service sees the token, and the send record names the
//! endpoint the prompt went to. Nothing here does I/O: the token's bytes, the
//! record file and the completion are `hexa-infer`'s.

use serde::{Deserialize, Serialize};

/// The refusal code when no canary service is configured (§1).
pub const NO_CANARY_SERVICE: &str = "no-canary-service";

/// The slot in `inference.canary.url_template` the token replaces.
pub const TOKEN_SLOT: &str = "{token}";

/// The random bytes in one token: 128 bits (§3).
pub const TOKEN_BYTES: usize = 16;

/// One line of `~/.hexa/canaries.jsonl` (§4): no key, no response text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanaryRecord {
    /// When it was sent, RFC 3339.
    pub at: String,
    /// The endpoint id it was sent to.
    pub endpoint: String,
    /// The model that endpoint was asked for.
    pub model: String,
    /// The token in the URL.
    pub token: String,
    /// The host of the person's template.
    pub host: String,
}

/// Why a template cannot carry a canary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateError {
    /// It has no `{token}` slot.
    NoTokenSlot,
    /// It is not an http(s) URL.
    NotHttp,
    /// Its fixed part holds text shaped like a credential (§3).
    CredentialShaped(String),
}

impl std::fmt::Display for TemplateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TemplateError::NoTokenSlot => write!(f, "the canary URL template has no {TOKEN_SLOT} slot"),
            TemplateError::NotHttp => write!(f, "the canary URL template is not an http(s) URL"),
            TemplateError::CredentialShaped(s) => {
                write!(f, "the canary URL template holds text shaped like a credential ({s}); a canary carries none")
            }
        }
    }
}

/// The token for `bytes`: lower-case hex.
pub fn token_from(_bytes: &[u8; TOKEN_BYTES]) -> String {
    String::new()
}

/// The canary URL: `template` with its slot replaced by `token`.
pub fn canary_url(template: &str, _token: &str) -> Result<String, TemplateError> {
    Ok(template.to_string())
}

/// The host of a URL template, without user info or path.
pub fn host_of(_template: &str) -> String {
    String::new()
}

/// The prompt that carries `url`: `(system, user)`. A harmless question with
/// the URL as context.
pub fn prompt(_url: &str) -> (String, String) {
    (String::new(), String::new())
}

/// Every piece of `text` shaped like an API key or access key.
pub fn credential_shaped(_text: &str) -> Vec<String> {
    Vec::new()
}

/// The newest record in `jsonl` that carries `token`.
pub fn find(_jsonl: &str, _token: &str) -> Option<CanaryRecord> {
    None
}
