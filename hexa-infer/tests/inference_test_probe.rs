//! `hexa config inference test` is a gate (ADR-2609121710 §2, §3): it sends
//! the endpoint's credential on the probe and on one chat completion to the
//! configured model, reports the round trip, and fails, with a reason, for
//! the reason that matters. A key reference that does not resolve is a
//! named error before anything is sent, never a silent unauthenticated try.

#[path = "support/stub_http.rs"]
mod stub;

use hexa_infer::{check_endpoint, Endpoint};
use stub::{openai_ok, Stub};

fn endpoint(url: &str, provider: &str, model: &str, key_ref: &str) -> Endpoint {
    Endpoint {
        id: "probe-under-test".into(),
        url: url.into(),
        provider: provider.into(),
        model: model.into(),
        status: "unknown".into(),
        requires_auth: !key_ref.is_empty(),
        secret_key: key_ref.into(),
        ..Default::default()
    }
}

fn models(ids: &[&str]) -> (u16, String) {
    let data: Vec<_> = ids.iter().map(|id| serde_json::json!({ "id": id, "object": "model" })).collect();
    (200, serde_json::json!({ "object": "list", "data": data }).to_string())
}

/// §3: both the probe and the chat completion carry the resolved credential,
/// and the chat goes to the configured model.
#[tokio::test]
async fn the_credential_goes_on_the_probe_and_on_one_chat_completion() {
    std::env::set_var("HEXA_PROBE_TEST_KEY_A", "s3cret-a");
    let s = Stub::start(vec![models(&["served-model"]), openai_ok("ok")]).await;
    let e = endpoint(&s.url(), "vllm", "served-model", "HEXA_PROBE_TEST_KEY_A");

    let check = check_endpoint(&e).await.expect("a reachable, authorised endpoint passes");
    assert_eq!(check.model, "served-model");

    let seen = s.seen();
    assert_eq!(seen.len(), 2, "one probe, one chat: {seen:?}");
    assert_eq!((seen[0].method.as_str(), seen[0].path.as_str()), ("GET", "/v1/models"));
    assert_eq!((seen[1].method.as_str(), seen[1].path.as_str()), ("POST", "/v1/chat/completions"));
    for r in &seen {
        assert_eq!(r.header("authorization"), Some("Bearer s3cret-a"), "{} {}", r.method, r.path);
    }
    assert_eq!(seen[1].json()["model"], "served-model");
}

/// §3: with no model configured, the chat goes to the first one the
/// endpoint advertises, and the check says which.
#[tokio::test]
async fn with_no_model_configured_the_first_advertised_model_is_asked() {
    let s = Stub::start(vec![models(&["first-model", "second-model"]), openai_ok("ok")]).await;
    let e = endpoint(&s.url(), "openai-compat", "", "");

    let check = check_endpoint(&e).await.expect("passes");
    assert_eq!(check.model, "first-model");
    let seen = s.seen();
    assert_eq!(seen[1].json()["model"], "first-model");
    assert_eq!(seen[0].header("authorization"), None, "no key, no header");
}

/// §2: a key reference that does not resolve stops the check before any
/// request, and the error names the variable.
#[tokio::test]
async fn an_unresolved_key_reference_is_a_named_error_and_nothing_is_sent() {
    let s = Stub::start(vec![models(&["m"]), openai_ok("ok")]).await;
    let e = endpoint(&s.url(), "vllm", "m", "HEXA_PROBE_TEST_KEY_NEVER_SET");

    let err = check_endpoint(&e).await.expect_err("an unresolved reference fails");
    assert!(err.contains("HEXA_PROBE_TEST_KEY_NEVER_SET"), "{err}");
    assert!(err.contains("not set"), "{err}");
    assert!(s.seen().is_empty(), "nothing goes out unauthenticated: {:?}", s.seen());
}

/// §3: a refused probe fails the check and says how.
#[tokio::test]
async fn a_refused_probe_fails_with_its_status() {
    let s = Stub::start(vec![(401, r#"{"error":"unauthorized"}"#.to_string())]).await;
    let e = endpoint(&s.url(), "vllm", "m", "");

    let err = check_endpoint(&e).await.expect_err("a 401 fails");
    assert!(err.contains("401"), "{err}");
    assert!(err.contains("/v1/models"), "the error names what was asked: {err}");
}

/// §3: the models list answering is not enough. A chat completion that
/// fails fails the check, because that is what `hexa do` will send.
#[tokio::test]
async fn a_failed_chat_completion_fails_the_check() {
    let s = Stub::start(vec![models(&["m"]), (404, r#"{"error":"no such model"}"#.to_string())]).await;
    let e = endpoint(&s.url(), "vllm", "m", "");

    let err = check_endpoint(&e).await.expect_err("a failed chat fails");
    assert!(err.contains("chat"), "{err}");
}

/// §3: an endpoint that advertises no model and has none configured has
/// nothing to ask, and that is a failure, not a pass.
#[tokio::test]
async fn no_model_to_ask_is_a_failure() {
    let s = Stub::start(vec![models(&[])]).await;
    let e = endpoint(&s.url(), "vllm", "", "");

    let err = check_endpoint(&e).await.expect_err("nothing to ask");
    assert!(err.contains("no model"), "{err}");
}
