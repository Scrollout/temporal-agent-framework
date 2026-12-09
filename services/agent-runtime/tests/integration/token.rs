//! Tests of the token activities (T039): `issueRunToken` and `revokeRunToken`.
//!
//! Source: contracts/internal-contracts.md sections 1 and 3 (idempotent, keyed by `runId`, the
//! token never in history, revoke idempotent, broker token API).
//!
//! Approach: no cluster, no Temporal server. Two axum fakes on ephemeral ports:
//! - a broker fake (`POST /internal/v1/run-tokens`, `DELETE /internal/v1/run-tokens/{runId}`);
//! - a Kubernetes API fake (`POST` and `DELETE` on `/api/v1/namespaces/{ns}/secrets`), with a
//!   real `kube::Client` pointed at it. So the tests check the real request shapes (path, verb,
//!   body) of the kube client, in place of an in-memory trait fake.

#[path = "../support/span_capture.rs"]
mod span_capture;

use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{Arc, Mutex, OnceLock},
};

use agent_runtime::activities::token::{
    ENV_BROKER_URL, ENV_SANDBOX_NAMESPACE, ENV_SECRET_PREFIX, TokenConfig, TokenError, TokenService,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, post},
};
use serde_json::{Value, json};

const NS: &str = "sandbox-ns";
const RUN_ID: &str = "0b5d6d52-6d0e-4a1f-9a55-3b1c0a0f7e11";

#[derive(Default)]
struct Broker {
    issued: usize,
    /// Status for `POST`; `None` = 201.
    issue_status: Option<u16>,
    /// Status for `DELETE`; `None` = 204.
    revoke_status: Option<u16>,
    issue_bodies: Vec<Value>,
    revoked: Vec<String>,
}

#[derive(Default)]
struct Kube {
    secrets: BTreeMap<String, Value>,
    /// Status for `POST`; `None` = normal behaviour.
    create_status: Option<u16>,
    delete_status: Option<u16>,
    requests: Vec<String>,
}

fn token_n(n: usize) -> String {
    format!("rtk_Zx{n}Qw8Lk3Pa9Vb2Nc7Md4Fe6Gh1Jt5Ry0UiOpAsDf")
}

async fn serve(app: Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

async fn broker_issue(
    State(s): State<Arc<Mutex<Broker>>>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let mut b = s.lock().unwrap();
    b.issue_bodies.push(body);
    if let Some(code) = b.issue_status {
        // The error body echoes a token-like string: it MUST NOT reach the activity error.
        return (
            StatusCode::from_u16(code).unwrap(),
            Json(json!({"title": "boom", "detail": token_n(999)})),
        );
    }
    b.issued += 1;
    let token = token_n(b.issued);
    (
        StatusCode::CREATED,
        Json(json!({"token": token, "expiresAt": "2030-01-01T00:00:00Z"})),
    )
}

async fn broker_revoke(
    State(s): State<Arc<Mutex<Broker>>>,
    Path(run_id): Path<String>,
) -> StatusCode {
    let mut b = s.lock().unwrap();
    b.revoked.push(run_id);
    StatusCode::from_u16(b.revoke_status.unwrap_or(204)).unwrap()
}

fn status_body(code: u16, reason: &str) -> Json<Value> {
    Json(json!({
        "kind": "Status", "apiVersion": "v1", "metadata": {}, "status": "Failure",
        "message": "fake", "reason": reason, "code": code
    }))
}

async fn kube_create(
    State(s): State<Arc<Mutex<Kube>>>,
    Path(ns): Path<String>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let mut k = s.lock().unwrap();
    k.requests.push(format!("POST {ns}"));
    if let Some(code) = k.create_status {
        return (
            StatusCode::from_u16(code).unwrap(),
            status_body(code, "Fake"),
        );
    }
    let name = body["metadata"]["name"].as_str().unwrap().to_owned();
    if k.secrets.contains_key(&name) {
        return (StatusCode::CONFLICT, status_body(409, "AlreadyExists"));
    }
    k.secrets.insert(name, body.clone());
    (StatusCode::CREATED, Json(body))
}

async fn kube_delete(
    State(s): State<Arc<Mutex<Kube>>>,
    Path((ns, name)): Path<(String, String)>,
) -> (StatusCode, Json<Value>) {
    let mut k = s.lock().unwrap();
    k.requests.push(format!("DELETE {ns} {name}"));
    if let Some(code) = k.delete_status {
        return (
            StatusCode::from_u16(code).unwrap(),
            status_body(code, "Fake"),
        );
    }
    if k.secrets.remove(&name).is_none() {
        return (StatusCode::NOT_FOUND, status_body(404, "NotFound"));
    }
    (
        StatusCode::OK,
        Json(json!({"kind": "Status", "apiVersion": "v1", "metadata": {}, "status": "Success"})),
    )
}

struct Fixture {
    service: TokenService,
    broker: Arc<Mutex<Broker>>,
    kube: Arc<Mutex<Kube>>,
}

/// One global subscriber per test binary: tracing caches callsite interest, so a per-test
/// subscriber would miss events of callsites that another test thread hit first. The buffer holds
/// the logs of every test; no test may leak a token into it.
fn init_logs() -> LogBuf {
    static LOGS: OnceLock<LogBuf> = OnceLock::new();
    LOGS.get_or_init(|| {
        let logs = LogBuf::default();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(logs.clone())
            .with_max_level(tracing::Level::TRACE)
            .finish();
        tracing::subscriber::set_global_default(subscriber).expect("one global subscriber");
        logs
    })
    .clone()
}

async fn fixture_with(prefix: &str, broker_url: Option<String>) -> Fixture {
    fixture_metered(prefix, broker_url, None).await
}

async fn fixture_metered(
    prefix: &str,
    broker_url: Option<String>,
    meter: Option<&telemetry::RedactingMeter>,
) -> Fixture {
    init_logs();
    let broker = Arc::new(Mutex::new(Broker::default()));
    let kube = Arc::new(Mutex::new(Kube::default()));
    let broker_addr = serve(
        Router::new()
            .route("/internal/v1/run-tokens", post(broker_issue))
            .route("/internal/v1/run-tokens/{run_id}", delete(broker_revoke))
            .with_state(broker.clone()),
    )
    .await;
    let kube_addr = serve(
        Router::new()
            .route("/api/v1/namespaces/{ns}/secrets", post(kube_create))
            .route(
                "/api/v1/namespaces/{ns}/secrets/{name}",
                delete(kube_delete),
            )
            .with_state(kube.clone()),
    )
    .await;
    let mut kube_config = kube::Config::new(format!("http://{kube_addr}").parse().unwrap());
    // The kube client retries 429, 503 and 504 by default; the tests check one call.
    kube_config.default_retry = false;
    let client = kube::Client::try_from(kube_config).unwrap();
    let config = TokenConfig {
        broker_url: broker_url.unwrap_or_else(|| format!("http://{broker_addr}/")),
        sandbox_namespace: NS.to_owned(),
        secret_prefix: prefix.to_owned(),
    };
    Fixture {
        service: match meter {
            Some(meter) => TokenService::with_meter(&config, client, meter).unwrap(),
            None => TokenService::new(&config, client).unwrap(),
        },
        broker,
        kube,
    }
}

async fn fixture() -> Fixture {
    fixture_with("", None).await
}

fn secret_name() -> String {
    format!("run-{RUN_ID}-token")
}

fn stored_token(secret: &Value) -> &str {
    secret["stringData"]["token"].as_str().unwrap()
}

#[tokio::test]
async fn issue_creates_the_secret_with_token_labels_and_namespace() {
    let f = fixture().await;
    let issued = f.service.issue(RUN_ID).await.expect("issue");
    assert_eq!(issued.secret_name, secret_name());

    assert_eq!(
        f.broker.lock().unwrap().issue_bodies,
        vec![json!({"runId": RUN_ID})]
    );
    let kube = f.kube.lock().unwrap();
    assert_eq!(kube.requests, vec![format!("POST {NS}")]);
    let secret = &kube.secrets[&secret_name()];
    assert_eq!(secret["metadata"]["namespace"], NS);
    assert_eq!(secret["type"], "Opaque");
    assert_eq!(stored_token(secret), token_n(1));
    assert_eq!(
        secret["metadata"]["labels"],
        json!({"app.kubernetes.io/managed-by": "agent-runtime", "run-id": RUN_ID})
    );
}

#[tokio::test]
async fn issue_uses_the_secret_prefix() {
    let f = fixture_with("ar-", None).await;
    let issued = f.service.issue(RUN_ID).await.expect("issue");
    assert_eq!(issued.secret_name, format!("ar-run-{RUN_ID}-token"));
    assert!(
        f.kube
            .lock()
            .unwrap()
            .secrets
            .contains_key(&issued.secret_name)
    );
}

#[tokio::test]
async fn issue_retried_leaves_one_secret_with_the_latest_token() {
    let f = fixture().await;
    let first = f.service.issue(RUN_ID).await.expect("first");
    let second = f.service.issue(RUN_ID).await.expect("retry");
    assert_eq!(first, second);
    let kube = f.kube.lock().unwrap();
    assert_eq!(kube.secrets.len(), 1);
    assert_eq!(stored_token(&kube.secrets[&secret_name()]), token_n(2));
    // create (409), delete, create again.
    assert_eq!(kube.requests.len(), 4);
}

#[tokio::test]
async fn broker_5xx_and_transient_4xx_are_retryable() {
    for code in [500, 502, 503, 408, 409, 429] {
        let f = fixture().await;
        f.broker.lock().unwrap().issue_status = Some(code);
        let e = f.service.issue(RUN_ID).await.expect_err("fails");
        assert!(e.retryable, "HTTP {code} must be retryable: {e}");
        assert!(e.message.contains(&code.to_string()));
        assert!(f.kube.lock().unwrap().secrets.is_empty());
    }
}

#[tokio::test]
async fn broker_unreachable_is_retryable() {
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let f = fixture_with("", Some(format!("http://{closed}"))).await;
    let e = f.service.issue(RUN_ID).await.expect_err("fails");
    assert!(e.retryable, "{e}");
    let e = f.service.revoke(RUN_ID).await.expect_err("fails");
    assert!(e.retryable, "{e}");
}

#[tokio::test]
async fn broker_4xx_is_not_retryable() {
    for code in [400, 401, 403, 404, 422] {
        let f = fixture().await;
        f.broker.lock().unwrap().issue_status = Some(code);
        let e = f.service.issue(RUN_ID).await.expect_err("fails");
        assert!(!e.retryable, "HTTP {code} must be final: {e}");
        assert!(e.message.contains(&code.to_string()));
    }
}

#[tokio::test]
async fn invalid_run_id_is_not_retryable_and_calls_nothing() {
    let f = fixture().await;
    for bad in ["", "Run_1", "../x", "-a"] {
        assert!(!f.service.issue(bad).await.expect_err("bad id").retryable);
        assert!(!f.service.revoke(bad).await.expect_err("bad id").retryable);
    }
    assert!(f.broker.lock().unwrap().issue_bodies.is_empty());
    assert!(f.broker.lock().unwrap().revoked.is_empty());
    assert!(f.kube.lock().unwrap().requests.is_empty());
}

#[tokio::test]
async fn revoke_deletes_at_the_broker_and_the_secret() {
    let f = fixture().await;
    f.service.issue(RUN_ID).await.expect("issue");
    f.service.revoke(RUN_ID).await.expect("revoke");
    assert_eq!(f.broker.lock().unwrap().revoked, vec![RUN_ID.to_owned()]);
    assert!(f.kube.lock().unwrap().secrets.is_empty());
    // Twice: idempotent.
    f.service.revoke(RUN_ID).await.expect("revoke again");
}

#[tokio::test]
async fn revoke_with_missing_items_succeeds() {
    let f = fixture().await;
    f.broker.lock().unwrap().revoke_status = Some(404);
    f.service.revoke(RUN_ID).await.expect("revoke");
    let k = f.kube.lock().unwrap();
    assert_eq!(k.requests, vec![format!("DELETE {NS} {}", secret_name())]);
}

#[tokio::test]
async fn revoke_still_deletes_the_secret_if_the_broker_fails() {
    let f = fixture().await;
    f.service.issue(RUN_ID).await.expect("issue");
    f.broker.lock().unwrap().revoke_status = Some(503);
    let e = f.service.revoke(RUN_ID).await.expect_err("broker down");
    assert!(e.retryable);
    assert!(f.kube.lock().unwrap().secrets.is_empty());
}

#[tokio::test]
async fn kube_errors_map_to_retryable_or_final() {
    for (code, retryable) in [
        (403, false),
        (401, false),
        (422, false),
        (409, true),
        (429, true),
        (500, true),
        (503, true),
    ] {
        let f = fixture().await;
        f.kube.lock().unwrap().create_status = Some(code);
        let e = f.service.issue(RUN_ID).await.expect_err("fails");
        assert_eq!(e.retryable, retryable, "create HTTP {code}: {e}");
        if code == 403 {
            assert!(
                e.message.contains("'create'") && e.message.contains("secrets"),
                "{e}"
            );
        }
    }
    let f = fixture().await;
    f.kube.lock().unwrap().delete_status = Some(403);
    let e = f.service.revoke(RUN_ID).await.expect_err("fails");
    assert!(!e.retryable);
    assert!(e.message.contains("'delete'"), "{e}");
}

#[derive(Clone, Default)]
struct LogBuf(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogBuf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuf {
    type Writer = LogBuf;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

#[tokio::test]
async fn no_token_value_in_errors_logs_or_debug_output() {
    let logs = init_logs();

    let mut seen: Vec<String> = Vec::new();
    let mut note = |e: &TokenError| {
        seen.push(format!("{e}"));
        seen.push(format!("{e:?}"));
        seen.push(format!("{:?}", e.clone().into_activity_error()));
    };

    let f = fixture().await;
    f.service.issue(RUN_ID).await.expect("issue");
    f.service.issue(RUN_ID).await.expect("retry");
    f.service.revoke(RUN_ID).await.expect("revoke");
    for code in [500, 400] {
        f.broker.lock().unwrap().issue_status = Some(code);
        note(&f.service.issue(RUN_ID).await.expect_err("broker"));
    }
    f.broker.lock().unwrap().issue_status = None;
    for code in [403, 500] {
        f.kube.lock().unwrap().create_status = Some(code);
        note(&f.service.issue(RUN_ID).await.expect_err("kube"));
    }

    let all = format!(
        "{}\n{}",
        seen.join("\n"),
        String::from_utf8_lossy(&logs.0.lock().unwrap())
    );
    assert!(all.contains("run token issued"), "capture works: {all}");
    for n in [1, 2, 3, 4, 999] {
        assert!(!all.contains(&token_n(n)), "token {n} leaked");
    }
    assert!(!all.contains("rtk_"), "an rtk_ value leaked");
}

/// T096: the generated client prints the response bytes in `InvalidResponsePayload`, and on
/// `201` those bytes hold the token. The activity error must carry a fixed text only.
#[tokio::test]
async fn invalid_201_payload_is_retryable_and_never_shows_the_body() {
    let leaked = token_n(777);
    for body in [
        // `expiresAt` is not a date-time.
        json!({"token": leaked, "expiresAt": "not-a-date"}),
        // The token is too short for the contract pattern and minimum length.
        json!({"token": format!("rtk_{}", &leaked[4..8]), "expiresAt": "2030-01-01T00:00:00Z"}),
        // The token field is missing; the body holds the token under another name.
        json!({"tok": leaked}),
    ] {
        let addr = serve(Router::new().route(
            "/internal/v1/run-tokens",
            post(move || {
                let body = body.clone();
                async move { (StatusCode::CREATED, Json(body)) }
            }),
        ))
        .await;
        let f = fixture_with("", Some(format!("http://{addr}"))).await;
        let e = f.service.issue(RUN_ID).await.expect_err("invalid payload");
        assert!(e.retryable, "{e}");
        let shown = format!("{e} {e:?} {:?}", e.clone().into_activity_error());
        assert!(!shown.contains("rtk_"), "token shown: {shown}");
        assert!(!shown.contains(&leaked[4..]), "token shown: {shown}");
        assert!(f.kube.lock().unwrap().secrets.is_empty());
    }
}

#[test]
fn config_requires_broker_url_and_namespace_and_has_no_defaults() {
    let e = TokenConfig::from_lookup(|_| None).expect_err("empty env");
    assert_eq!(e.missing, vec![ENV_BROKER_URL, ENV_SANDBOX_NAMESPACE]);
    assert!(e.to_string().contains(ENV_BROKER_URL));

    let e = TokenConfig::from_lookup(|n| (n == ENV_BROKER_URL).then(|| "  ".to_owned()))
        .expect_err("blank");
    assert!(e.missing.contains(&ENV_BROKER_URL.to_owned()));
}

#[test]
fn config_reads_all_values_and_validates() {
    let env = |n: &str| {
        let value = match n {
            ENV_BROKER_URL => "http://broker:8080",
            ENV_SANDBOX_NAMESPACE => "agents-sandbox",
            ENV_SECRET_PREFIX => "ar-",
            _ => return None,
        };
        Some(value.to_owned())
    };
    let c = TokenConfig::from_lookup(env).expect("config");
    assert_eq!(c.broker_url, "http://broker:8080");
    assert_eq!(c.sandbox_namespace, "agents-sandbox");
    assert_eq!(c.secret_prefix, "ar-");

    let no_prefix = |n: &str| (n != ENV_SECRET_PREFIX).then(|| env(n)).flatten();
    assert_eq!(
        TokenConfig::from_lookup(no_prefix).unwrap().secret_prefix,
        ""
    );

    let bad = |n: &str| match n {
        ENV_BROKER_URL => Some("not a url".to_owned()),
        ENV_SANDBOX_NAMESPACE => Some("ns".to_owned()),
        ENV_SECRET_PREFIX => Some("Bad_Prefix".to_owned()),
        _ => None,
    };
    let e = TokenConfig::from_lookup(bad).expect_err("invalid");
    assert_eq!(e.invalid.len(), 2);
}

/// T099 (FR-016, constitution VII): each token activity is counted and timed by activity and
/// outcome. Attributes are bounded: no run id, token or error text.
#[tokio::test]
async fn token_activities_emit_execution_and_duration_metrics() {
    use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
    use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};

    let exporter = InMemoryMetricExporter::default();
    let provider = SdkMeterProvider::builder()
        .with_reader(PeriodicReader::builder(exporter.clone()).build())
        .build();
    let meter = telemetry::RedactingMeter::new(opentelemetry::metrics::MeterProvider::meter(
        &provider,
        "agent-runtime",
    ));
    let f = fixture_metered("", None, Some(&meter)).await;

    f.service.issue(RUN_ID).await.expect("issue ok");
    f.service.revoke(RUN_ID).await.expect("revoke ok");
    f.broker.lock().unwrap().issue_status = Some(503);
    f.service.issue(RUN_ID).await.expect_err("retryable");
    f.broker.lock().unwrap().issue_status = Some(400);
    f.service.issue(RUN_ID).await.expect_err("fatal");
    f.service.issue("Not Valid").await.expect_err("fatal");

    provider.force_flush().unwrap();
    let finished = exporter.get_finished_metrics().unwrap();
    let last = finished.last().expect("exported metrics");
    let mut counts: Vec<(String, String, u64)> = Vec::new();
    let mut timed: Vec<(String, String, u64)> = Vec::new();
    let pair = |attrs: Vec<&opentelemetry::KeyValue>| {
        assert_eq!(attrs.len(), 2, "bounded attributes: {attrs:?}");
        let get = |k: &str| {
            attrs
                .iter()
                .find(|kv| kv.key.as_str() == k)
                .unwrap_or_else(|| panic!("attribute {k}"))
                .value
                .to_string()
        };
        (get("activity"), get("outcome"))
    };
    for sm in last.scope_metrics() {
        for m in sm.metrics() {
            match (m.name(), m.data()) {
                (
                    "agent_runtime.activity.executions",
                    AggregatedMetrics::U64(MetricData::Sum(s)),
                ) => {
                    for dp in s.data_points() {
                        let (a, o) = pair(dp.attributes().collect());
                        counts.push((a, o, dp.value()));
                    }
                }
                (
                    "agent_runtime.activity.duration",
                    AggregatedMetrics::F64(MetricData::Histogram(h)),
                ) => {
                    for dp in h.data_points() {
                        let (a, o) = pair(dp.attributes().collect());
                        assert!(dp.sum() >= 0.0);
                        timed.push((a, o, dp.count()));
                    }
                }
                (other, _) => panic!("unexpected metric {other}"),
            }
        }
    }
    counts.sort();
    timed.sort();
    let expected = vec![
        ("issueRunToken".to_owned(), "fatal_error".to_owned(), 2),
        ("issueRunToken".to_owned(), "ok".to_owned(), 1),
        ("issueRunToken".to_owned(), "retryable_error".to_owned(), 1),
        ("revokeRunToken".to_owned(), "ok".to_owned(), 1),
    ];
    assert_eq!(counts, expected);
    assert_eq!(timed, expected);
    let dump = format!("{finished:?}");
    assert!(!dump.contains(RUN_ID), "metrics carry the run id");
    assert!(!dump.contains(&token_n(1)), "metrics carry a token");
}

/// T111 (FR-016, constitution VII): token activity work runs inside a span with the run ID.
#[tokio::test]
async fn token_activities_run_in_a_span_with_the_run_id() {
    let capture = span_capture::SpanCapture::default();
    let _guard = capture.install();
    let f = fixture().await;

    f.service.issue(RUN_ID).await.expect("issue ok");
    f.service.revoke(RUN_ID).await.expect("revoke ok");

    let seen = capture.run_ids();
    assert!(
        seen.iter().filter(|r| *r == RUN_ID).count() >= 2,
        "a span per activity: {seen:?}"
    );
}
