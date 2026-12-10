//! Contract tests for `POST /v1/runs/{id}/stop` (T059; US2, FR-004, FR-005, FR-006).
//!
//! Source: api/v1/main.tsp (`Runs.stop`) and the generated api/v1/openapi.yaml,
//! specs/001-tracer-bullet/data-model.md ("Run", state transitions), spec.md US2 and edge case
//! "stops a run twice", contracts/internal-contracts.md §1 (signal `stop`, no payload).
//!
//! Test-first (T059): the route does not exist until T064. These tests fail until then.
//!
//! Setup per test: a throwaway database (env `CONTROL_API_TEST_DATABASE_URL`, superuser URL),
//! the migrations from `migrations/`, the app in process on 127.0.0.1:0 with a pool that
//! connects as `control_api_runtime`, and a fake workflow starter that records each stop.
//!
//! Behaviour the tests fix:
//! - running run: the `stop` signal goes to its workflow once; the run ends `stopped` with
//!   `endedAt`; the output so far stays; no chunk is accepted afterwards (FR-005);
//! - final run (`completed`, `failed`, `stopped`): nothing changes, no signal, `200` with the
//!   current run (data-model.md);
//! - a second stop: no effect, `200` with the current run (idempotent);
//! - a workflow that no longer runs: the run still ends `stopped`;
//! - the signal fails: the run stays `running`, the response is a `500` Problem, so the client
//!   can try again;
//! - the signal reaches the workflow, but storing `stopped` fails: a `500` Problem whose detail
//!   says the stop was sent (T194), not "try again";
//! - unknown run, run of another owner, id that is not a UUID: `404`, no signal.
//!
//! SQL rule (constitution VIII): all SQL lives in `tests/**/sql/*.sql`. `run_sql` is the single
//! place that loads SQL text.

use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock};

use control_api::{
    ControlApiConfig, RunWorkflowInput, StartFuture, StopFuture, Stopped, WorkflowStarter,
};
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgRow};
use sqlx::{Connection, PgConnection, Row};
use tokio::net::TcpListener;
use tokio::sync::Mutex as AsyncMutex;

/// Serves one router on 127.0.0.1 with a free port. Returns the address.
async fn serve_router(router: axum::Router) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve");
    });
    addr
}

const CREATE_DATABASE: &str = include_str!("../integration/sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("../integration/sql/drop_database.sql");
const INSERT_CHUNK: &str = include_str!("../integration/sql/insert_chunk.sql");
const INSERT_RUN_FIXTURE: &str = include_str!("sql/insert_run_fixture.sql");
const RUN_ROW: &str = include_str!("sql/run_row.sql");
const BLOCK_STOPPED_STATE: &str = include_str!("sql/block_stopped_state.sql");

/// The published public contract, emitted from `api/v1/main.tsp`.
const OPENAPI: &str = include_str!("../../api/v1/openapi.yaml");

const OWNER: &str = "owner-a";
const OTHER_OWNER: &str = "owner-b";
const INGEST_TOKEN: &str = "ingest-test-token";
const STOP_PATH: &str = "/v1/runs/{id}/stop";

static SETUP_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());
static ADMIN_OPTIONS: OnceLock<PgConnectOptions> = OnceLock::new();

fn admin_options() -> PgConnectOptions {
    ADMIN_OPTIONS
        .get_or_init(|| {
            let url = std::env::var("CONTROL_API_TEST_DATABASE_URL").expect(
                "CONTROL_API_TEST_DATABASE_URL is not set. Set it to a superuser URL of a \
                 PostgreSQL 16 server, e.g. postgres://user:pass@host:port/postgres",
            );
            PgConnectOptions::from_str(&url).expect("CONTROL_API_TEST_DATABASE_URL is not valid")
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

struct TestDb {
    name: String,
    options: PgConnectOptions,
}

impl TestDb {
    /// Creates the database and applies the migrations as the admin user.
    async fn create() -> Self {
        let name = format!("control_api_test_{}", uuid::Uuid::now_v7().simple());
        let admin = admin_options();
        let _guard = SETUP_LOCK.lock().await;
        let mut conn = PgConnection::connect_with(&admin)
            .await
            .expect("cannot connect as admin");
        let create = CREATE_DATABASE.replace("{db}", &name);
        // The name is hex made above; static str is required by `run_sql`, so leak it.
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

    /// Pool for the app: every connection runs as `control_api_runtime`.
    async fn runtime_pool(&self) -> sqlx::PgPool {
        PgPoolOptions::new()
            .max_connections(5)
            .connect_with(
                self.options
                    .clone()
                    .options([("role", "control_api_runtime")]),
            )
            .await
            .expect("cannot connect as control_api_runtime")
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

/// How the fake answers a stop.
#[derive(Clone, Copy)]
enum StopAnswer {
    Signaled,
    NotRunning,
    Fail,
    /// The signal reaches the workflow; then the store rejects the state `stopped` (T194).
    SignaledThenStoreFails,
}

/// Records each stop signal. Starts are not part of these tests.
struct FakeStarter {
    stops: Mutex<Vec<String>>,
    answer: StopAnswer,
    /// Admin login of the test database: [`StopAnswer::SignaledThenStoreFails`] breaks the store.
    admin: PgConnectOptions,
}

impl FakeStarter {
    fn new(answer: StopAnswer, admin: PgConnectOptions) -> Self {
        Self {
            stops: Mutex::new(Vec::new()),
            answer,
            admin,
        }
    }
}

impl WorkflowStarter for FakeStarter {
    fn start_run(&self, input: RunWorkflowInput) -> StartFuture<'_> {
        panic!("the stop endpoint must not start a workflow: {input:?}");
    }

    fn stop_run(&self, run_id: String) -> StopFuture<'_> {
        self.stops.lock().expect("lock").push(run_id);
        let answer = self.answer;
        let admin = self.admin.clone();
        Box::pin(async move {
            match answer {
                StopAnswer::Signaled => Ok(Stopped::Signaled),
                StopAnswer::NotRunning => Ok(Stopped::NotRunning),
                StopAnswer::Fail => Err("temporal frontend unavailable".to_owned()),
                StopAnswer::SignaledThenStoreFails => {
                    let mut conn = PgConnection::connect_with(&admin)
                        .await
                        .expect("cannot connect as admin");
                    run_sql(&mut conn, BLOCK_STOPPED_STATE, &[])
                        .await
                        .expect("block the stopped state");
                    conn.close().await.expect("close failed");
                    Ok(Stopped::Signaled)
                }
            }
        })
    }
    fn describe_run(&self, run_id: String) -> control_api::DescribeFuture<'_> {
        panic!("the stop tests describe no workflow: {run_id}");
    }
}

struct Env {
    db: TestDb,
    base: String,
    /// The ingest API has its own port (T190).
    ingest_base: String,
    client: reqwest::Client,
    starter: Arc<FakeStarter>,
}

impl Env {
    async fn start() -> Self {
        Self::start_with(StopAnswer::Signaled).await
    }

    async fn start_with(answer: StopAnswer) -> Self {
        let db = TestDb::create().await;
        let starter = Arc::new(FakeStarter::new(answer, db.options.clone()));
        let config = ControlApiConfig {
            owner_id: OWNER.to_string(),
            max_prompt_chars: 100,
            max_running_runs: 10,
            max_page_size: 50,
            ingest_token: INGEST_TOKEN.to_string(),
            cors_allowed_origins: vec![],
        };
        let routers = control_api::routers(config, db.runtime_pool().await, starter.clone());
        let addr = serve_router(routers.public).await;
        let ingest_addr = serve_router(routers.ingest).await;
        Self {
            db,
            base: format!("http://{addr}"),
            ingest_base: format!("http://{ingest_addr}"),
            client: reqwest::Client::new(),
            starter,
        }
    }

    async fn finish(self) {
        self.db.drop_database().await;
    }

    fn stops(&self) -> Vec<String> {
        self.starter.stops.lock().expect("lock").clone()
    }

    /// Inserts a run as admin. `failure_reason` empty → NULL. Final states get `ended_at`.
    async fn fixture_run(
        &self,
        owner: &str,
        state: &str,
        failure_reason: &str,
        chunks: &[&str],
    ) -> String {
        let id = uuid::Uuid::now_v7().to_string();
        let mut admin = PgConnection::connect_with(&self.db.options)
            .await
            .expect("cannot connect");
        let last_seq = chunks.len().to_string();
        run_sql(
            &mut admin,
            INSERT_RUN_FIXTURE,
            &[&id, owner, "a prompt", state, failure_reason, &last_seq],
        )
        .await
        .expect("insert run fixture");
        for (i, text) in chunks.iter().enumerate() {
            let seq = (i + 1).to_string();
            run_sql(&mut admin, INSERT_CHUNK, &[&id, owner, &seq, text])
                .await
                .expect("insert chunk fixture");
        }
        id
    }

    /// The stored state of a run, read as admin (sees every owner).
    async fn stored_state(&self, id: &str) -> String {
        let mut admin = PgConnection::connect_with(&self.db.options)
            .await
            .expect("cannot connect");
        let rows = run_sql(&mut admin, RUN_ROW, &[id])
            .await
            .expect("read run row");
        rows[0].get::<String, _>("state")
    }

    async fn stop(&self, id: &str) -> reqwest::Response {
        self.client
            .post(format!("{}/v1/runs/{id}/stop", self.base))
            .send()
            .await
            .expect("stop request")
    }

    async fn get_json(&self, path: &str) -> serde_json::Value {
        let resp = self
            .client
            .get(format!("{}{path}", self.base))
            .send()
            .await
            .expect("get request");
        assert_eq!(resp.status(), 200, "GET {path}");
        resp.json().await.expect("JSON body")
    }

    /// Ingest API call (internal.md). Returns the status.
    async fn ingest_chunk(&self, id: &str, seq: i64, text: &str) -> u16 {
        self.client
            .post(format!("{}/internal/v1/runs/{id}/chunks", self.ingest_base))
            .bearer_auth(INGEST_TOKEN)
            .header("X-Owner-Id", OWNER)
            .json(&serde_json::json!({"items": [{"seq": seq, "text": text}]}))
            .send()
            .await
            .expect("ingest request")
            .status()
            .as_u16()
    }
}

// ---------- OpenAPI checks ----------

fn spec() -> serde_json::Value {
    serde_yaml::from_str(OPENAPI).expect("openapi.yaml parses")
}

/// Checks status, content type, and body schema (with `format` checks) against the spec.
/// Returns the body as JSON.
async fn assert_response_matches_spec(resp: reqwest::Response, expected: u16) -> serde_json::Value {
    assert_eq!(resp.status(), expected, "POST {STOP_PATH} status");
    let content_type = resp
        .headers()
        .get("content-type")
        .map(|v| v.to_str().expect("content-type text").to_owned())
        .expect("content-type header");
    let body = resp.text().await.expect("body");
    let spec = spec();
    let declared = &spec["paths"][STOP_PATH]["post"]["responses"][expected.to_string()];
    assert!(
        declared.is_object(),
        "POST {STOP_PATH} {expected} is not in openapi.yaml"
    );
    let media = content_type.split(';').next().expect("media type").trim();
    let schema = declared["content"][media]["schema"]["$ref"]
        .as_str()
        .unwrap_or_else(|| panic!("content type {media} is not declared for {expected}"));
    let doc = serde_json::json!({ "$ref": schema, "components": spec["components"] });
    let validator = jsonschema::options()
        .should_validate_formats(true)
        .build(&doc)
        .expect("schema compiles");
    let json: serde_json::Value = serde_json::from_str(&body).expect("body is JSON");
    if let Err(e) = validator.validate(&json) {
        panic!("POST {STOP_PATH} {expected} body breaks {schema}: {e}\nbody: {body}");
    }
    json
}

/// A Problem (RFC 9457) body with the given status and a readable `detail`, checked against
/// the declared answer in openapi.yaml (T126).
async fn assert_problem_body(resp: reqwest::Response, status: u16) {
    let json = assert_response_matches_spec(resp, status).await;
    assert_eq!(json["status"], status, "problem status field");
    let detail = json["detail"].as_str().unwrap_or_default();
    assert!(!detail.trim().is_empty(), "problem needs a readable detail");
}

// ---------- running → stopped ----------

#[tokio::test]
async fn stop_of_a_running_run_signals_the_workflow_and_ends_stopped() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &["Hel", "lo"]).await;

    let run = assert_response_matches_spec(env.stop(&id).await, 200).await;
    assert_eq!(run["id"], id.as_str());
    assert_eq!(run["state"], "stopped");
    assert!(run["endedAt"].is_string(), "a stopped run has endedAt");
    assert!(
        run.get("failureReason").is_none(),
        "only a failed run has a failureReason"
    );
    assert_eq!(env.stops(), vec![id.clone()], "one stop signal to the run");

    // The state is stored: a later read sees it.
    let read = env.get_json(&format!("/v1/runs/{id}")).await;
    assert_eq!(read["state"], "stopped");
    assert_eq!(read["endedAt"], run["endedAt"]);

    // The output so far stays (FR-005).
    let page = env.get_json(&format!("/v1/runs/{id}/output")).await;
    let texts: Vec<&str> = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|c| c["text"].as_str().expect("text"))
        .collect();
    assert_eq!(texts, ["Hel", "lo"], "output before the stop stays");

    // No chunk is accepted after the stop (FR-005, data-model.md OutputChunk).
    assert_eq!(env.ingest_chunk(&id, 3, "late").await, 409);
    let page = env.get_json(&format!("/v1/runs/{id}/output")).await;
    assert_eq!(page["items"].as_array().expect("items").len(), 2);
    env.finish().await;
}

#[tokio::test]
async fn stop_of_a_run_whose_workflow_no_longer_runs_still_ends_stopped() {
    let env = Env::start_with(StopAnswer::NotRunning).await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;

    let run = assert_response_matches_spec(env.stop(&id).await, 200).await;
    assert_eq!(run["state"], "stopped");
    assert_eq!(env.stored_state(&id).await, "stopped");
    env.finish().await;
}

#[tokio::test]
async fn stop_whose_signal_fails_keeps_the_run_running() {
    let env = Env::start_with(StopAnswer::Fail).await;
    let id = env.fixture_run(OWNER, "running", "", &["a"]).await;

    assert_problem_body(env.stop(&id).await, 500).await;
    assert_eq!(
        env.stored_state(&id).await,
        "running",
        "a stop that did not reach the workflow changes nothing"
    );
    // The client can try again.
    assert_problem_body(env.stop(&id).await, 500).await;
    assert_eq!(env.stops().len(), 2);
    env.finish().await;
}

#[tokio::test]
async fn stop_sent_whose_state_store_fails_says_the_stop_was_sent() {
    let env = Env::start_with(StopAnswer::SignaledThenStoreFails).await;
    let id = env.fixture_run(OWNER, "running", "", &["a"]).await;

    let resp = env.stop(&id).await;
    let json = assert_response_matches_spec(resp, 500).await;
    assert_eq!(json["status"], 500, "problem status field");
    let detail = json["detail"].as_str().unwrap_or_default();
    assert_eq!(
        detail, "The stop was sent. The state may not show yet.",
        "the workflow got the signal: the run ends stopped, so no \"try again\""
    );
    assert_eq!(env.stops(), vec![id.clone()], "one signal");
    assert_eq!(env.stored_state(&id).await, "running", "the store failed");

    // The contract states both 500 cases of the stop.
    let description = spec()["paths"][STOP_PATH]["post"]["description"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    for case in ["stays running", "stop was sent"] {
        assert!(description.contains(case), "{case}: {description}");
    }
    env.finish().await;
}

// ---------- final run unchanged ----------

#[tokio::test]
async fn stop_of_a_final_run_changes_nothing_and_returns_it() {
    let env = Env::start().await;
    for (state, reason) in [
        ("completed", ""),
        ("failed", "renew the credential"),
        ("stopped", ""),
    ] {
        let id = env.fixture_run(OWNER, state, reason, &["x"]).await;
        let before = env.get_json(&format!("/v1/runs/{id}")).await;

        let run = assert_response_matches_spec(env.stop(&id).await, 200).await;
        assert_eq!(run, before, "stop of a {state} run returns it unchanged");
        assert_eq!(env.stored_state(&id).await, state);
        if state == "failed" {
            assert_eq!(run["failureReason"], reason);
        }
    }
    assert!(env.stops().is_empty(), "a final run gets no stop signal");
    env.finish().await;
}

// ---------- idempotent ----------

#[tokio::test]
async fn a_second_stop_has_no_effect_and_returns_the_current_run() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;

    let first = assert_response_matches_spec(env.stop(&id).await, 200).await;
    let second = assert_response_matches_spec(env.stop(&id).await, 200).await;
    assert_eq!(second["state"], "stopped");
    assert_eq!(second, first, "the second stop changes nothing");
    assert_eq!(env.stops().len(), 1, "only the first stop signals");
    env.finish().await;
}

// ---------- 404 ----------

#[tokio::test]
async fn stop_of_an_unknown_or_foreign_run_gives_404_and_sends_no_signal() {
    let env = Env::start().await;
    let foreign = env.fixture_run(OTHER_OWNER, "running", "", &[]).await;
    let unknown = uuid::Uuid::now_v7().to_string();
    for id in [unknown.as_str(), foreign.as_str(), "not-a-uuid"] {
        let problem = assert_response_matches_spec(env.stop(id).await, 404).await;
        assert_eq!(problem["status"], 404);
    }
    assert!(
        env.stops().is_empty(),
        "no signal for a run the owner cannot see"
    );
    assert_eq!(
        env.stored_state(&foreign).await,
        "running",
        "a run of another owner is not stopped"
    );
    env.finish().await;
}
