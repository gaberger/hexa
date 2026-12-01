//! Send one inference canary (ADR-2611291408): the use case.
//!
//! The plan is shown before anything is sent (§2); the send records first and
//! then asks the endpoint, so a prompt that reached it is always traceable,
//! even when the reply fails (§4). The reply's text is never kept.

use hexa_core::domain::messages::{ContentBlock, Message, Role};
use hexa_core::ports::canary::{canary_url, host_of, prompt, CanaryRecord, TemplateError};
use hexa_core::ports::inference::{IInferencePort, InferenceRequest, Priority};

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
pub fn plan(endpoint: &Endpoint, template: &str, token: &str) -> Result<Plan, TemplateError> {
    let url = canary_url(template, token)?;
    let (system, user) = prompt(&url);
    Ok(Plan {
        endpoint: endpoint.id.clone(),
        model: endpoint.model.clone(),
        token: token.to_string(),
        url,
        host: host_of(template),
        system,
        user,
    })
}

/// Record `plan` in `log`, then send it on `port`. The reply is discarded.
///
/// The record comes first: a prompt that reached the endpoint before the
/// reply failed is still traceable, and a send that cannot be recorded is
/// not made, because its hit could name nothing.
pub async fn send_canary(
    port: &dyn IInferencePort,
    log: &dyn CanaryLog,
    plan: &Plan,
    at: &str,
) -> Result<CanaryRecord, String> {
    let record = CanaryRecord {
        at: at.to_string(),
        endpoint: plan.endpoint.clone(),
        model: plan.model.clone(),
        token: plan.token.clone(),
        host: plan.host.clone(),
    };
    log.append(&record).map_err(|e| format!("the canary send was not made: it could not be recorded ({e})"))?;
    let request = InferenceRequest {
        model: plan.model.clone(),
        system_prompt: plan.system.clone(),
        messages: vec![Message { role: Role::User, content: vec![ContentBlock::Text { text: plan.user.clone() }] }],
        tools: Vec::new(),
        max_tokens: 64,
        temperature: 0.0,
        thinking_budget: None,
        cache_control: false,
        priority: Priority::default(),
        grammar: None,
    };
    port.complete(request)
        .await
        .map_err(|e| format!("the canary was recorded, but the endpoint answered with an error: {e}"))?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexa_core::ports::inference::{
        futures_stream, HealthStatus, InferenceCapabilities, InferenceError, InferenceResponse, StreamChunk,
    };
    use std::sync::Mutex;

    struct Log(Mutex<Vec<CanaryRecord>>, bool);
    impl CanaryLog for Log {
        fn append(&self, r: &CanaryRecord) -> Result<(), String> {
            if self.1 {
                return Err("read-only".into());
            }
            self.0.lock().unwrap().push(r.clone());
            Ok(())
        }
        fn find(&self, t: &str) -> Option<CanaryRecord> {
            self.0.lock().unwrap().iter().rev().find(|r| r.token == t).cloned()
        }
    }

    struct Port(Mutex<Vec<InferenceRequest>>);
    #[async_trait::async_trait]
    impl IInferencePort for Port {
        async fn complete(&self, r: InferenceRequest) -> Result<InferenceResponse, InferenceError> {
            self.0.lock().unwrap().push(r);
            Err(InferenceError::ProviderUnavailable("stub".into()))
        }
        async fn stream(
            &self,
            _r: InferenceRequest,
        ) -> Result<Box<dyn futures_stream::Stream<Item = StreamChunk> + Send + Unpin>, InferenceError> {
            Err(InferenceError::ProviderUnavailable("stub".into()))
        }
        async fn health(&self) -> Result<HealthStatus, InferenceError> {
            Err(InferenceError::ProviderUnavailable("stub".into()))
        }
        fn capabilities(&self) -> InferenceCapabilities {
            InferenceCapabilities {
                models: Vec::new(),
                supports_tool_use: false,
                supports_thinking: false,
                supports_caching: false,
                supports_streaming: false,
                max_context_tokens: 0,
                cost_per_mtok_input: 0.0,
                cost_per_mtok_output: 0.0,
            }
        }
    }

    fn endpoint() -> Endpoint {
        Endpoint { id: "e1".into(), model: "m1".into(), ..Default::default() }
    }

    #[tokio::test]
    async fn the_record_is_made_before_the_send_even_when_the_reply_fails() {
        let p = plan(&endpoint(), "https://c.example/{token}", "tok").unwrap();
        let log = Log(Mutex::new(Vec::new()), false);
        let port = Port(Mutex::new(Vec::new()));
        let r = send_canary(&port, &log, &p, "2026-01-01T00:00:00Z").await;
        assert!(r.is_err());
        assert_eq!(log.find("tok").map(|r| r.endpoint), Some("e1".into()));
        assert_eq!(port.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn an_unrecordable_canary_is_not_sent() {
        let p = plan(&endpoint(), "https://c.example/{token}", "tok").unwrap();
        let log = Log(Mutex::new(Vec::new()), true);
        let port = Port(Mutex::new(Vec::new()));
        assert!(send_canary(&port, &log, &p, "t").await.is_err());
        assert!(port.0.lock().unwrap().is_empty());
    }
}
