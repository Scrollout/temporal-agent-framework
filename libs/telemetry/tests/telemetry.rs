//! T015: tests for config loading and redaction. Written before T016.

use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};

use telemetry::{
    Config, ConfigError, DEFAULT_LOG_LEVEL, ENV_LOG_LEVEL, ENV_OTLP_ENDPOINT, ENV_SERVICE_NAME,
    REDACTED, is_sensitive_field, redact, redacting_layer, run_span,
};
use tracing_subscriber::{Registry, layer::SubscriberExt};

const API_KEY: &str = "sk-ant-api03-Zx9QmT4vLp2WnR7sK8dHc3YbF6gJ1aE5uO0iV";
const RUN_TOKEN: &str = "rtk_Qw3Er7Ty1Ui9Op5As2Df8Gh4Jk6Lz0Xc";
// A fake JWT: the redaction test checks that telemetry removes it.
// nosemgrep: generic.secrets.security.detected-jwt-token.detected-jwt-token
const BEARER: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ1c2VyIn0.c2lnbmF0dXJlMTIzNDU2";
const RUN_ID: &str = "4f0c2d6e-8a1b-4c3d-9e5f-7a6b5c4d3e2f";

fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |k| map.get(k).cloned()
}

// ---- configuration ----

#[test]
fn config_loads_all_values() {
    let cfg = Config::from_lookup(lookup(&[
        (ENV_SERVICE_NAME, "control-api"),
        (ENV_OTLP_ENDPOINT, "http://collector.example:4317"),
        (ENV_LOG_LEVEL, "debug"),
    ]))
    .unwrap();
    assert_eq!(cfg.service_name, "control-api");
    assert_eq!(cfg.otlp_endpoint, "http://collector.example:4317");
    assert_eq!(cfg.log_level, "debug");
}

#[test]
fn config_log_level_defaults_when_unset() {
    let cfg = Config::from_lookup(lookup(&[
        (ENV_SERVICE_NAME, "control-api"),
        (ENV_OTLP_ENDPOINT, "http://collector.example:4317"),
    ]))
    .unwrap();
    assert_eq!(cfg.log_level, DEFAULT_LOG_LEVEL);
}

#[test]
fn config_missing_service_name_names_it() {
    let err = Config::from_lookup(lookup(&[(
        ENV_OTLP_ENDPOINT,
        "http://collector.example:4317",
    )]))
    .unwrap_err();
    assert_eq!(
        err,
        ConfigError::Missing(vec![ENV_SERVICE_NAME.to_string()])
    );
    assert!(err.to_string().contains(ENV_SERVICE_NAME));
}

#[test]
fn config_missing_endpoint_names_it() {
    let err = Config::from_lookup(lookup(&[(ENV_SERVICE_NAME, "control-api")])).unwrap_err();
    assert_eq!(
        err,
        ConfigError::Missing(vec![ENV_OTLP_ENDPOINT.to_string()])
    );
    assert!(err.to_string().contains(ENV_OTLP_ENDPOINT));
}

#[test]
fn config_empty_env_fails_with_no_defaults() {
    let err = Config::from_lookup(lookup(&[])).unwrap_err();
    let ConfigError::Missing(names) = &err;
    assert!(names.contains(&ENV_SERVICE_NAME.to_string()));
    assert!(names.contains(&ENV_OTLP_ENDPOINT.to_string()));
    assert!(!names.contains(&ENV_LOG_LEVEL.to_string()));
    let text = err.to_string().to_lowercase();
    assert!(!text.contains("localhost") && !text.contains("127.0.0.1"));
}

#[test]
fn config_blank_values_count_as_missing() {
    let err = Config::from_lookup(lookup(&[
        (ENV_SERVICE_NAME, "   "),
        (ENV_OTLP_ENDPOINT, ""),
    ]))
    .unwrap_err();
    let ConfigError::Missing(names) = err;
    assert_eq!(names.len(), 2);
}

#[test]
fn config_error_never_contains_values() {
    let secret = "sk-ant-should-not-appear-in-errors-0123456789";
    let err = Config::from_lookup(lookup(&[(ENV_OTLP_ENDPOINT, secret)])).unwrap_err();
    assert!(!err.to_string().contains(secret));
    assert!(!format!("{err:?}").contains(secret));
}

// ---- redaction: pure function ----

#[test]
fn redacts_anthropic_api_key_in_text() {
    let input = format!("calling model with key {API_KEY} now");
    let out = redact(&input);
    assert!(!out.contains(API_KEY));
    assert!(!out.contains(&API_KEY[..8]));
    assert!(out.contains(REDACTED));
    assert!(out.starts_with("calling model with key "));
    assert!(out.ends_with(" now"));
}

#[test]
fn redacts_authorization_bearer_header() {
    let input = format!("Authorization: Bearer {BEARER}");
    let out = redact(&input);
    assert!(!out.contains(BEARER));
    assert!(!out.contains(&BEARER[..8]));
    assert!(out.contains(REDACTED));
}

#[test]
fn redacts_bearer_without_header_name() {
    let input = format!("got Bearer {BEARER} from client");
    let out = redact(&input);
    assert!(!out.contains(BEARER));
}

#[test]
fn redacts_x_api_key_header() {
    let out = redact("x-api-key: abc123SECRETvalue");
    assert!(!out.contains("abc123SECRETvalue"));
    let out = redact("X-Api-Key: abc123SECRETvalue");
    assert!(!out.contains("abc123SECRETvalue"));
}

#[test]
fn redacts_run_token() {
    let input = format!("run token {RUN_TOKEN} issued");
    let out = redact(&input);
    assert!(!out.contains(RUN_TOKEN));
    assert!(!out.contains(&RUN_TOKEN[..8]));
}

#[test]
fn redacts_key_inside_json_body() {
    let body = format!(r#"{{"model":"x","api_key":"{API_KEY}","n":1}}"#);
    let out = redact(&body);
    assert!(!out.contains(API_KEY));
    assert!(!out.contains(&API_KEY[..8]));
    assert!(out.contains(r#""model":"x""#));
    assert!(out.contains(r#""n":1"#));
}

#[test]
fn redacts_json_values_under_sensitive_names() {
    for name in ["password", "secret", "token", "authorization", "credential"] {
        let input = format!(r#"{{"{name}":"hunter2-value"}}"#);
        let out = redact(&input);
        assert!(!out.contains("hunter2-value"), "leaked under {name}");
    }
}

#[test]
fn redacts_generic_high_entropy_token() {
    let tok = "aB3dE5fG7hJ9kL1mN3pQ5rS7tU9vW1xY3zA5bC7d";
    let input = format!("opaque {tok} seen");
    let out = redact(&input);
    assert!(!out.contains(tok));
}

#[test]
fn redacts_every_occurrence() {
    let input = format!("{API_KEY} and {API_KEY}");
    let out = redact(&input);
    assert!(!out.contains(&API_KEY[..12]));
    assert_eq!(out.matches(REDACTED).count(), 2);
}

#[test]
fn plain_text_passes_unchanged() {
    for s in [
        "run started",
        "workflow completed in 42 ms",
        "listing 3 runs, newest first",
        "",
        "the token bucket is full", // word alone is not a secret value
    ] {
        let out = redact(s);
        assert_eq!(out, s);
        assert!(matches!(out, std::borrow::Cow::Borrowed(_)), "copied: {s}");
    }
}

#[test]
fn uuid_run_id_is_not_redacted() {
    let msg = format!("run {RUN_ID} started");
    assert_eq!(redact(&msg), msg);
}

#[test]
fn sensitive_field_names() {
    for n in [
        "password",
        "PASSWORD",
        "secret",
        "client_secret",
        "token",
        "Token",
        "run_token",
        "api_key",
        "API_KEY",
        "authorization",
        "Authorization",
        "credential",
        "credentials",
    ] {
        assert!(is_sensitive_field(n), "{n} must be sensitive");
    }
    for n in ["run_id", "service_name", "message", "seq", "endpoint"] {
        assert!(!is_sensitive_field(n), "{n} must not be sensitive");
    }
}

// ---- capture through the layer ----

#[derive(Clone, Default)]
struct Buf(Arc<Mutex<Vec<u8>>>);

impl Write for Buf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Buf {
    type Writer = Buf;
    fn make_writer(&'a self) -> Buf {
        self.clone()
    }
}

fn capture(f: impl FnOnce()) -> String {
    let buf = Buf::default();
    let sub = Registry::default().with(redacting_layer(buf.clone()));
    tracing::subscriber::with_default(sub, f);
    let bytes = buf.0.lock().unwrap().clone();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn events_in_run_span_carry_run_id() {
    let out = capture(|| {
        let span = run_span(RUN_ID);
        let _g = span.enter();
        tracing::info!("run started");
    });
    assert!(out.contains(&format!("run_id={RUN_ID}")), "got: {out}");
    assert!(out.contains("run started"));
}

#[test]
fn secrets_never_reach_output() {
    let out = capture(|| {
        let span = run_span(RUN_ID);
        let _g = span.enter();
        tracing::info!("key is {}", API_KEY);
        tracing::info!(detail = API_KEY, "structured field value");
        tracing::warn!(api_key = "plainsecretvalue99", "sensitive field name");
        tracing::warn!(password = "hunter2-value", token = RUN_TOKEN, "more");
        tracing::error!(authorization = %format!("Bearer {BEARER}"), "auth header");
        tracing::info!("header x-api-key: abc123SECRETvalue");
        tracing::info!("Authorization: Bearer {}", BEARER);
        tracing::info!("body {{\"api_key\":\"{}\"}}", API_KEY);
        tracing::info!("run token {}", RUN_TOKEN);
    });
    for secret in [
        API_KEY,
        RUN_TOKEN,
        BEARER,
        "plainsecretvalue99",
        "hunter2-value",
        "abc123SECRETvalue",
    ] {
        assert!(!out.contains(secret), "leaked {secret} in: {out}");
        assert!(
            !out.contains(&secret[..8]),
            "prefix of {secret} leaked in: {out}"
        );
    }
    assert!(out.contains(REDACTED));
    assert!(
        out.contains(&format!("run_id={RUN_ID}")),
        "run_id lost: {out}"
    );
}

#[test]
fn secrets_in_span_fields_never_reach_output() {
    let out = capture(|| {
        let span = tracing::info_span!("call", token = RUN_TOKEN, note = API_KEY);
        let _g = span.enter();
        tracing::info!("inside");
    });
    assert!(!out.contains(RUN_TOKEN) && !out.contains(&RUN_TOKEN[..8]));
    assert!(!out.contains(API_KEY) && !out.contains(&API_KEY[..8]));
}

#[test]
fn normal_events_are_not_over_redacted() {
    let out = capture(|| {
        let span = run_span(RUN_ID);
        let _g = span.enter();
        tracing::info!(seq = 7, "chunk stored");
    });
    assert!(out.contains("chunk stored"));
    assert!(out.contains("seq=7"));
    assert!(out.contains(&format!("run_id={RUN_ID}")));
    assert!(!out.contains(REDACTED));
}
