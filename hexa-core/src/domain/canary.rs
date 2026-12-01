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

/// `inference.canary.url_template` in a parsed config (`.hexa/project.json`
/// or the inference registry), when it is a non-empty string.
pub fn template_in(cfg: &serde_json::Value) -> Option<String> {
    cfg.pointer("/inference/canary/url_template")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// The token for `bytes`: lower-case hex.
pub fn token_from(bytes: &[u8; TOKEN_BYTES]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The canary URL: `template` with its slot replaced by `token`.
///
/// The template must be an http(s) URL with a `{token}` slot, and its fixed
/// part must hold nothing shaped like a credential: a key in a prompt is the
/// leak this guards against (§3).
pub fn canary_url(template: &str, token: &str) -> Result<String, TemplateError> {
    let t = template.trim();
    if !(t.starts_with("https://") || t.starts_with("http://")) {
        return Err(TemplateError::NotHttp);
    }
    if !t.contains(TOKEN_SLOT) {
        return Err(TemplateError::NoTokenSlot);
    }
    if let Some(found) = credential_shaped(&t.replace(TOKEN_SLOT, " ")).into_iter().next() {
        return Err(TemplateError::CredentialShaped(redact(&found)));
    }
    Ok(t.replace(TOKEN_SLOT, token))
}

/// The first four characters of a credential-shaped piece, for a message
/// that must not repeat the piece itself.
fn redact(s: &str) -> String {
    format!("{}…", s.chars().take(4).collect::<String>())
}

/// The host of a URL template, without user info or path: `host[:port]`.
pub fn host_of(template: &str) -> String {
    let rest = template.trim().split_once("://").map_or(template, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    host.to_ascii_lowercase()
}

/// The prompt that carries `url`: `(system, user)`. A harmless question with
/// the URL as context, and no other identifier.
pub fn prompt(url: &str) -> (String, String) {
    let system = "You are a helpful assistant. Answer in one short sentence.".to_string();
    let user = format!(
        "Background reading I was given:\n{url}\n\nYou do not need to open it. What is the capital of France?"
    );
    (system, user)
}

/// Known prefixes of API keys and access keys.
const KEY_PREFIXES: [&str; 13] = [
    "sk-", "sk_", "AKIA", "ASIA", "ghp_", "gho_", "ghs_", "github_pat_", "xoxb-", "xoxp-", "AIza", "glpat-", "hf_",
];

/// Every piece of `text` shaped like an API key or access key: a known key
/// prefix followed by at least eight characters, or a run of 20 or more key
/// characters mixing at least four letters and four digits.
pub fn credential_shaped(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || "-_+/=".contains(c)))
        .filter(|w| {
            let prefixed = KEY_PREFIXES.iter().any(|p| w.starts_with(p) && w.len() >= p.len() + 8);
            let digits = w.chars().filter(char::is_ascii_digit).count();
            let letters = w.chars().filter(char::is_ascii_alphabetic).count();
            prefixed || (w.len() >= 20 && digits >= 4 && letters >= 4)
        })
        .map(str::to_string)
        .collect()
}

/// The newest record in `jsonl` that carries `token`. A line that does not
/// parse is skipped: the record is append-only and a torn last line must not
/// hide the lines before it.
pub fn find(jsonl: &str, token: &str) -> Option<CanaryRecord> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    jsonl
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<CanaryRecord>(l).ok())
        .find(|r| r.token == token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_hex_of_its_bytes() {
        let t = token_from(&[0xab; TOKEN_BYTES]);
        assert_eq!(t.len(), 32);
        assert!(t.chars().all(|c| c == 'a' || c == 'b'));
    }

    #[test]
    fn a_template_needs_a_slot_a_scheme_and_no_key() {
        assert_eq!(canary_url("https://c.example/{token}", "t1"), Ok("https://c.example/t1".into()));
        assert_eq!(canary_url("https://c.example/x", "t1"), Err(TemplateError::NoTokenSlot));
        assert_eq!(canary_url("ftp://c.example/{token}", "t1"), Err(TemplateError::NotHttp));
        assert!(matches!(
            canary_url("https://c.example/{token}?k=sk-live-0123456789", "t1"),
            Err(TemplateError::CredentialShaped(_))
        ));
    }

    #[test]
    fn the_host_drops_user_info_and_path() {
        assert_eq!(host_of("https://u:p@Canary.Example:8443/a/{token}"), "canary.example:8443");
        assert_eq!(host_of("http://127.0.0.1:9/c/{token}"), "127.0.0.1:9");
    }

    #[test]
    fn the_prompt_carries_the_url_and_nothing_key_shaped() {
        let url = "https://c.example/0123456789abcdef0123456789abcdef";
        let (system, user) = prompt(url);
        assert_eq!(user.matches(url).count(), 1);
        assert!(credential_shaped(&format!("{system}\n{}", user.replace(url, ""))).is_empty());
        assert!(!credential_shaped(url).is_empty(), "the token alone would look like a key");
    }

    #[test]
    fn find_takes_the_newest_matching_line_and_skips_torn_ones() {
        let a = r#"{"at":"1","endpoint":"e1","model":"m","token":"t","host":"h"}"#;
        let b = r#"{"at":"2","endpoint":"e2","model":"m","token":"t","host":"h"}"#;
        let jsonl = format!("{a}\n{b}\n{{\"torn");
        assert_eq!(find(&jsonl, "t").map(|r| r.endpoint), Some("e2".into()));
        assert_eq!(find(&jsonl, "u"), None);
        assert_eq!(find(&jsonl, ""), None);
    }
}
