//! Inference for hexa, with no daemon in the path.
//!
//! `hexa do` reached its model through an HTTP call to a locally-running nexus, which then called
//! the provider. The agent loop therefore could not run unless a control plane was up — the daemon
//! mediated a call it added nothing to. This crate is that call, as a library.
//!
//! Everything here speaks `hexa_core::ports::inference::IInferencePort`. G1 requires that no
//! consumer names a provider, and this is the enforcement point: callers hold the trait, and which
//! adapter is behind it is a composition decision.

// `#[async_trait]` marks each method `#[must_use]` and returns a boxed future, which is
// already must-use; clippy 1.99's `double_must_use` flags the pair in the expansion.
#![allow(clippy::double_must_use)]

pub mod adapters;
pub mod canary;
pub mod canary_log;
pub mod complete;
pub mod endpoint;
pub mod local_provider;
pub mod managed;
pub mod ports;
pub mod reach;
pub mod discover;
pub mod registry;
pub mod spend;
pub mod spend_report;
pub mod tiers;
pub mod wiring;

pub use adapters::secondary::{
    AnthropicAdapter, ClaudeCodeInferenceAdapter, OllamaInferenceAdapter, OpenAiCompatAdapter,
};
pub use endpoint::Endpoint;
pub use wiring::{check_endpoint, EndpointCheck};
pub use tiers::{project_root, react_models, react_models_in_config, tier_model, tool_less_default};
pub use tiers::configured_tiers;
pub use ports::{local_provider, LocalProvider};
pub use discover::enumerate_models;
pub use ports::{Coverage, Found};
pub use reach::{served_models, serves};

/// Send one system+user turn and return the text of the reply, on the registry-backed backends.
/// See [`complete::complete_text_with`].
pub async fn complete_text(model: &str, system: &str, user: &str, max_tokens: u32) -> Result<String, String> {
    complete::complete_text_with(&wiring::RegistryBackends, model, system, user, max_tokens).await
}

/// The loop's JSON completion contract, on the registry-backed backends.
/// See [`complete::complete_raw_with`].
pub async fn complete_raw(req: &serde_json::Value) -> Result<serde_json::Value, String> {
    complete::complete_raw_with(&wiring::RegistryBackends, &wiring::RegistryCompressor, req).await
}

/// Every row in the spend log.
pub fn spend_entries() -> Vec<serde_json::Value> {
    spend::entries()
}

/// Where the spend log lives.
pub fn spend_log_path() -> std::path::PathBuf {
    spend::home().join("inference-log.jsonl")
}

/// `inference.budget_usd_per_day`, if the project declares one.
pub fn spend_budget() -> Option<f64> {
    spend::budget_in(&tiers::project_root())
}

/// A fresh id for one agent run (ADR-2611300700 §1).
pub fn new_run_id() -> String {
    spend::new_run_id()
}

/// Append one run's `"kind":"run"` row to the spend log. Best-effort.
pub fn record_run(record: &hexa_core::ports::run_cost::RunRecord) {
    spend::record_run(record)
}

/// The operator's prices for `model`, if the registry declares them (§2).
pub fn run_rates(model: &str) -> Option<hexa_core::ports::run_cost::Rates> {
    registry::rates(model)
}

/// The project's run caps, cache check and budget-alert fraction
/// (ADR-2611300700 §3, §4).
pub fn run_settings() -> spend::RunSettings {
    spend::run_settings_in(&tiers::project_root())
}

/// Whether the frontier path may spend today: the log and the budget, judged
/// by [`spend_report::budget_verdict`].
pub fn spend_budget_check() -> Result<(), String> {
    spend_report::budget_verdict(&spend::entries(), spend::budget_in(&tiers::project_root()))
}

/// The host the delegated frontier process reaches for inference: the host of
/// `ANTHROPIC_BASE_URL`, else the provider's default API host. A confined
/// model process may reach it and nothing else the project did not allow
/// (ADR-2611291346 §6). Named here because only this crate names a provider.
pub fn delegate_endpoint_host() -> String {
    let url = std::env::var("ANTHROPIC_BASE_URL").ok().filter(|u| !u.trim().is_empty());
    let url = url.unwrap_or_else(|| "https://api.anthropic.com".to_string());
    let rest = url.split_once("://").map_or(url.as_str(), |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let host = if let Some(v6) = authority.strip_prefix('[') {
        v6.split(']').next().unwrap_or(v6)
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    host.to_ascii_lowercase()
}

/// The variables the delegated frontier process needs to reach its endpoint
/// and its login, by prefix or name: the provider's own settings and where
/// the CLI keeps its login (ADR-2611291346 §6). A confined gate never gets
/// them; only the model process does.
pub fn delegate_env(key: &str) -> bool {
    key.starts_with("ANTHROPIC_") || key == "CLAUDE_CONFIG_DIR"
}

/// Discovery, wired: the environment, the registry and PATH.
pub fn discovery() -> impl ports::Discovery {
    discover::EnvDiscovery { endpoints: registry::load() }
}

/// The endpoint registry, wired: `~/.hexa/inference-servers.json`.
pub fn endpoints() -> impl ports::EndpointRegistry {
    registry::FileRegistry
}

/// The person's canary URL template (ADR-2611291408 §1):
/// `inference.canary.url_template` in `.hexa/project.json`, else in
/// `~/.hexa/inference-servers.json`. `None` when neither names one.
pub fn canary_template() -> Option<String> {
    tiers::canary_template_in(&project_root()).or_else(registry::canary_template)
}

/// Why a canary cannot be planned: a refusal code and a sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanaryRefusal {
    /// `no-canary-service`, `unknown-endpoint`, `bad-template` or `no-randomness`.
    pub code: &'static str,
    /// What is wrong, for the person.
    pub message: String,
}

/// The plan for a canary to the registered endpoint `endpoint_id`, with a
/// fresh token. Sends nothing.
pub fn canary_plan(endpoint_id: &str) -> Result<canary::Plan, CanaryRefusal> {
    let refuse = |code, message: String| CanaryRefusal { code, message };
    let template = canary_template().ok_or_else(|| {
        refuse(
            hexa_core::ports::canary::NO_CANARY_SERVICE,
            "no canary service is configured: set inference.canary.url_template (https://…/{token}) in \
             .hexa/project.json or ~/.hexa/inference-servers.json to a URL your canary service watches. \
             hexa names no service and ships none"
                .into(),
        )
    })?;
    let endpoint = registry::load().into_iter().find(|e| e.id == endpoint_id).ok_or_else(|| {
        refuse(
            "unknown-endpoint",
            format!("no registered endpoint is called {endpoint_id}; `hexa config inference list` names them"),
        )
    })?;
    let bytes = canary_log::fresh_bytes().map_err(|e| refuse("no-randomness", e))?;
    let token = hexa_core::ports::canary::token_from(&bytes);
    canary::plan(&endpoint, &template, &token).map_err(|e| refuse("bad-template", e.to_string()))
}

/// Send `plan` to its endpoint and record it. The canary verb is the only
/// caller (§6).
pub async fn canary_send(plan: &canary::Plan) -> Result<hexa_core::ports::canary::CanaryRecord, String> {
    let endpoint = registry::load()
        .into_iter()
        .find(|e| e.id == plan.endpoint)
        .ok_or_else(|| format!("the endpoint {} is no longer registered", plan.endpoint))?;
    let port = wiring::adapter_for_endpoint(&endpoint);
    let log = canary_log::FileCanaryLog::at(canary_log_path());
    let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    canary::send_canary(port.as_ref(), &log, plan, &at).await
}

/// The recorded send that carried `token` (§5). Reads the record only.
pub fn canary_hit(token: &str) -> Option<hexa_core::ports::canary::CanaryRecord> {
    use ports::CanaryLog;
    canary_log::FileCanaryLog::at(canary_log_path()).find(token)
}

/// Where canary sends are recorded.
pub fn canary_log_path() -> std::path::PathBuf {
    spend::home().join("canaries.jsonl")
}
