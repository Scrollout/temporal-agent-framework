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
//! URL), the migrations from `migrations/`, the two broker listeners (token API and model proxy,
//! T188) in process, each on 127.0.0.1:0, with a pool that connects as `credential_broker_runtime`, and a fake upstream on 127.0.0.1:0 that records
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
//! - rejected run tokens (missing, unknown, expired, revoked, over the limit) return `403` with
//!   type `permission_error` and a fixed message (T202), and never reach the upstream; an
//!   upstream `401` passes through unchanged, so the runner can tell the two apart;
//! - an upstream response with status >= 500 is passed through and recorded as `upstream_error`
//!   with its status; any other upstream response is recorded as `forwarded`;
//! - a client request body that breaks is answered `400` and recorded as `client_error` (NULL
//!   status);
//! - an accepted request is recorded before the upstream call (T176, constitution I): the record
//!   starts as `pending` and gets its final outcome when the result is known. If that first
//!   insert fails, the broker answers `503` with a fixed body and never calls the upstream.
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
const COUNT_TOKENS_OF_RUN: &str = include_str!("sql/count_tokens_of_run.sql");
const FAIL_AUDIT_INSERT: &str = include_str!("sql/fail_audit_insert.sql");
const REVOKE_AUDIT_COMPLETE: &str = include_str!("sql/revoke_audit_complete.sql");
const TOKEN_REQUEST_COUNT: &str = include_str!("sql/token_request_count.sql");

const UPSTREAM_BODY: &str = r#"{"id":"msg_fixed","content":"hello"}"#;
const STREAM_PART_1: &str = "data: one\n\n";
const STREAM_PART_2: &str = "data: two\n\n";
const UPSTREAM_UNAUTHORIZED_BODY: &str =
    r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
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
        "/v1/unauthorized" => Response::builder()
            .status(StatusCode::UNAUTHORIZED)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(UPSTREAM_UNAUTHORIZED_BODY))
            .expect("response"),
        "/v1/fail" => Response::builder()
            .status(StatusCode::SERVICE_UNAVAILABLE)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"error":"overloaded"}"#))
            .expect("response"),
        "/v1/break" => {
            // First part, then a body error: the server aborts the connection. The pause lets
            // the headers and the first part leave before the error.
            let (tx, rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(4);
            tokio::spawn(async move {
                let _ = tx.send(Ok(Bytes::from(STREAM_PART_1))).await;
                tokio::time::sleep(Duration::from_millis(200)).await;
                let _ = tx
                    .send(Err(std::io::Error::other("upstream aborted")))
                    .await;
            });
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "text/event-stream")
                .body(Body::from_stream(ReceiverStream::new(rx)))
                .expect("response")
        }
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
    /// Model proxy listener (the only one sandboxes may reach).
    broker: String,
    /// Token API listener (agent-runtime only, T188).
    tokens: String,
    upstream: UpstreamState,
    client: reqwest::Client,
    credential: String,
    /// Clone of the broker pool, to close it in a test.
    pool: PgPool,
}

impl Env {
    async fn start(kind: CredentialKind, request_limit: u32) -> Self {
        Self::start_with(kind, request_limit, |_| {}).await
    }

    /// Like `start`; `tweak` changes the broker config before the broker starts.
    async fn start_with(
        kind: CredentialKind,
        request_limit: u32,
        tweak: impl FnOnce(&mut BrokerConfig),
    ) -> Self {
        Self::start_metered(
            kind,
            request_limit,
            tweak,
            telemetry::meter("credential-broker"),
        )
        .await
    }

    /// Like `start_with`; the proxy metrics go to `meter`.
    async fn start_metered(
        kind: CredentialKind,
        request_limit: u32,
        tweak: impl FnOnce(&mut BrokerConfig),
        meter: telemetry::RedactingMeter,
    ) -> Self {
        let db = TestDb::create().await;
        let upstream = UpstreamState::default();
        let upstream_url = serve(
            Router::new()
                .fallback(upstream_handler)
                .with_state(upstream.clone()),
        )
        .await;
        let credential = canary(kind);
        let mut config = BrokerConfig {
            upstream_base_url: upstream_url,
            credential: credential.clone(),
            credential_kind: kind,
            token_ttl: Duration::from_secs(3600),
            request_limit,
        };
        tweak(&mut config);
        let pool = db.runtime_pool().await;
        let apps = credential_broker::app_with_meter(config, pool.clone(), meter);
        let broker = serve(apps.proxy).await;
        let tokens = serve(apps.token_api).await;
        Self {
            db,
            broker,
            tokens,
            upstream,
            client: reqwest::Client::new(),
            credential,
            pool,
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
            .post(format!("{}/internal/v1/run-tokens", self.tokens))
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
            .delete(format!("{}/internal/v1/run-tokens/{run_id}", self.tokens))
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

/// Fixed body of a run-token rejection (contract §3, T202). The runner matches the message.
const RUN_TOKEN_REJECTED_BODY: &str = r#"{"type":"error","error":{"type":"permission_error","message":"Run token rejected: the run reached its request limit, or its token expired or was revoked"}}"#;

/// `403` with the fixed body; no credential data and no token in body or headers.
async fn assert_rejected(env: &Env, resp: reqwest::Response, token: Option<&str>, what: &str) {
    assert_eq!(resp.status(), 403, "{what}: status");
    let headers = format!("{:?}", resp.headers());
    let body = resp.text().await.expect("body");
    assert_eq!(body, RUN_TOKEN_REJECTED_BODY, "{what}: body");
    for secret in [Some(env.credential.as_str()), token].into_iter().flatten() {
        assert!(!body.contains(secret), "{what}: secret in body");
        assert!(!headers.contains(secret), "{what}: secret in headers");
    }
    assert!(!body.contains("sk-ant-"), "{what}: credential-like text");
}

/// A localhost port with no listener: bind, read the port, drop the listener.
fn closed_port_url() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    drop(listener);
    format!("http://127.0.0.1:{port}")
}

const BAD_GATEWAY_BODY: &str =
    r#"{"type":"error","error":{"type":"api_error","message":"Upstream unavailable"}}"#;
const UNAVAILABLE_BODY: &str =
    r#"{"type":"error","error":{"type":"api_error","message":"Token check unavailable"}}"#;
const AUDIT_UNAVAILABLE_BODY: &str =
    r#"{"type":"error","error":{"type":"api_error","message":"Audit unavailable"}}"#;

/// Status and fixed body; no secret in headers or body.
async fn assert_fixed_failure(
    env: &Env,
    resp: reqwest::Response,
    token: &str,
    status: u16,
    body: &str,
) {
    assert_eq!(resp.status(), status, "status");
    let headers = format!("{:?}", resp.headers());
    let text = resp.text().await.expect("body");
    assert_eq!(text, body, "fixed body");
    for secret in [env.credential.trim(), token] {
        assert!(!text.contains(secret), "secret in body");
        assert!(!headers.contains(secret), "secret in headers");
    }
}

#[derive(Clone, Default)]
struct LogBuf(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogBuf {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("lock").extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuf {
    type Writer = LogBuf;
    fn make_writer(&'a self) -> LogBuf {
        self.clone()
    }
}

static BROKER_LOG: OnceLock<LogBuf> = OnceLock::new();

/// Installs once a global subscriber with the production redacting layer into a buffer. Tests run
/// in parallel, so each test searches the buffer by its own run id.
fn broker_log() -> &'static LogBuf {
    BROKER_LOG.get_or_init(|| {
        use tracing_subscriber::layer::SubscriberExt;
        let buf = LogBuf::default();
        let subscriber =
            tracing_subscriber::registry().with(telemetry::redacting_layer(buf.clone()));
        tracing::subscriber::set_global_default(subscriber)
            .expect("global tracing subscriber already set");
        buf
    })
}

fn log_lines(run_id: &str) -> Vec<String> {
    let text = String::from_utf8_lossy(&broker_log().0.lock().expect("lock")).into_owned();
    text.lines()
        .filter(|l| l.contains(run_id))
        .map(String::from)
        .collect()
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

/// T188 (constitution I and IV): sandboxes reach only the model proxy listener. A call to the
/// token API there, with or without a valid run token, mints nothing and revokes nothing. The
/// token API listener does not serve the model proxy.
#[tokio::test]
async fn token_api_is_not_served_on_the_proxy_listener() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    assert_ne!(
        env.broker, env.tokens,
        "token API and model proxy share one listener"
    );
    let (victim, _) = env.issue("run-victim").await;

    for key in [None, Some(victim.as_str())] {
        let mut mint = env
            .client
            .post(format!("{}/internal/v1/run-tokens", env.broker))
            .header("content-type", "application/json")
            .body(r#"{"runId":"run-minted"}"#);
        let mut revoke = env
            .client
            .delete(format!("{}/internal/v1/run-tokens/run-victim", env.broker));
        if let Some(key) = key {
            mint = mint.header("x-api-key", key);
            revoke = revoke.header("x-api-key", key);
        }
        let resp = mint.send().await.expect("mint request");
        assert_ne!(
            resp.status(),
            201,
            "proxy listener issued a token (key: {})",
            key.is_some()
        );
        let body = resp.text().await.expect("mint body");
        assert!(!body.contains("rtk_"), "token in a proxy listener answer");
        let resp = revoke.send().await.expect("revoke request");
        assert_ne!(
            resp.status(),
            204,
            "proxy listener revoked a token (key: {})",
            key.is_some()
        );
    }

    let mut admin = env.admin().await;
    assert_eq!(
        count(&mut admin, COUNT_TOKENS_OF_RUN, &["run-minted"]).await,
        0,
        "a token was minted through the proxy listener"
    );
    assert_eq!(
        count(&mut admin, COUNT_REVOKED, &["run-victim"]).await,
        0,
        "the token of another run was revoked through the proxy listener"
    );
    admin.close().await.expect("close failed");
    let resp = env.proxy("/v1/messages", Some(&victim)).await;
    assert_eq!(resp.status(), 200, "the victim token stopped working");

    // The token API listener is not a model proxy: nothing reaches the upstream through it.
    let seen = env.seen().len();
    let resp = env
        .client
        .post(format!("{}/v1/messages", env.tokens))
        .header("content-type", "application/json")
        .header("x-api-key", &victim)
        .body(REQUEST_BODY)
        .send()
        .await
        .expect("proxy request on the token listener");
    assert_eq!(
        resp.status(),
        404,
        "token API listener served the model proxy"
    );
    assert_eq!(
        env.seen().len(),
        seen,
        "upstream reached through the token API listener"
    );
    env.finish().await;
}

/// The token API spec, emitted from `api/v1/main.tsp` (T096).
const OPENAPI: &str = include_str!("../../api/v1/openapi.yaml");

/// Checks one real response against the spec: the operation and status code are declared, the
/// content type matches, and the body validates against the declared schema (JSON Schema, with
/// `format` checks). An empty response needs a declared status without content.
fn assert_matches_spec(
    method: &str,
    path_template: &str,
    resp_status: u16,
    content_type: Option<&str>,
    body: &str,
) {
    let spec: serde_json::Value = serde_yaml::from_str(OPENAPI).expect("openapi.yaml parses");
    let declared = &spec["paths"][path_template][method]["responses"][resp_status.to_string()];
    assert!(
        declared.is_object(),
        "{method} {path_template} {resp_status} is not in openapi.yaml"
    );
    let Some(content) = declared["content"].as_object() else {
        assert!(body.is_empty(), "{resp_status} must have no body");
        return;
    };
    let content_type = content_type.expect("content-type header");
    let media = content_type.split(';').next().expect("media type").trim();
    let schema = content
        .get(media)
        .unwrap_or_else(|| panic!("content type {media} is not declared for {resp_status}"))["schema"]
        ["$ref"]
        .as_str()
        .expect("schema is a component reference");
    let doc = serde_json::json!({ "$ref": schema, "components": spec["components"] });
    let validator = jsonschema::options()
        .should_validate_formats(true)
        .build(&doc)
        .expect("schema compiles");
    let json: serde_json::Value = serde_json::from_str(body).expect("body is JSON");
    if let Err(e) = validator.validate(&json) {
        panic!("{method} {path_template} {resp_status} body breaks {schema}: {e}");
    }
}

async fn assert_response_matches_spec(
    resp: reqwest::Response,
    method: &str,
    path_template: &str,
    expected: u16,
) -> String {
    assert_eq!(resp.status(), expected, "{method} {path_template} status");
    let content_type = resp
        .headers()
        .get("content-type")
        .map(|v| v.to_str().expect("content-type text").to_owned());
    let body = resp.text().await.expect("body");
    assert_matches_spec(
        method,
        path_template,
        expected,
        content_type.as_deref(),
        &body,
    );
    body
}

#[tokio::test]
async fn token_api_responses_match_the_openapi_spec() {
    const ISSUE: &str = "/internal/v1/run-tokens";
    const REVOKE: &str = "/internal/v1/run-tokens/{runId}";
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let url = format!("{}{ISSUE}", env.tokens);
    let post = |body: String| {
        env.client
            .post(&url)
            .header("content-type", "application/json")
            .body(body)
            .send()
    };

    // 201: the real token body validates (pattern, minLength, date-time).
    let resp = post(r#"{"runId":"run-spec"}"#.to_string())
        .await
        .expect("issue");
    let body = assert_response_matches_spec(resp, "post", ISSUE, 201).await;
    assert!(body.contains("rtk_"));

    // 400: blank runId, over-long runId, missing field, body that is not JSON.
    for bad in [
        r#"{"runId":"  "}"#.to_string(),
        format!(r#"{{"runId":"{}"}}"#, "a".repeat(257)),
        "{}".to_string(),
        "not json".to_string(),
    ] {
        let resp = post(bad).await.expect("bad issue");
        assert_response_matches_spec(resp, "post", ISSUE, 400).await;
    }

    // 204 (also for an unknown run) and 400 on revoke.
    let revoke_url = |id: &str| format!("{}/internal/v1/run-tokens/{id}", env.tokens);
    for id in ["run-spec", "run-spec", "run-never-issued"] {
        let resp = env
            .client
            .delete(revoke_url(id))
            .send()
            .await
            .expect("revoke");
        assert_response_matches_spec(resp, "delete", REVOKE, 204).await;
    }
    for id in ["%20".to_string(), "a".repeat(257)] {
        let resp = env
            .client
            .delete(revoke_url(&id))
            .send()
            .await
            .expect("revoke");
        assert_response_matches_spec(resp, "delete", REVOKE, 400).await;
    }

    // 500: the database is gone. No token in the body.
    env.pool.close().await;
    let resp = post(r#"{"runId":"run-spec-500"}"#.to_string())
        .await
        .expect("issue");
    let body = assert_response_matches_spec(resp, "post", ISSUE, 500).await;
    assert!(!body.contains("rtk_"), "token in problem body");
    let resp = env
        .client
        .delete(revoke_url("run-spec"))
        .send()
        .await
        .expect("revoke");
    assert_response_matches_spec(resp, "delete", REVOKE, 500).await;

    // 409 needs a race on one run: check only that the spec declares it.
    let spec: serde_json::Value = serde_yaml::from_str(OPENAPI).expect("openapi.yaml parses");
    assert!(spec["paths"][ISSUE]["post"]["responses"]["409"].is_object());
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

/// T202: an upstream `401` (rejected credential) passes through unchanged and is recorded as
/// `forwarded`. It differs from a run-token rejection (`403`, fixed body).
#[tokio::test]
async fn upstream_unauthorized_is_passed_through_unchanged() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, _) = env.issue("run-upstream-401").await;
    let resp = env.proxy("/v1/unauthorized", Some(&token)).await;
    assert_eq!(resp.status(), 401, "upstream status is passed through");
    assert_eq!(resp.text().await.expect("body"), UPSTREAM_UNAUTHORIZED_BODY);
    assert_eq!(
        env.audit().await,
        vec![(Some(401), "forwarded".to_string())]
    );
    env.finish().await;
}

#[tokio::test]
async fn one_audit_record_per_request() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, _) = env.issue("run-audit").await;
    assert_eq!(env.proxy("/v1/messages", Some(&token)).await.status(), 200);
    assert_eq!(env.proxy("/v1/messages", Some(&token)).await.status(), 200);
    assert_eq!(env.proxy("/v1/messages", None).await.status(), 403);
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

#[tokio::test]
async fn unreachable_upstream_gives_502_and_is_recorded() {
    let env = Env::start_with(CredentialKind::ApiKey, 100, |c| {
        c.upstream_base_url = closed_port_url();
    })
    .await;
    let (token, _) = env.issue("run-unreachable").await;
    let resp = env.proxy("/v1/messages", Some(&token)).await;
    assert_fixed_failure(&env, resp, &token, 502, BAD_GATEWAY_BODY).await;
    assert_eq!(
        env.audit().await,
        vec![(None, "upstream_error".to_string())]
    );
    assert_eq!(env.audit_runs().await, ["run-unreachable"]);
    let mut admin = env.admin().await;
    assert_eq!(
        count(&mut admin, TOKEN_REQUEST_COUNT, &["run-unreachable"]).await,
        1,
        "token consumed once"
    );
    admin.close().await.expect("close failed");
    env.finish().await;
}

#[tokio::test]
async fn token_check_db_failure_gives_503_without_upstream_call() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, _) = env.issue("run-db-down").await;
    // Every query on the broker pool now fails with a database error.
    env.pool.close().await;
    let resp = env.proxy("/v1/messages", Some(&token)).await;
    assert_fixed_failure(&env, resp, &token, 503, UNAVAILABLE_BODY).await;
    assert_eq!(env.seen().len(), 0, "upstream was called");
    assert_eq!(env.audit().await, vec![], "audit rows");
    env.finish().await;
}

/// T176 (constitution I, FR-014): no credential use without an audit record. The record is
/// written before the upstream call; if that insert fails, the request stops with `503`.
#[tokio::test]
async fn audit_insert_failure_refuses_without_upstream_call() {
    let log = broker_log();
    for kind in BOTH {
        let env = Env::start(kind, 100).await;
        let (token, _) = env.issue("run-audit-fail").await;
        let mut admin = env.admin().await;
        run_sql(&mut admin, FAIL_AUDIT_INSERT, &[])
            .await
            .expect("audit failure fixture failed");
        admin.close().await.expect("close failed");

        let resp = env.proxy("/v1/messages", Some(&token)).await;
        assert_fixed_failure(&env, resp, &token, 503, AUDIT_UNAVAILABLE_BODY).await;
        assert_eq!(env.seen().len(), 0, "{kind:?}: upstream was called");
        assert_eq!(env.audit().await, vec![], "{kind:?}: audit rows");

        let lines = log_lines("run-audit-fail");
        assert!(
            lines
                .iter()
                .any(|l| l.contains("ERROR")
                    && l.contains("writing the credential use record failed")),
            "{kind:?}: error events: {lines:?}"
        );
        let all = String::from_utf8_lossy(&log.0.lock().expect("lock")).into_owned();
        for secret in [env.credential.as_str(), token.as_str()] {
            assert!(!all.contains(secret), "{kind:?}: secret in log");
        }
        env.finish().await;
    }
}

/// The record exists before the upstream call. If setting its final outcome fails after the
/// upstream answered, the response passes through and the record stays `pending`.
#[tokio::test]
async fn audit_completion_failure_keeps_the_pending_record() {
    let log = broker_log();
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, _) = env.issue("run-audit-complete-fail").await;
    let mut admin = env.admin().await;
    run_sql(&mut admin, REVOKE_AUDIT_COMPLETE, &[])
        .await
        .expect("revoke failed");
    admin.close().await.expect("close failed");

    let resp = env.proxy("/v1/messages", Some(&token)).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()["x-upstream-marker"], "m1");
    assert_eq!(resp.text().await.expect("body"), UPSTREAM_BODY);
    assert_eq!(env.seen().len(), 1);
    assert_eq!(env.audit().await, vec![(None, "pending".to_string())]);
    assert_eq!(env.audit_runs().await, ["run-audit-complete-fail"]);

    let lines = log_lines("run-audit-complete-fail");
    let failure: Vec<&String> = lines
        .iter()
        .filter(|l| {
            l.contains("ERROR") && l.contains("completing the credential use record failed")
        })
        .collect();
    assert_eq!(failure.len(), 1, "error events: {lines:?}");
    assert!(failure[0].contains("forwarded"), "outcome in event");
    let all = String::from_utf8_lossy(&log.0.lock().expect("lock")).into_owned();
    for secret in [env.credential.as_str(), token.as_str()] {
        assert!(!all.contains(secret), "secret in log");
    }
    env.finish().await;
}

#[tokio::test]
async fn invalid_credential_value_gives_502() {
    let env = Env::start_with(CredentialKind::ApiKey, 100, |c| {
        c.credential = format!("{}\nx-injected: 1", c.credential);
    })
    .await;
    let (token, _) = env.issue("run-bad-credential").await;
    let resp = env.proxy("/v1/messages", Some(&token)).await;
    assert_fixed_failure(&env, resp, &token, 502, BAD_GATEWAY_BODY).await;
    assert_eq!(env.seen().len(), 0, "upstream was called");
    assert_eq!(
        env.audit().await,
        vec![(None, "upstream_error".to_string())]
    );
    assert_eq!(env.audit_runs().await, ["run-bad-credential"]);
    env.finish().await;
}

#[tokio::test]
async fn upstream_stream_break_ends_response_with_error() {
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, _) = env.issue("run-break").await;
    let mut resp = env.proxy("/v1/break", Some(&token)).await;
    assert_eq!(resp.status(), 200);
    let first = tokio::time::timeout(Duration::from_secs(5), resp.chunk())
        .await
        .expect("first part not streamed")
        .expect("chunk")
        .expect("stream ended early");
    assert_eq!(first, STREAM_PART_1.as_bytes());
    // The break must show as a body error, not as a clean end.
    let next = tokio::time::timeout(Duration::from_secs(5), resp.chunk())
        .await
        .expect("client hangs after the upstream break");
    assert!(next.is_err(), "clean end after a broken upstream: {next:?}");
    assert_eq!(
        env.audit().await,
        vec![(Some(200), "forwarded".to_string())]
    );
    env.finish().await;
}

#[tokio::test]
async fn client_body_abort_is_recorded_as_client_error() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, _) = env.issue("run-client-abort").await;
    let addr = env.broker.trim_start_matches("http://").to_string();
    let mut stream = tokio::net::TcpStream::connect(&addr)
        .await
        .expect("connect");
    let head = format!(
        "POST /v1/messages HTTP/1.1\r\nhost: {addr}\r\nx-api-key: {token}\r\n\
         content-type: application/json\r\ntransfer-encoding: chunked\r\n\r\n\
         5\r\nhello\r\n"
    );
    stream.write_all(head.as_bytes()).await.expect("write");
    stream.flush().await.expect("flush");
    // Close without the terminating chunk.
    stream.shutdown().await.expect("shutdown");
    let mut reply = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut reply))
        .await
        .expect("broker hangs after a broken client body");
    drop(stream);

    // The final outcome is set after the broker saw the failure; wait briefly for it.
    let mut audit = env.audit().await;
    for _ in 0..50 {
        if audit.iter().any(|(_, outcome)| outcome != "pending") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        audit = env.audit().await;
    }
    assert_eq!(audit, vec![(None, "client_error".to_string())]);
    assert_eq!(env.audit_runs().await, ["run-client-abort"]);
    let mut admin = env.admin().await;
    assert_eq!(
        count(&mut admin, TOKEN_REQUEST_COUNT, &["run-client-abort"]).await,
        1,
        "token consumed once"
    );
    admin.close().await.expect("close failed");
    let text = String::from_utf8_lossy(&reply);
    assert!(!text.contains(&token) && !text.contains(&env.credential));
    // The upstream may have seen a partial request; its handler only returns after a complete
    // body, so it never records a complete one.
    assert_eq!(env.seen().len(), 0, "upstream got a complete request");
    env.finish().await;
}

/// In-memory metric pipeline: a meter for the broker and a way to read what it recorded.
struct Metrics {
    provider: opentelemetry_sdk::metrics::SdkMeterProvider,
    exporter: opentelemetry_sdk::metrics::InMemoryMetricExporter,
}

impl Metrics {
    fn new() -> Self {
        let exporter = opentelemetry_sdk::metrics::InMemoryMetricExporter::default();
        let provider = opentelemetry_sdk::metrics::SdkMeterProvider::builder()
            .with_reader(
                opentelemetry_sdk::metrics::PeriodicReader::builder(exporter.clone()).build(),
            )
            .build();
        Self { provider, exporter }
    }

    fn meter(&self) -> telemetry::RedactingMeter {
        telemetry::RedactingMeter::new(opentelemetry::metrics::MeterProvider::meter(
            &self.provider,
            "credential-broker",
        ))
    }

    /// Counter data points `(outcome, value)` of the metric `name`, sorted, and the attribute
    /// keys seen on every point.
    fn counter(&self, name: &str) -> Vec<(String, u64)> {
        use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
        self.provider.force_flush().expect("flush");
        let mut out = Vec::new();
        let finished = self.exporter.get_finished_metrics().expect("metrics");
        let Some(last) = finished.last() else {
            return out;
        };
        for sm in last.scope_metrics() {
            for m in sm.metrics().filter(|m| m.name() == name) {
                let AggregatedMetrics::U64(MetricData::Sum(sum)) = m.data() else {
                    panic!("{name} is not a u64 sum");
                };
                for dp in sum.data_points() {
                    let attrs: Vec<_> = dp.attributes().collect();
                    assert_eq!(attrs.len(), 1, "{name}: attributes are bounded: {attrs:?}");
                    assert_eq!(attrs[0].key.as_str(), "outcome");
                    out.push((attrs[0].value.to_string(), dp.value()));
                }
            }
        }
        out.sort();
        out
    }

    /// Counter data points `(attributes, value)` of the metric `name`, sorted. Attributes are
    /// `key=value` pairs sorted by key.
    fn counter_points(&self, name: &str) -> Vec<(Vec<String>, u64)> {
        use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
        self.provider.force_flush().expect("flush");
        let mut out = Vec::new();
        let finished = self.exporter.get_finished_metrics().expect("metrics");
        let Some(last) = finished.last() else {
            return out;
        };
        for sm in last.scope_metrics() {
            for m in sm.metrics().filter(|m| m.name() == name) {
                let AggregatedMetrics::U64(MetricData::Sum(sum)) = m.data() else {
                    panic!("{name} is not a u64 sum");
                };
                for dp in sum.data_points() {
                    let mut attrs: Vec<String> = dp
                        .attributes()
                        .map(|kv| format!("{}={}", kv.key.as_str(), kv.value))
                        .collect();
                    attrs.sort();
                    out.push((attrs, dp.value()));
                }
            }
        }
        out.sort();
        out
    }

    /// Histogram data points `(outcome, count, sum)` of the metric `name`, sorted.
    fn histogram(&self, name: &str) -> Vec<(String, u64, f64)> {
        use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
        self.provider.force_flush().expect("flush");
        let mut out = Vec::new();
        let finished = self.exporter.get_finished_metrics().expect("metrics");
        let Some(last) = finished.last() else {
            return out;
        };
        for sm in last.scope_metrics() {
            for m in sm.metrics().filter(|m| m.name() == name) {
                let AggregatedMetrics::F64(MetricData::Histogram(h)) = m.data() else {
                    panic!("{name} is not an f64 histogram");
                };
                for dp in h.data_points() {
                    let attrs: Vec<_> = dp.attributes().collect();
                    assert_eq!(attrs.len(), 1, "{name}: attributes are bounded: {attrs:?}");
                    assert_eq!(attrs[0].key.as_str(), "outcome");
                    out.push((attrs[0].value.to_string(), dp.count(), dp.sum()));
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}

/// T099 (FR-016, constitution VII): the proxy counts every request by its audit outcome and times
/// the upstream call. Attributes carry the outcome only: no run id, token or path.
#[tokio::test]
async fn proxy_emits_request_and_upstream_duration_metrics() {
    let metrics = Metrics::new();
    let env = Env::start_metered(CredentialKind::ApiKey, 2, |_| {}, metrics.meter()).await;
    let (token, _) = env.issue("run-metrics").await;
    assert_eq!(env.proxy("/v1/messages", Some(&token)).await.status(), 200);
    assert_eq!(env.proxy("/v1/fail", Some(&token)).await.status(), 503);
    assert_eq!(env.proxy("/v1/messages", Some(&token)).await.status(), 403); // over the limit
    assert_eq!(env.proxy("/v1/messages", None).await.status(), 403);
    assert_eq!(
        metrics.counter("credential_broker.requests"),
        vec![
            ("forwarded".to_string(), 1),
            ("rejected_limit".to_string(), 1),
            ("rejected_token".to_string(), 1),
            ("upstream_error".to_string(), 1),
        ]
    );
    // Only requests that reached the upstream are timed.
    let timed = metrics.histogram("credential_broker.upstream.duration");
    let shape: Vec<_> = timed.iter().map(|(o, c, _)| (o.as_str(), *c)).collect();
    assert_eq!(shape, [("forwarded", 1), ("upstream_error", 1)]);
    assert!(timed.iter().all(|(_, _, sum)| *sum >= 0.0));
    // No identifier leaks into the export.
    let dump = format!(
        "{:?}",
        metrics.exporter.get_finished_metrics().expect("metrics")
    );
    for secret in ["run-metrics", token.as_str(), env.credential.as_str()] {
        assert!(
            !dump.contains(secret),
            "metrics carry a run id, run token, or credential"
        );
    }
    env.finish().await;
}

#[tokio::test]
async fn unreachable_upstream_is_counted_as_upstream_error() {
    let metrics = Metrics::new();
    let env = Env::start_metered(
        CredentialKind::ApiKey,
        100,
        |c| c.upstream_base_url = closed_port_url(),
        metrics.meter(),
    )
    .await;
    let (token, _) = env.issue("run-metrics-502").await;
    assert_eq!(env.proxy("/v1/messages", Some(&token)).await.status(), 502);
    assert_eq!(
        metrics.counter("credential_broker.requests"),
        vec![("upstream_error".to_string(), 1)]
    );
    let timed = metrics.histogram("credential_broker.upstream.duration");
    assert_eq!(timed.len(), 1);
    assert_eq!((timed[0].0.as_str(), timed[0].1), ("upstream_error", 1));
    env.finish().await;
}

/// T111 (FR-016, constitution VII): a proxy request of a known run runs inside a span with the
/// run ID, also if the token is over its limit.
#[tokio::test]
async fn proxy_requests_run_inside_a_span_with_the_run_id() {
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::layer::SubscriberExt;

    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<String>>>);
    struct Visitor(Option<String>);
    impl tracing::field::Visit for Visitor {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "run_id" {
                self.0 = Some(format!("{value:?}"));
            }
        }
    }
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Capture {
        fn on_new_span(
            &self,
            attrs: &tracing::span::Attributes<'_>,
            _id: &tracing::Id,
            _ctx: tracing_subscriber::layer::Context<'_, S>,
        ) {
            let mut v = Visitor(None);
            attrs.record(&mut v);
            if let Some(run_id) = v.0 {
                self.0.lock().unwrap().push(run_id);
            }
        }
    }

    let capture = Capture::default();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::Registry::default().with(capture.clone()),
    );
    // Parallel tests may have cached "never" for a callsite: ask again.
    tracing_core::callsite::rebuild_interest_cache();
    let env = Env::start(CredentialKind::ApiKey, 1).await;
    let (token, _) = env.issue("run-span").await;
    assert_eq!(env.proxy("/v1/messages", Some(&token)).await.status(), 200);
    assert_eq!(env.proxy("/v1/messages", Some(&token)).await.status(), 403);
    assert_eq!(env.proxy("/v1/messages", None).await.status(), 403);

    let seen = capture.0.lock().unwrap().clone();
    let count = seen.iter().filter(|r| r.as_str() == "run-span").count();
    assert!(count >= 2, "a span per known-run request: {seen:?}");
    assert!(
        !seen.iter().any(|r| r == "unknown"),
        "no run span without a token: {seen:?}"
    );
    env.finish().await;
}

/// T204 (FR-016, constitution VII): the token API counts each issue and revoke by fixed
/// `operation` and `outcome` values. No run id, token or path in the attributes (ADR-0018).
#[tokio::test]
async fn token_api_emits_operation_metrics() {
    let metrics = Metrics::new();
    let env = Env::start_metered(CredentialKind::ApiKey, 100, |_| {}, metrics.meter()).await;
    let (token, _) = env.issue("run-token-metrics").await;
    let (second, _) = env.issue("run-token-metrics").await; // re-issue
    assert_eq!(env.revoke("run-token-metrics").await.status(), 204);
    assert_eq!(env.revoke("%20").await.status(), 400);
    let resp = env
        .client
        .post(format!("{}/internal/v1/run-tokens", env.tokens))
        .header("content-type", "application/json")
        .body(r#"{"runId":"  "}"#)
        .send()
        .await
        .expect("issue request");
    assert_eq!(resp.status(), 400);
    let points =
        |op: &str, outcome: &str| vec![format!("operation={op}"), format!("outcome={outcome}")];
    assert_eq!(
        metrics.counter_points("credential_broker.token_operations"),
        vec![
            (points("issue", "invalid"), 1),
            (points("issue", "ok"), 2),
            (points("revoke", "invalid"), 1),
            (points("revoke", "ok"), 1),
        ]
    );
    let dump = format!(
        "{:?}",
        metrics.exporter.get_finished_metrics().expect("metrics")
    );
    for secret in [
        "run-token-metrics",
        token.as_str(),
        second.as_str(),
        env.credential.as_str(),
    ] {
        assert!(
            !dump.contains(secret),
            "metrics carry a run id, run token, or credential"
        );
    }
    env.finish().await;
}

/// T204 (FR-016): issue and revoke run inside a span with the run id.
#[tokio::test]
async fn token_api_runs_inside_a_span_with_the_run_id() {
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::layer::SubscriberExt;

    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<String>>>);
    struct Visitor(Option<String>);
    impl tracing::field::Visit for Visitor {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "run_id" {
                self.0 = Some(format!("{value:?}"));
            }
        }
    }
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Capture {
        fn on_new_span(
            &self,
            attrs: &tracing::span::Attributes<'_>,
            _id: &tracing::Id,
            _ctx: tracing_subscriber::layer::Context<'_, S>,
        ) {
            let mut v = Visitor(None);
            attrs.record(&mut v);
            if let Some(run_id) = v.0 {
                self.0.lock().unwrap().push(run_id);
            }
        }
    }

    let capture = Capture::default();
    let _guard = tracing::subscriber::set_default(
        tracing_subscriber::Registry::default().with(capture.clone()),
    );
    tracing_core::callsite::rebuild_interest_cache();
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    env.issue("run-token-span").await;
    assert_eq!(env.revoke("run-token-span").await.status(), 204);

    let seen = capture.0.lock().unwrap().clone();
    let count = seen
        .iter()
        .filter(|r| r.as_str() == "run-token-span")
        .count();
    assert!(count >= 2, "a span per issue and revoke: {seen:?}");
    env.finish().await;
}

/// T204 (FR-016, constitution VII): a successful issue and revoke log their outcome at info,
/// with the run id and without the token.
#[tokio::test]
async fn token_api_logs_issue_and_revoke_at_info() {
    broker_log();
    let env = Env::start(CredentialKind::ApiKey, 100).await;
    let (token, _) = env.issue("run-token-log").await;
    assert_eq!(env.revoke("run-token-log").await.status(), 204);
    let lines = log_lines("run-token-log");
    for operation in ["issue", "revoke"] {
        assert!(
            lines.iter().any(|l| l.contains("INFO")
                && l.contains(&format!("operation=\"{operation}\""))
                && l.contains("outcome=\"ok\"")),
            "{operation}: info event: {lines:?}"
        );
    }
    assert!(
        lines.iter().all(|l| !l.contains(&token)),
        "token in the log: {lines:?}"
    );
    env.finish().await;
}
