//! T016: exported spans never carry secrets. Uses an in-memory exporter.

use opentelemetry::trace::TracerProvider as _;
use opentelemetry::{KeyValue, Value};
use opentelemetry_sdk::trace::{InMemorySpanExporter, SdkTracerProvider};
use telemetry::{REDACTED, RedactingExporter, redact, run_span};
use tracing_subscriber::{Registry, layer::SubscriberExt};

const API_KEY: &str = "sk-ant-api03-Zx9QmT4vLp2WnR7sK8dHc3YbF6gJ1aE5uO0iV";
const RUN_TOKEN: &str = "rtk_Qw3Er7Ty1Ui9Op5As2Df8Gh4Jk6Lz0Xc";
const RUN_ID: &str = "4f0c2d6e-8a1b-4c3d-9e5f-7a6b5c4d3e2f";

fn attr(attrs: &[KeyValue], key: &str) -> Option<String> {
    attrs
        .iter()
        .find(|kv| kv.key.as_str() == key)
        .map(|kv| match &kv.value {
            Value::String(s) => s.as_str().to_owned(),
            other => other.to_string(),
        })
}

#[test]
fn exported_spans_keep_run_id_and_drop_secrets() {
    let mem = InMemorySpanExporter::default();
    let provider = SdkTracerProvider::builder()
        .with_simple_exporter(RedactingExporter::new(mem.clone()))
        .build();
    let sub = Registry::default()
        .with(tracing_opentelemetry::layer().with_tracer(provider.tracer("test")));
    tracing::subscriber::with_default(sub, || {
        let span = run_span(RUN_ID);
        let _g = span.enter();
        let call = tracing::info_span!("call", token = RUN_TOKEN, note = API_KEY, seq = 7);
        let _c = call.enter();
        tracing::info!(detail = API_KEY, "key is {}", API_KEY);
        tracing::warn!(api_key = "plainsecretvalue99", "sensitive field name");
    });
    provider.force_flush().unwrap();
    let spans = mem.get_finished_spans().unwrap();
    assert_eq!(spans.len(), 2);

    let dump = format!("{spans:?}");
    for secret in [API_KEY, RUN_TOKEN, "plainsecretvalue99"] {
        assert!(!dump.contains(secret), "leaked {secret}");
        assert!(!dump.contains(&secret[..8]), "prefix of {secret} leaked");
    }
    assert!(dump.contains(REDACTED));

    let run = spans.iter().find(|s| s.name == "run").unwrap();
    assert_eq!(attr(&run.attributes, "run_id").as_deref(), Some(RUN_ID));
    let call = spans.iter().find(|s| s.name == "call").unwrap();
    assert_eq!(attr(&call.attributes, "token").as_deref(), Some(REDACTED));
    assert_eq!(attr(&call.attributes, "seq").as_deref(), Some("7"));
}

#[test]
fn redact_edge_cases() {
    assert_eq!(redact("password=hunter2 ok"), "password=[REDACTED] ok");
    assert_eq!(
        redact("Authorization: Basic dXNlcjpwYXNz"),
        "Authorization: Basic [REDACTED]"
    );
    assert_eq!(redact("X-API-KEY: abc"), "X-API-KEY: [REDACTED]");
    assert_eq!(redact("bearer of news"), "bearer of news");
    assert_eq!(
        redact("héllo wörld token: ünï"),
        "héllo wörld token: [REDACTED]"
    );
    let kebab = "a-very-long-kebab-case-identifier-name-here";
    assert_eq!(redact(kebab), kebab);
}

#[test]
fn exported_span_string_arrays_drop_secrets() {
    use opentelemetry::Array;
    use opentelemetry::trace::{Span as _, Tracer as _};
    let mem = InMemorySpanExporter::default();
    let provider = SdkTracerProvider::builder()
        .with_simple_exporter(RedactingExporter::new(mem.clone()))
        .build();
    let mut span = provider.tracer("test").start("array");
    span.set_attribute(KeyValue::new(
        "values",
        Value::Array(Array::String(vec![API_KEY.into(), "plain".into()])),
    ));
    span.end();
    provider.force_flush().unwrap();
    let spans = mem.get_finished_spans().unwrap();
    let values = spans[0]
        .attributes
        .iter()
        .find(|kv| kv.key.as_str() == "values")
        .map(|kv| kv.value.clone());
    match values {
        Some(Value::Array(Array::String(items))) => {
            let items: Vec<&str> = items.iter().map(|s| s.as_str()).collect();
            assert_eq!(items, [REDACTED, "plain"]);
        }
        other => panic!("values attribute missing or changed type: {other:?}"),
    }
}
