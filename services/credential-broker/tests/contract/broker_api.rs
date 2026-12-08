//! Contract tests for the credential broker (token API and model proxy).
//!
//! Source: api/v1/README.md (published contract), specs/001-tracer-bullet/contracts/
//! internal-contracts.md section 3, data-model.md ("RunToken", "CredentialUseRecord",
//! "Delegated credential"), research.md R10 ("Token check").
//!
//! Test-first (T027): `credential_broker::app` is `todo!()` until T030 (token API) and T031
//! (model proxy). These tests fail until then.
//!
//! Setup per test: a throwaway database (env `CREDENTIAL_BROKER_TEST_DATABASE_URL`, superuser
//! URL), the migrations from `migrations/`, the broker app in process on 127.0.0.1:0 with a pool
//! that connects as `credential_broker_runtime`, and a fake upstream on 127.0.0.1:0 that records
//! the requests it receives.
//!
//! Assumptions the implementation must meet:
//! - the token hash is SHA-256 over the UTF-8 bytes of the full token string (with `rtk_`);
//! - every proxy request writes exactly one `credential_use_records` row, also a request without
//!   a token (`rejected_token`); a token at its limit gives `rejected_limit`;
//! - `forwarded` and `rejected_limit` records carry the run id of the token (from
//!   `consume_run_token`). A `rejected_token` record has no known run: the broker writes a fixed
//!   non-empty placeholder (e.g. `unknown`). data-model.md does not fix it, so the tests only
//!   check that it is non-empty;
//! - rejected requests return `401` and never reach the upstream;
//! - an upstream response with status >= 500 is passed through and recorded as `upstream_error`
//!   with its status; any other upstream response is recorded as `forwarded`.
//!
//! SQL rule (constitution VIII): all SQL lives in `tests/contract/sql/*.sql` (and the shared
//! create/drop files of the access tests). `run_sql` is the single place that loads SQL text.

use std::convert::Infallible;
use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::response::Response;
use credential_broker::{BrokerConfig, CredentialKind};
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgRow};
use sqlx::{Connection, PgConnection, Row};
use tokio::net::TcpListener;
use tokio::sync::{Mutex as AsyncMutex, Notify, mpsc};
use tokio_stream::wrappers::ReceiverStream;

const CREATE_DATABASE: &str = include_str!("../integration/sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("../integration/sql/drop_database.sql");
const INSERT_TOKEN_PLAIN: &str = include_str!("sql/insert_token_plain.sql");
const AUDIT_RECORDS: &str = include_str!("sql/audit_records.sql");
const COUNT_TOKEN_HASH_OF: &str = include_str!("sql/count_token_hash_of.sql");
const COUNT_TOKEN_BYTES: &str = include_str!("sql/count_token_bytes.sql");
const EXPIRY_IN_FUTURE: &str = include_str!("sql/expiry_in_future.sql");
const COUNT_REVOKED: &str = include_str!("sql/count_revoked.sql");

const UPSTREAM_BODY: &str = r#"{"id":"msg_fixed","content":"hello"}"#;
const STREAM_PART_1: &str = "data: one\n\n";
const STREAM_PART_2: &str = "data: two\n\n";
const REQUEST_BODY: &str = r#"{"model":"m","prompt":"hi"}"#;

static SETUP_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());
static ADMIN_OPTIONS: OnceLock<PgConnectOptions> = OnceLock::new();

fn admin_options() -> PgConnectOptions {
    ADMIN_OPTIONS
        .get_or_init(|| {
            let url = std::env::var("CREDENTIAL_BROKER_TEST_DATABASE_URL").expect(
                "CREDENTIAL_BROKER_TEST_DATABASE_URL is not set. Set it to a superuser URL of a \
                 PostgreSQL 16 server, e.g. postgres://user:pass@host:port/postgres",
            );
            PgConnectOptions::from_str(&url)
                .expect("CREDENTIAL_BROKER_TEST_DATABASE_URL is not valid")
        })
        .clone()
}

/// Runs one SQL file with text binds. Returns all rows.
async fn run_sql(
    conn: &mut PgConnection,
    sql: &'static str,
    binds: &[&str],
) -> Result<Vec<PgRow>, sqlx::Error> {
    let mut query = sqlx::query(sql); // sql-check: allow loads text of a reviewed .sql file via include_str!
    for bind in binds {
        query = query.bind(*bind);
    }
    query.fetch_all(&mut *conn).await
}

async fn count(conn: &mut PgConnection, sql: &'static str, binds: &[&str]) -> i64 {
    let rows = run_sql(conn, sql, binds).await.expect("count query failed");
    rows[0].get::<i64, _>(0)
}

struct TestDb {
    name: String,
    options: PgConnectOptions,
}

impl TestDb {
    /// Creates the database and applies the migrations as the admin user.
    async fn create() -> Self {
        let name = format!("credential_broker_test_{}", uuid::Uuid::now_v7().simple());
        let admin = admin_options();
        let _guard = SETUP_LOCK.lock().await;
        let mut conn = PgConnection::connect_with(&admin)
            .await
            .expect("cannot connect as admin");
        let create = CREATE_DATABASE.replace("{db}", &name);
        run_sql(&mut conn, Box::leak(create.into_boxed_str()), &[])
            .await
            .expect("cannot create test database");
        let options = admin.database(&name);
        let mut migrated = PgConnection::connect_with(&options)
            .await
            .expect("cannot connect");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        Migrator::new(dir.as_path())
            .await
            .expect("cannot read migrations")
            .run(&mut migrated)
            .await
            .expect("migrations failed");
        migrated.close().await.expect("close failed");
        conn.close().await.expect("close failed");
        Self { name, options }
    }

    async fn admin_session(&self) -> PgConnection {
        PgConnection::connect_with(&self.options)
            .await
            .expect("cannot connect")
    }

    /// Pool for the broker: every connection runs as `credential_broker_runtime`
    /// (startup parameter, no SQL text).
    async fn runtime_pool(&self) -> PgPool {
        PgPoolOptions::new()
            .max_connections(5)
            .connect_with(
                self.options
                    .clone()
                    .options([("role", "credential_broker_runtime")]),
            )
            .await
            .expect("cannot connect as credential_broker_runtime")
    }

    async fn drop_database(self) {
        let mut conn = PgConnection::connect_with(&admin_options())
            .await
            .expect("connect");
        let drop = DROP_DATABASE.replace("{db}", &self.name);
        run_sql(&mut conn, Box::leak(drop.into_boxed_str()), &[])
            .await
            .expect("drop failed");
        conn.close().await.expect("close failed");
    }
}

/// One request seen by the fake upstream.
#[derive(Clone, Debug)]
struct Seen {
    method: String,
    path_and_query: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Default)]
struct UpstreamState {
    seen: Arc<Mutex<Vec<Seen>>>,
    /// Releases the second stream part.
    release: Arc<Notify>,
}

async fn upstream_handler(State(state): State<UpstreamState>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let body = axum::body::to_bytes(body, 1 << 20)
        .await
        .expect("read body")
        .to_vec();
    let path = parts.uri.path().to_string();
    state.seen.lock().expect("lock").push(Seen {
        method: parts.method.to_string(),
        path_and_query: parts
            .uri
            .path_and_query()
            .map(|p| p.to_string())
            .unwrap_or_default(),
        headers: parts
            .headers
            .iter()
            .map(|(k, v)| (k.to_string(), String::from_utf8_lossy(v.as_bytes()).into()))
            .collect(),
        body,
    });
    match path.as_str() {
        "/v1/stream" => {
            let (tx, rx) = mpsc::channel::<Result<Bytes, Infallible>>(4);
            let release = state.release.clone();
            tokio::spawn(async move {
                let _ = tx.send(Ok(Bytes::from(STREAM_PART_1))).await;
                release.notified().await;
                let _ = tx.send(Ok(Bytes::from(STREAM_PART_2))).await;
            });
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from_stream(ReceiverStream::new(rx)))
                .expect("response")
        }
        "/v1/fail" => Response::builder()
            .status(StatusCode::SERVICE_UNAVAILABLE)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"error":"overloaded"}"#))
            .expect("response"),
        _ => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-upstream-marker", "m1")
            .body(Body::from(UPSTREAM_BODY))
            .expect("response"),
    }
}

async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve");
    });
    format!("http://{addr}")
}

/// A canary credential: shaped like a real one, random per test.
fn canary(kind: CredentialKind) -> String {
    let id = format!(
        "{}{}",
        uuid::Uuid::now_v7().simple(),
        uuid::Uuid::now_v7().simple()
    );
    match kind {
        CredentialKind::ApiKey => format!("sk-ant-api03-{id}"),
        CredentialKind::SubscriptionToken => format!("sk-ant-oat01-{id}"),
    }
}

struct Env {
    db: TestDb,
    broker: String,
    upstream: UpstreamState,
    client: reqwest::Client,
    credential: String,
}

impl Env {
    async fn start(kind: CredentialKind, request_limit: u32) -> Self {
        let db = TestDb::create().await;
        let upstream = UpstreamState::default();
        let upstream_url = serve(
            Router::new()
                .fallback(upstream_handler)
                .with_state(upstream.clone()),
        )
        .await;
        let credential = canary(kind);
        let config = BrokerConfig {
            upstream_base_url: upstream_url,
            credential: credential.clone(),
            credential_kind: kind,
            token_ttl: Duration::from_secs(3600),
            request_limit,
        };
        let broker = serve(credential_broker::app(config, db.runtime_pool().await)).await;
        Self {
            db,
            broker,
            upstream,
            client: reqwest::Client::new(),
            credential,
        }
    }

    async fn finish(self) {
        self.db.drop_database().await;
    }

    async fn admin(&self) -> PgConnection {
        self.db.admin_session().await
    }

    /// `POST /internal/v1/run-tokens`; returns `(token, expiresAt)`.
    async fn issue(&self, run_id: &str) -> (String, String) {
        let resp = self
            .client
            .post(format!("{}/internal/v1/run-tokens", self.broker))
            .header("content-type", "application/json")
            .body(format!(r#"{{"runId":"{run_id}"}}"#))
            .send()
            .await
            .expect("issue request");
        assert_eq!(resp.status(), 201, "issue status");
        let text = resp.text().await.expect("issue body");
        let json: serde_json::Value = serde_json::from_str(&text).expect("issue body is JSON");
        let token = json["token"].as_str().expect("token").to_string();
        let expires = json["expiresAt"].as_str().expect("expiresAt").to_string();
        (token, expires)
    }

    async fn revoke(&self, run_id: &str) -> reqwest::Response {
        self.client
            .delete(format!("{}/internal/v1/run-tokens/{run_id}", self.broker))
            .send()
            .await
            .expect("revoke request")
    }

    /// Proxy request with the run token (or none) in `x-api-key`.
    async fn proxy(&self, path: &str, token: Option<&str>) -> reqwest::Response {
        let mut req = self
            .client
            .post(format!("{}{path}", self.broker))
            .header("content-type", "application/json")
            .header("anthropic-version", "2023-06-01")
            .body(REQUEST_BODY);
        if let Some(token) = token {
            req = req.header("x-api-key", token);
        }
        req.send().await.expect("proxy request")
    }

    /// Token fixture with a known plaintext, inserted as admin (SHA-256 done in SQL).
    async fn fixture(
        &self,
        token: &str,
        run_id: &str,
        expires_in_secs: i32,
        revoked: bool,
        limit: i32,
        used: i32,
    ) {
        let mut admin = self.admin().await;
        run_sql(
            &mut admin,
            INSERT_TOKEN_PLAIN,
            &[
                token,
                run_id,
                &expires_in_secs.to_string(),
                if revoked { "true" } else { "false" },
                &limit.to_string(),
                &used.to_string(),
            ],
        )
        .await
        .expect("insert token fixture failed");
        admin.close().await.expect("close failed");
    }

    /// `(upstream_status, outcome)` of all audit rows in insert order.
    async fn audit(&self) -> Vec<(Option<i32>, String)> {
        let mut admin = self.admin().await;
        let rows = run_sql(&mut admin, AUDIT_RECORDS, &[])
            .await
            .expect("audit query failed");
        for row in &rows {
            assert!(
                !row.get::<String, _>("run_id").is_empty(),
                "audit row without run_id"
            );
        }
        admin.close().await.expect("close failed");
        rows.iter()
            .map(|r| (r.get("upstream_status"), r.get("outcome")))
            .collect()
    }

    /// `run_id` of all audit rows in insert order.
    async fn audit_runs(&self) -> Vec<String> {
        let mut admin = self.admin().await;
        let rows = run_sql(&mut admin, AUDIT_RECORDS, &[])
            .await
            .expect("audit query failed");
        admin.close().await.expect("close failed");
        rows.iter().map(|r| r.get("run_id")).collect()
    }

    fn seen(&self) -> Vec<Seen> {
        self.upstream.seen.lock().expect("lock").clone()
    }
}

/// A token in the contract shape that the broker never issued.
fn unknown_token() -> String {
    format!(
        "rtk_{}{}",
        uuid::Uuid::now_v7().simple(),
        uuid::Uuid::now_v7().simple()
    )
}

fn assert_token_shape(token: &str) {
    assert!(token.starts_with("rtk_"), "token prefix");
    assert!(token.len() >= 32, "token length {}", token.len());
    assert!(
        token[4..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "token alphabet"
    );
}

/// `401`; no credential data and no token in body or headers.
async fn assert_rejected(env: &Env, resp: reqwest::Response, token: Option<&str>, what: &str) {
    assert_eq!(resp.status(), 401, "{what}: status");
    let headers = format!("{:?}", resp.headers());
    let body = resp.text().await.expect("body");
    for secret in [Some(env.credential.as_str()), token].into_iter().flatten() {
        assert!(!body.contains(secret), "{what}: secret in body");
        assert!(!headers.contains(secret), "{what}: secret in headers");
    }
    assert!(!body.contains("sk-ant-"), "{what}: credential-like text");
}

const BOTH: [CredentialKind; 2] = [CredentialKind::ApiKey, CredentialKind::SubscriptionToken];

#[tokio::test]
async fn issue_returns_token_and_stores_only_its_hash() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, expires_at) = env.issue("run-issue").await;
    assert_token_shape(&token);

    let mut admin = env.admin().await;
    let in_future = run_sql(&mut admin, EXPIRY_IN_FUTURE, &[&expires_at])
        .await
        .expect("expiresAt must be a timestamp");
    assert!(
        in_future[0].get::<bool, _>(0),
        "expiresAt is not in the future"
    );
    assert_eq!(
        count(&mut admin, COUNT_TOKEN_HASH_OF, &["run-issue", &token]).await,
        1,
        "the SHA-256 of the token is stored"
    );
    assert_eq!(
        count(&mut admin, COUNT_TOKEN_BYTES, &[&token]).await,
        0,
        "token bytes are stored"
    );
    admin.close().await.expect("close failed");
    env.finish().await;
}

#[tokio::test]
async fn revoke_is_idempotent_and_ends_the_token() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, _) = env.issue("run-revoke").await;
    assert_eq!(env.revoke("run-revoke").await.status(), 204);
    assert_eq!(
        env.revoke("run-revoke").await.status(),
        204,
        "second revoke"
    );
    assert_eq!(
        env.revoke("run-never-issued").await.status(),
        204,
        "unknown run"
    );

    let mut admin = env.admin().await;
    assert_eq!(count(&mut admin, COUNT_REVOKED, &["run-revoke"]).await, 1);
    admin.close().await.expect("close failed");

    let resp = env.proxy("/v1/messages", Some(&token)).await;
    assert_rejected(&env, resp, Some(&token), "revoked token").await;
    assert_eq!(env.seen().len(), 0, "upstream saw a revoked-token request");
    assert_eq!(
        env.audit().await,
        vec![(None, "rejected_token".to_string())]
    );
    env.finish().await;
}

#[tokio::test]
async fn proxy_rejects_missing_malformed_and_unknown_tokens() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let unknown = unknown_token();
    let malformed = "not-a-run-token";
    let cases: [(Option<&str>, &str); 3] = [
        (None, "missing token"),
        (Some(malformed), "malformed token"),
        (Some(unknown.as_str()), "unknown token"),
    ];
    for (token, what) in cases {
        let resp = env.proxy("/v1/messages", token).await;
        assert_rejected(&env, resp, token, what).await;
    }
    assert_eq!(env.seen().len(), 0, "upstream saw a rejected request");
    let audit = env.audit().await;
    assert_eq!(audit.len(), 3, "one audit record per request");
    assert!(
        audit
            .iter()
            .all(|(s, o)| s.is_none() && o == "rejected_token")
    );
    env.finish().await;
}

#[tokio::test]
async fn proxy_rejects_expired_and_revoked_tokens() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let expired = unknown_token();
    let revoked = unknown_token();
    env.fixture(&expired, "run-expired", -60, false, 10, 0)
        .await;
    env.fixture(&revoked, "run-revoked", 3600, true, 10, 0)
        .await;
    for (token, what) in [(&expired, "expired token"), (&revoked, "revoked token")] {
        let resp = env.proxy("/v1/messages", Some(token)).await;
        assert_rejected(&env, resp, Some(token), what).await;
    }
    assert_eq!(env.seen().len(), 0, "upstream saw a rejected request");
    let audit = env.audit().await;
    assert_eq!(audit.len(), 2);
    assert!(
        audit
            .iter()
            .all(|(s, o)| s.is_none() && o == "rejected_token")
    );
    env.finish().await;
}

#[tokio::test]
async fn proxy_rejects_over_limit_tokens() {
    let env = Env::start(CredentialKind::ApiKey, 2).await;
    let (token, _) = env.issue("run-limit").await;
    for n in 1..=2 {
        let resp = env.proxy("/v1/messages", Some(&token)).await;
        assert_eq!(resp.status(), 200, "request {n} is within the limit");
    }
    let resp = env.proxy("/v1/messages", Some(&token)).await;
    assert_rejected(&env, resp, Some(&token), "over-limit token").await;
    assert_eq!(env.seen().len(), 2, "upstream saw the over-limit request");
    let outcomes: Vec<String> = env.audit().await.into_iter().map(|(_, o)| o).collect();
    assert_eq!(outcomes, ["forwarded", "forwarded", "rejected_limit"]);
    assert_eq!(env.audit_runs().await, ["run-limit"; 3], "audit run ids");
    env.finish().await;
}

#[tokio::test]
async fn proxy_swaps_in_the_credential_and_passes_the_response_through() {
    for kind in BOTH {
        let env = Env::start(kind, 100).await;
        let (token, _) = env.issue("run-proxy").await;
        let resp = env
            .client
            .post(format!("{}/v1/messages?beta=true", env.broker))
            .header("content-type", "application/json")
            .header("anthropic-version", "2023-06-01")
            .header("authorization", "Bearer sandbox-supplied")
            .header("x-api-key", &token)
            .body(REQUEST_BODY)
            .send()
            .await
            .expect("proxy request");

        // Response: unchanged, no credential data.
        assert_eq!(resp.status(), 200, "{kind:?}: status");
        assert_eq!(
            resp.headers()["content-type"],
            "application/json",
            "{kind:?}: content-type"
        );
        assert_eq!(
            resp.headers()["x-upstream-marker"],
            "m1",
            "{kind:?}: header"
        );
        let headers = format!("{:?}", resp.headers());
        let body = resp.text().await.expect("body");
        assert_eq!(body, UPSTREAM_BODY, "{kind:?}: body");
        for secret in [env.credential.as_str(), token.as_str()] {
            assert!(!headers.contains(secret), "{kind:?}: secret in headers");
            assert!(!body.contains(secret), "{kind:?}: secret in body");
        }

        // Upstream: real credential in the right header, never the run token.
        let seen = env.seen();
        assert_eq!(seen.len(), 1, "{kind:?}: upstream request count");
        let seen = &seen[0];
        assert_eq!(seen.method, "POST");
        assert_eq!(seen.path_and_query, "/v1/messages?beta=true");
        assert_eq!(seen.body, REQUEST_BODY.as_bytes(), "{kind:?}: request body");
        assert_eq!(seen.header("anthropic-version"), Some("2023-06-01"));
        match kind {
            CredentialKind::ApiKey => {
                assert_eq!(seen.header("x-api-key"), Some(env.credential.as_str()));
            }
            CredentialKind::SubscriptionToken => {
                assert_eq!(seen.header("x-api-key"), None, "x-api-key must be removed");
                assert_eq!(
                    seen.header("authorization"),
                    Some(format!("Bearer {}", env.credential).as_str())
                );
            }
        }
        for (name, value) in &seen.headers {
            assert!(!value.contains(&token), "{kind:?}: run token in {name}");
            assert!(
                !value.contains("sandbox-supplied"),
                "{kind:?}: sandbox authorization in {name}"
            );
        }
        assert_eq!(
            env.audit().await,
            vec![(Some(200), "forwarded".to_string())]
        );
        env.finish().await;
    }
}

#[tokio::test]
async fn proxy_streams_the_response_through() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, _) = env.issue("run-stream").await;
    let mut resp = env.proxy("/v1/stream", Some(&token)).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()["content-type"], "text/event-stream");

    // The first part arrives while the upstream still holds the second one back.
    let first = tokio::time::timeout(Duration::from_secs(5), resp.chunk())
        .await
        .expect("first part not streamed")
        .expect("chunk")
        .expect("stream ended early");
    assert_eq!(first, STREAM_PART_1.as_bytes());

    env.upstream.release.notify_one();
    let mut rest = Vec::new();
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(5), resp.chunk())
        .await
        .expect("stream stalled")
        .expect("chunk")
    {
        rest.extend_from_slice(&chunk);
    }
    assert_eq!(rest, STREAM_PART_2.as_bytes());
    env.finish().await;
}

#[tokio::test]
async fn upstream_error_is_passed_through_and_recorded() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, _) = env.issue("run-fail").await;
    let resp = env.proxy("/v1/fail", Some(&token)).await;
    assert_eq!(resp.status(), 503, "upstream status is passed through");
    assert_eq!(
        resp.text().await.expect("body"),
        r#"{"error":"overloaded"}"#
    );
    assert_eq!(
        env.audit().await,
        vec![(Some(503), "upstream_error".to_string())]
    );
    env.finish().await;
}

#[tokio::test]
async fn one_audit_record_per_request() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, _) = env.issue("run-audit").await;
    assert_eq!(env.proxy("/v1/messages", Some(&token)).await.status(), 200);
    assert_eq!(env.proxy("/v1/messages", Some(&token)).await.status(), 200);
    assert_eq!(env.proxy("/v1/messages", None).await.status(), 401);
    let runs = env.audit_runs().await;
    assert_eq!(runs[..2], ["run-audit", "run-audit"], "audit run ids");
    assert_eq!(
        env.audit().await,
        vec![
            (Some(200), "forwarded".to_string()),
            (Some(200), "forwarded".to_string()),
            (None, "rejected_token".to_string()),
        ]
    );
    env.finish().await;
}
