//! Contract tests for the control-api public runs API.
//!
//! Source: api/v1/main.tsp and the generated api/v1/openapi.yaml (published contract),
//! api/v1/internal.md (ingest, used only to drive live events), specs/001-tracer-bullet/
//! data-model.md ("Run", "OutputChunk", row-level security), spec.md FR-002, FR-003, FR-007,
//! FR-007b, research.md R5 (SSE, live fan-out).
//!
//! Test-first (T044): the app was `todo!()` until T050–T053. These tests fail until
//! then.
//!
//! Setup per test: a throwaway database (env `CONTROL_API_TEST_DATABASE_URL`, superuser URL),
//! the migrations from `migrations/`, the app in process on 127.0.0.1:0 with a pool that
//! connects as `control_api_runtime`, and a fake workflow starter that records each start.
//!
//! Assumptions the implementation must meet (not fixed elsewhere):
//! - the prompt length is counted in Unicode scalar values (`ControlApiConfig::max_prompt_chars`);
//! - a run of another owner, an unknown id, and an id that is not a UUID all give `404` on
//!   `GET /v1/runs/{id}`; `GET /v1/runs/{id}/output` declares no `404`, so a run of another
//!   owner gives `200` with no items;
//! - a store failure gives the declared `500` Problem on every public operation (T134);
//! - an `afterSeq` that is not a whole number gives the declared `400` Problem (T137);
//! - SSE: a `chunk` event has `id: <seq>` and data `{seq, text}`; a `state` event has data
//!   `{state, failureReason?}`; the server closes the stream after the final `state` event;
//! - the ingest API takes `Authorization: Bearer <ingest_token>` and `X-Owner-Id`.
//!
//! SQL rule (constitution VIII): all SQL lives in `tests/contract/sql/*.sql` and the shared
//! files of the access tests. `run_sql` is the single place that loads SQL text.

use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use control_api::{
    ControlApiConfig, RunWorkflowInput, StartError, StartFuture, Started, StopFuture,
    WorkflowStarter,
};
use futures_util::StreamExt;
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
const END_RUN: &str = include_str!("sql/end_run.sql");
const COUNT_ALL_RUNS: &str = include_str!("sql/count_all_runs.sql");
const RUN_ROW: &str = include_str!("sql/run_row.sql");

/// The published public contract, emitted from `api/v1/main.tsp`.
const OPENAPI: &str = include_str!("../../api/v1/openapi.yaml");

const OWNER: &str = "owner-a";
const OTHER_OWNER: &str = "owner-b";
const INGEST_TOKEN: &str = "ingest-test-token";
const MAX_PROMPT_CHARS: usize = 10;
const MAX_RUNNING: u32 = 2;
/// Upper bound for one SSE read; a live event must arrive well within it.
const EVENT_TIMEOUT: Duration = Duration::from_secs(10);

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

    /// Pool for the app: every connection runs as `control_api_runtime` (startup parameter,
    /// no SQL text).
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

/// Records each workflow start. Succeeds unless `fail` is set.
#[derive(Default)]
struct FakeStarter {
    starts: Mutex<Vec<RunWorkflowInput>>,
    fail: Option<StartError>,
}

impl WorkflowStarter for FakeStarter {
    fn start_run(&self, input: RunWorkflowInput) -> StartFuture<'_> {
        self.starts.lock().expect("lock").push(input);
        let result = match &self.fail {
            Some(e) => Err(e.clone()),
            None => Ok(Started::New),
        };
        Box::pin(async move { result })
    }
    fn stop_run(&self, run_id: String) -> StopFuture<'_> {
        panic!("the runs API tests send no stop: {run_id}");
    }
    fn describe_run(&self, run_id: String) -> control_api::DescribeFuture<'_> {
        panic!("the runs API tests describe no workflow: {run_id}");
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
        Self::start_with(FakeStarter::default()).await
    }

    async fn start_with(starter: FakeStarter) -> Self {
        Self::start_metered(starter, &telemetry::meter("control-api")).await
    }

    async fn start_metered(starter: FakeStarter, meter: &telemetry::RedactingMeter) -> Self {
        let db = TestDb::create().await;
        let starter = Arc::new(starter);
        let config = ControlApiConfig {
            owner_id: OWNER.to_string(),
            max_prompt_chars: MAX_PROMPT_CHARS,
            max_running_runs: MAX_RUNNING,
            max_page_size: 50,
            ingest_token: INGEST_TOKEN.to_string(),
            cors_allowed_origins: vec![],
        };
        let routers = control_api::routers_with_meter(
            config,
            db.runtime_pool().await,
            starter.clone(),
            meter,
        );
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

    async fn admin(&self) -> PgConnection {
        PgConnection::connect_with(&self.db.options)
            .await
            .expect("cannot connect")
    }

    fn starts(&self) -> Vec<RunWorkflowInput> {
        self.starter.starts.lock().expect("lock").clone()
    }

    async fn count_runs(&self) -> i64 {
        let mut admin = self.admin().await;
        let rows = run_sql(&mut admin, COUNT_ALL_RUNS, &[])
            .await
            .expect("count runs");
        rows[0].get::<i64, _>(0)
    }

    /// `POST /v1/runs` with a JSON body built from `prompt`.
    async fn post_run(&self, prompt: &str) -> reqwest::Response {
        self.client
            .post(format!("{}/v1/runs", self.base))
            .json(&serde_json::json!({ "prompt": prompt }))
            .send()
            .await
            .expect("start request")
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        self.client
            .get(format!("{}{path}", self.base))
            .send()
            .await
            .expect("get request")
    }

    /// Inserts a run as admin. `failure_reason` empty → NULL. Final states get `ended_at`.
    async fn fixture_run(
        &self,
        owner: &str,
        prompt: &str,
        state: &str,
        failure_reason: &str,
        chunks: &[&str],
    ) -> String {
        let id = uuid::Uuid::now_v7().to_string();
        let mut admin = self.admin().await;
        let last_seq = chunks.len().to_string();
        run_sql(
            &mut admin,
            INSERT_RUN_FIXTURE,
            &[&id, owner, prompt, state, failure_reason, &last_seq],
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

    async fn end_run(&self, id: &str, state: &str) {
        let mut admin = self.admin().await;
        run_sql(&mut admin, END_RUN, &[id, state])
            .await
            .expect("end run");
    }

    /// Ingest API call (internal.md), used to drive live SSE events. Expects success: `204`
    /// for chunks, `200` with the stored state for state (T125).
    async fn ingest(&self, id: &str, what: &str, body: serde_json::Value) {
        let resp = self
            .client
            .post(format!("{}/internal/v1/runs/{id}/{what}", self.ingest_base))
            .bearer_auth(INGEST_TOKEN)
            .header("X-Owner-Id", OWNER)
            .json(&body)
            .send()
            .await
            .expect("ingest request");
        let expected = if what == "state" { 200 } else { 204 };
        assert_eq!(resp.status(), expected, "ingest {what} status");
    }

    /// Opens `GET /v1/runs/{id}/events`, optionally with `Last-Event-ID`.
    async fn events(&self, id: &str, last_event_id: Option<&str>) -> SseReader {
        let mut req = self
            .client
            .get(format!("{}/v1/runs/{id}/events", self.base))
            .header("accept", "text/event-stream");
        if let Some(last) = last_event_id {
            req = req.header("Last-Event-ID", last);
        }
        let resp = req.send().await.expect("events request");
        assert_eq!(resp.status(), 200, "events status");
        assert_matches_declared_media(
            "get",
            "/v1/runs/{id}/events",
            200,
            resp.headers()
                .get("content-type")
                .map(|v| v.to_str().expect("content-type text")),
        );
        SseReader::new(resp)
    }
}

// ---------- OpenAPI checks ----------

fn spec() -> serde_json::Value {
    serde_yaml::from_str(OPENAPI).expect("openapi.yaml parses")
}

/// Checks that the status is declared and the media type of the response is declared for it.
/// Returns the declared schema reference.
fn assert_matches_declared_media(
    method: &str,
    path_template: &str,
    status: u16,
    content_type: Option<&str>,
) -> Option<String> {
    let spec = spec();
    let declared = &spec["paths"][path_template][method]["responses"][status.to_string()];
    assert!(
        declared.is_object(),
        "{method} {path_template} {status} is not in openapi.yaml"
    );
    let content = declared["content"].as_object()?;
    let content_type = content_type.expect("content-type header");
    let media = content_type.split(';').next().expect("media type").trim();
    let entry = content
        .get(media)
        .unwrap_or_else(|| panic!("content type {media} is not declared for {status}"));
    entry["schema"]["$ref"].as_str().map(str::to_owned)
}

/// Checks status, content type, and body schema (with `format` checks) against the spec.
/// Returns the body as JSON.
async fn assert_response_matches_spec(
    resp: reqwest::Response,
    method: &str,
    path_template: &str,
    expected: u16,
) -> serde_json::Value {
    assert_eq!(resp.status(), expected, "{method} {path_template} status");
    let content_type = resp
        .headers()
        .get("content-type")
        .map(|v| v.to_str().expect("content-type text").to_owned());
    let body = resp.text().await.expect("body");
    let schema =
        assert_matches_declared_media(method, path_template, expected, content_type.as_deref())
            .expect("a JSON response is declared");
    let doc = serde_json::json!({ "$ref": schema, "components": spec()["components"] });
    let validator = jsonschema::options()
        .should_validate_formats(true)
        .build(&doc)
        .expect("schema compiles");
    let json: serde_json::Value = serde_json::from_str(&body).expect("body is JSON");
    if let Err(e) = validator.validate(&json) {
        panic!("{method} {path_template} {expected} body breaks {schema}: {e}\nbody: {body}");
    }
    json
}

/// A `Problem` (RFC 9457) with the given status and a readable `detail`.
async fn assert_problem(resp: reqwest::Response, method: &str, path: &str, status: u16) {
    let json = assert_response_matches_spec(resp, method, path, status).await;
    assert_eq!(json["status"], status, "problem status field");
    let detail = json["detail"].as_str().unwrap_or_default();
    assert!(!detail.trim().is_empty(), "problem needs a readable detail");
}

fn chunk_texts(page: &serde_json::Value) -> Vec<(i64, String)> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|c| {
            (
                c["seq"].as_i64().expect("seq"),
                c["text"].as_str().expect("text").to_owned(),
            )
        })
        .collect()
}

// ---------- SSE reader ----------

#[derive(Debug, Default)]
struct SseEvent {
    event: String,
    id: Option<String>,
    data: String,
}

impl SseEvent {
    fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.data).expect("event data is JSON")
    }
}

struct SseReader {
    stream: futures_util::stream::BoxStream<'static, reqwest::Result<axum::body::Bytes>>,
    buf: String,
}

impl SseReader {
    fn new(resp: reqwest::Response) -> Self {
        Self {
            stream: resp.bytes_stream().boxed(),
            buf: String::new(),
        }
    }

    /// Next event (comments and keep-alives skipped). `None` when the server closed the stream.
    /// Panics if nothing arrives within `EVENT_TIMEOUT`.
    async fn next(&mut self) -> Option<SseEvent> {
        loop {
            if let Some(event) = self.take_event() {
                return Some(event);
            }
            let item = tokio::time::timeout(EVENT_TIMEOUT, self.stream.next())
                .await
                .expect("no SSE event within the timeout");
            match item {
                Some(bytes) => {
                    let bytes = bytes.expect("SSE stream error");
                    self.buf
                        .push_str(std::str::from_utf8(&bytes).expect("SSE is UTF-8"));
                    self.buf = self.buf.replace("\r\n", "\n");
                }
                None => return None,
            }
        }
    }

    /// Parses one complete event from the buffer, if there is one with an `event` or `data`.
    fn take_event(&mut self) -> Option<SseEvent> {
        while let Some(end) = self.buf.find("\n\n") {
            let block: String = self.buf.drain(..end + 2).collect();
            let mut event = SseEvent::default();
            let mut data = Vec::new();
            for line in block.lines() {
                if line.starts_with(':') {
                    continue;
                }
                let (field, value) = line.split_once(':').unwrap_or((line, ""));
                let value = value.strip_prefix(' ').unwrap_or(value);
                match field {
                    "event" => event.event = value.to_owned(),
                    "id" => event.id = Some(value.to_owned()),
                    "data" => data.push(value.to_owned()),
                    _ => {}
                }
            }
            if data.is_empty() && event.event.is_empty() {
                continue;
            }
            event.data = data.join("\n");
            if event.event.is_empty() {
                event.event = "message".to_owned();
            }
            return Some(event);
        }
        None
    }

    async fn expect_chunk(&mut self, seq: i64, text: &str) {
        let event = self
            .next()
            .await
            .expect("stream ended before a chunk event");
        assert_eq!(event.event, "chunk", "event type: {event:?}");
        assert_eq!(
            event.id.as_deref(),
            Some(seq.to_string().as_str()),
            "chunk id"
        );
        let json = event.json();
        assert_eq!(json["seq"], seq, "chunk seq");
        assert_eq!(json["text"], text, "chunk text");
    }

    async fn expect_state(&mut self, state: &str, failure_reason: Option<&str>) {
        let event = self
            .next()
            .await
            .expect("stream ended before the state event");
        assert_eq!(event.event, "state", "event type: {event:?}");
        let json = event.json();
        assert_eq!(json["state"], state, "state");
        assert_eq!(
            json["failureReason"].as_str(),
            failure_reason,
            "failureReason"
        );
    }

    async fn expect_end(&mut self) {
        if let Some(event) = self.next().await {
            panic!("stream must end after the final state, got {event:?}");
        }
    }
}

// ---------- POST /v1/runs ----------

#[tokio::test]
async fn start_creates_a_running_run_and_starts_the_workflow() {
    let env = Env::start().await;
    let resp = env.post_run("hello").await;
    let run = assert_response_matches_spec(resp, "post", "/v1/runs", 201).await;

    let id = run["id"].as_str().expect("id");
    let uuid = uuid::Uuid::parse_str(id).expect("id is a UUID");
    assert_eq!(uuid.get_version_num(), 7, "id is a UUID v7");
    assert_eq!(run["prompt"], "hello");
    assert_eq!(run["state"], "running");
    assert!(run.get("endedAt").is_none(), "a running run has no endedAt");
    assert!(run.get("failureReason").is_none(), "no failureReason");

    assert_eq!(
        env.starts(),
        vec![RunWorkflowInput {
            run_id: id.to_owned(),
            owner_id: OWNER.to_owned(),
            prompt: "hello".to_owned(),
        }],
        "one RunWorkflow start with the run id, the configured owner, and the prompt"
    );

    let mut admin = env.admin().await;
    let rows = run_sql(&mut admin, RUN_ROW, &[id]).await.expect("run row");
    assert_eq!(rows.len(), 1, "the run is stored");
    assert_eq!(rows[0].get::<String, _>("owner_id"), OWNER);
    assert_eq!(rows[0].get::<String, _>("prompt"), "hello");
    assert_eq!(rows[0].get::<String, _>("state"), "running");
    env.finish().await;
}

#[tokio::test]
async fn start_rejects_empty_blank_and_too_long_prompts() {
    let env = Env::start().await;
    let too_long = "a".repeat(MAX_PROMPT_CHARS + 1);
    for prompt in ["", "   ", " \n\t ", too_long.as_str()] {
        let resp = env.post_run(prompt).await;
        assert_problem(resp, "post", "/v1/runs", 400).await;
    }
    assert_eq!(env.count_runs().await, 0, "a rejected start stores no run");
    assert!(
        env.starts().is_empty(),
        "a rejected start starts no workflow"
    );
    env.finish().await;
}

#[tokio::test]
async fn start_counts_the_prompt_length_in_characters() {
    let env = Env::start().await;
    // MAX_PROMPT_CHARS characters, twice as many bytes: accepted.
    let at_limit = "é".repeat(MAX_PROMPT_CHARS);
    let resp = env.post_run(&at_limit).await;
    let run = assert_response_matches_spec(resp, "post", "/v1/runs", 201).await;
    assert_eq!(run["prompt"], at_limit.as_str());
    env.finish().await;
}

#[tokio::test]
async fn start_above_the_running_maximum_gives_429() {
    let env = Env::start().await;
    let mut ids = Vec::new();
    for _ in 0..MAX_RUNNING {
        let resp = env.post_run("hello").await;
        let run = assert_response_matches_spec(resp, "post", "/v1/runs", 201).await;
        ids.push(run["id"].as_str().expect("id").to_owned());
    }

    let resp = env.post_run("one more").await;
    assert_problem(resp, "post", "/v1/runs", 429).await;
    assert_eq!(
        env.count_runs().await,
        i64::from(MAX_RUNNING),
        "a rejected start stores no run"
    );
    assert_eq!(
        env.starts().len(),
        MAX_RUNNING as usize,
        "a rejected start starts no workflow"
    );

    // Only `running` runs count: after one ends, a start passes again.
    env.end_run(&ids[0], "completed").await;
    let resp = env.post_run("after end").await;
    assert_response_matches_spec(resp, "post", "/v1/runs", 201).await;
    env.finish().await;
}

#[tokio::test]
async fn start_whose_workflow_is_rejected_ends_failed_with_a_readable_reason() {
    let env = Env::start_with(FakeStarter {
        fail: Some(StartError::Rejected(
            "temporal frontend unavailable".to_owned(),
        )),
        ..FakeStarter::default()
    })
    .await;
    let resp = env.post_run("hello").await;
    let run = assert_response_matches_spec(resp, "post", "/v1/runs", 201).await;
    assert_eq!(run["state"], "failed");
    let reason = run["failureReason"].as_str().expect("failureReason");
    assert!(!reason.trim().is_empty(), "readable failure reason");
    assert!(
        !reason.contains("temporal frontend unavailable"),
        "the reason holds no internal error text"
    );
    assert!(run["endedAt"].is_string(), "a final run has endedAt");
    assert_eq!(env.starts().len(), 1, "one start was tried");

    let id = run["id"].as_str().expect("id");
    let mut admin = env.admin().await;
    let rows = run_sql(&mut admin, RUN_ROW, &[id]).await.expect("run row");
    assert_eq!(rows[0].get::<String, _>("state"), "failed");

    // A failed run does not count against the running maximum.
    for _ in 0..MAX_RUNNING {
        let resp = env.post_run("again").await;
        let run = assert_response_matches_spec(resp, "post", "/v1/runs", 201).await;
        assert_eq!(run["state"], "failed");
    }
    env.finish().await;
}

/// T203 (SC-001, Constitution II): the start timed out or its outcome is otherwise unknown. The
/// workflow may have started, so the run stays `running` (201) and holds its slot; the
/// reconciler starts the workflow or describes it later.
#[tokio::test]
async fn start_with_an_unknown_outcome_leaves_the_run_running() {
    let env = Env::start_with(FakeStarter {
        fail: Some(StartError::Unknown(
            "Temporal did not answer within 10 s".to_owned(),
        )),
        ..FakeStarter::default()
    })
    .await;
    let resp = env.post_run("hello").await;
    let run = assert_response_matches_spec(resp, "post", "/v1/runs", 201).await;
    assert_eq!(run["state"], "running");
    assert!(run.get("failureReason").is_none(), "{run}");
    assert!(run.get("endedAt").is_none(), "{run}");
    assert_eq!(env.starts().len(), 1, "one start was tried");

    let id = run["id"].as_str().expect("id");
    let mut admin = env.admin().await;
    let rows = run_sql(&mut admin, RUN_ROW, &[id]).await.expect("run row");
    assert_eq!(rows[0].get::<String, _>("state"), "running");

    // The run holds a slot of the running maximum until the reconciler resolves it.
    for _ in 1..MAX_RUNNING {
        let resp = env.post_run("again").await;
        assert_response_matches_spec(resp, "post", "/v1/runs", 201).await;
    }
    let resp = env.post_run("full").await;
    assert_problem(resp, "post", "/v1/runs", 429).await;
    env.finish().await;
}

#[tokio::test]
async fn start_with_a_body_that_is_not_valid_json_gives_400() {
    let env = Env::start().await;
    for body in ["not json", "{}", "{\"prompt\": 1}"] {
        let resp = env
            .client
            .post(format!("{}/v1/runs", env.base))
            .header("content-type", "application/json")
            .body(body)
            .send()
            .await
            .expect("start request");
        assert_problem(resp, "post", "/v1/runs", 400).await;
    }
    assert_eq!(env.count_runs().await, 0, "a rejected start stores no run");
    assert!(
        env.starts().is_empty(),
        "a rejected start starts no workflow"
    );
    env.finish().await;
}

// ---------- GET /v1/runs/{id} ----------

#[tokio::test]
async fn get_returns_the_run() {
    let env = Env::start().await;
    let running = env.fixture_run(OWNER, "p1", "running", "", &[]).await;
    let failed = env
        .fixture_run(OWNER, "p2", "failed", "renew the credential", &["x"])
        .await;

    let resp = env.get(&format!("/v1/runs/{running}")).await;
    let run = assert_response_matches_spec(resp, "get", "/v1/runs/{id}", 200).await;
    assert_eq!(run["id"], running.as_str());
    assert_eq!(run["prompt"], "p1");
    assert_eq!(run["state"], "running");
    assert!(run.get("endedAt").is_none(), "a running run has no endedAt");

    let resp = env.get(&format!("/v1/runs/{failed}")).await;
    let run = assert_response_matches_spec(resp, "get", "/v1/runs/{id}", 200).await;
    assert_eq!(run["state"], "failed");
    assert_eq!(run["failureReason"], "renew the credential");
    assert!(run["endedAt"].is_string(), "a final run has endedAt");
    env.finish().await;
}

#[tokio::test]
async fn get_unknown_or_foreign_run_gives_404() {
    let env = Env::start().await;
    let foreign = env
        .fixture_run(OTHER_OWNER, "secret", "running", "", &[])
        .await;
    let unknown = uuid::Uuid::now_v7().to_string();
    for id in [unknown.as_str(), foreign.as_str(), "not-a-uuid"] {
        let resp = env.get(&format!("/v1/runs/{id}")).await;
        assert_problem(resp, "get", "/v1/runs/{id}", 404).await;
    }
    env.finish().await;
}

// ---------- GET /v1/runs/{id}/output ----------

#[tokio::test]
async fn output_returns_chunks_in_order_after_seq() {
    let env = Env::start().await;
    let id = env
        .fixture_run(OWNER, "p", "running", "", &["one", "two", "three"])
        .await;
    let path = "/v1/runs/{id}/output";

    let resp = env.get(&format!("/v1/runs/{id}/output")).await;
    let page = assert_response_matches_spec(resp, "get", path, 200).await;
    assert_eq!(
        chunk_texts(&page),
        vec![
            (1, "one".to_owned()),
            (2, "two".to_owned()),
            (3, "three".to_owned())
        ]
    );

    let resp = env.get(&format!("/v1/runs/{id}/output?afterSeq=1")).await;
    let page = assert_response_matches_spec(resp, "get", path, 200).await;
    assert_eq!(
        chunk_texts(&page),
        vec![(2, "two".to_owned()), (3, "three".to_owned())]
    );

    let resp = env.get(&format!("/v1/runs/{id}/output?afterSeq=3")).await;
    let page = assert_response_matches_spec(resp, "get", path, 200).await;
    assert!(chunk_texts(&page).is_empty(), "nothing after the last seq");
    env.finish().await;
}

#[tokio::test]
async fn output_of_a_foreign_run_is_empty() {
    let env = Env::start().await;
    let foreign = env
        .fixture_run(OTHER_OWNER, "p", "running", "", &["secret text"])
        .await;
    let resp = env.get(&format!("/v1/runs/{foreign}/output")).await;
    let page = assert_response_matches_spec(resp, "get", "/v1/runs/{id}/output", 200).await;
    assert!(
        chunk_texts(&page).is_empty(),
        "row-level security hides chunks of another owner"
    );
    env.finish().await;
}

// ---------- GET /v1/runs/{id}/events (SSE) ----------

#[tokio::test]
async fn events_of_a_final_run_replay_chunks_then_state_then_end() {
    let env = Env::start().await;
    let id = env
        .fixture_run(OWNER, "p", "completed", "", &["one", "two"])
        .await;
    let mut events = env.events(&id, None).await;
    events.expect_chunk(1, "one").await;
    events.expect_chunk(2, "two").await;
    events.expect_state("completed", None).await;
    events.expect_end().await;
    env.finish().await;
}

#[tokio::test]
async fn events_resume_after_last_event_id() {
    let env = Env::start().await;
    let id = env
        .fixture_run(OWNER, "p", "completed", "", &["one", "two", "three"])
        .await;
    let mut events = env.events(&id, Some("2")).await;
    events.expect_chunk(3, "three").await;
    events.expect_state("completed", None).await;
    events.expect_end().await;
    env.finish().await;
}

#[tokio::test]
async fn events_of_a_failed_run_carry_the_failure_reason() {
    let env = Env::start().await;
    let id = env
        .fixture_run(OWNER, "p", "failed", "renew the credential", &[])
        .await;
    let mut events = env.events(&id, None).await;
    events
        .expect_state("failed", Some("renew the credential"))
        .await;
    events.expect_end().await;
    env.finish().await;
}

#[tokio::test]
async fn events_of_an_unknown_or_foreign_run_give_404() {
    let env = Env::start().await;
    let foreign = env
        .fixture_run(OTHER_OWNER, "secret", "running", "", &["secret text"])
        .await;
    let unknown = uuid::Uuid::now_v7().to_string();
    for id in [unknown.as_str(), foreign.as_str(), "not-a-uuid"] {
        let resp = env.get(&format!("/v1/runs/{id}/events")).await;
        assert_problem(resp, "get", "/v1/runs/{id}/events", 404).await;
    }
    env.finish().await;
}

#[tokio::test]
async fn events_stream_live_chunks_until_the_final_state() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "p", "running", "", &["one"]).await;
    let mut events = env.events(&id, None).await;
    events.expect_chunk(1, "one").await;

    // Stored after the stream opened: must arrive live (FR-003, research R5).
    env.ingest(
        &id,
        "chunks",
        serde_json::json!({ "items": [{ "seq": 2, "text": "two" }, { "seq": 3, "text": "three" }] }),
    )
    .await;
    events.expect_chunk(2, "two").await;
    events.expect_chunk(3, "three").await;

    env.ingest(&id, "state", serde_json::json!({ "state": "completed" }))
        .await;
    events.expect_state("completed", None).await;
    events.expect_end().await;
    env.finish().await;
}

// ---------- store failure: 500 (T134) ----------

/// Serves the app on a closed pool: every store call fails. Needs no database. Returns the
/// base URL and the starter.
async fn serve_with_failing_store() -> (String, Arc<FakeStarter>) {
    let pool = PgPoolOptions::new().connect_lazy_with(PgConnectOptions::new());
    pool.close().await;
    let starter = Arc::new(FakeStarter::default());
    let config = ControlApiConfig {
        owner_id: OWNER.to_string(),
        max_prompt_chars: MAX_PROMPT_CHARS,
        max_running_runs: MAX_RUNNING,
        max_page_size: 50,
        ingest_token: INGEST_TOKEN.to_string(),
        cors_allowed_origins: vec![],
    };
    let routers = control_api::routers(config, pool, starter.clone());
    let addr = serve_router(routers.public).await;
    (format!("http://{addr}"), starter)
}

#[tokio::test]
async fn start_whose_store_fails_gives_500_and_starts_no_workflow() {
    let (base, starter) = serve_with_failing_store().await;
    let resp = reqwest::Client::new()
        .post(format!("{base}/v1/runs"))
        .json(&serde_json::json!({ "prompt": "hello" }))
        .send()
        .await
        .expect("start request");
    assert_problem(resp, "post", "/v1/runs", 500).await;
    assert!(
        starter.starts.lock().expect("lock").is_empty(),
        "a run that is not stored starts no workflow"
    );
}

/// `GET` of `path` on a failing store: a `500` Problem as declared for `template`.
async fn assert_read_gives_500(path: &str, template: &str) {
    let (base, _starter) = serve_with_failing_store().await;
    let resp = reqwest::get(format!("{base}{path}"))
        .await
        .expect("get request");
    assert_problem(resp, "get", template, 500).await;
}

#[tokio::test]
async fn get_whose_store_fails_gives_500() {
    let id = uuid::Uuid::now_v7();
    assert_read_gives_500(&format!("/v1/runs/{id}"), "/v1/runs/{id}").await;
}

#[tokio::test]
async fn output_whose_store_fails_gives_500() {
    let id = uuid::Uuid::now_v7();
    assert_read_gives_500(&format!("/v1/runs/{id}/output"), "/v1/runs/{id}/output").await;
}

/// `afterSeq` that is not a whole number: the declared `400` Problem (T137). The query is
/// checked before the store is read, so the failing store does not matter.
#[tokio::test]
async fn output_with_after_seq_not_a_whole_number_gives_400() {
    let id = uuid::Uuid::now_v7();
    for bad in ["abc", "1.5", "-", "99999999999999999999"] {
        let (base, _starter) = serve_with_failing_store().await;
        let resp = reqwest::get(format!("{base}/v1/runs/{id}/output?afterSeq={bad}"))
            .await
            .expect("get request");
        assert_problem(resp, "get", "/v1/runs/{id}/output", 400).await;
    }
}

#[tokio::test]
async fn events_whose_store_fails_give_500() {
    let id = uuid::Uuid::now_v7();
    assert_read_gives_500(&format!("/v1/runs/{id}/events"), "/v1/runs/{id}/events").await;
}

// ---------- telemetry (T111, FR-016, constitution VII) ----------

/// Records the `run_id` field of every span.
#[derive(Clone, Default)]
struct SpanCapture(Arc<Mutex<Vec<String>>>);

struct RunIdVisitor(Option<String>);

impl tracing::field::Visit for RunIdVisitor {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "run_id" {
            self.0 = Some(format!("{value:?}"));
        }
    }
}

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for SpanCapture {
    fn on_new_span(
        &self,
        attrs: &tracing::span::Attributes<'_>,
        _id: &tracing::Id,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let mut visitor = RunIdVisitor(None);
        attrs.record(&mut visitor);
        if let Some(run_id) = visitor.0 {
            self.0.lock().unwrap().push(run_id);
        }
    }
}

#[tokio::test]
async fn handlers_run_inside_a_span_with_the_run_id() {
    use tracing_subscriber::layer::SubscriberExt;
    // Global, not scoped: parallel tests cache callsite interest that a scoped subscriber loses.
    static CAPTURE: OnceLock<SpanCapture> = OnceLock::new();
    let capture = CAPTURE.get_or_init(|| {
        let capture = SpanCapture::default();
        tracing::subscriber::set_global_default(
            tracing_subscriber::Registry::default().with(capture.clone()),
        )
        .expect("no other global subscriber in this test binary");
        capture
    });
    let env = Env::start().await;

    let resp = env.post_run("hello").await;
    let run = assert_response_matches_spec(resp, "post", "/v1/runs", 201).await;
    let id = run["id"].as_str().expect("id").to_owned();
    env.get(&format!("/v1/runs/{id}")).await;
    env.get(&format!("/v1/runs/{id}/output")).await;
    env.ingest(
        &id,
        "chunks",
        serde_json::json!({"items": [{"seq": 1, "text": "a"}]}),
    )
    .await;

    let seen = capture.0.lock().unwrap().clone();
    // start, get, output, ingest: one span each
    assert!(
        seen.iter().filter(|r| **r == id).count() >= 4,
        "spans with run_id {id}: {seen:?}"
    );
    env.finish().await;
}

#[tokio::test]
async fn start_emits_started_and_rejected_metrics() {
    use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
    use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};

    let exporter = InMemoryMetricExporter::default();
    let provider = SdkMeterProvider::builder()
        .with_reader(PeriodicReader::builder(exporter.clone()).build())
        .build();
    let meter = telemetry::RedactingMeter::new(opentelemetry::metrics::MeterProvider::meter(
        &provider,
        "control-api",
    ));
    let env = Env::start_metered(FakeStarter::default(), &meter).await;
    for _ in 0..MAX_RUNNING {
        env.post_run("hello").await;
    }
    env.post_run("one more").await;

    provider.force_flush().expect("flush");
    let finished = exporter.get_finished_metrics().expect("metrics");
    let last = finished.last().expect("exported metrics");
    let mut sums = std::collections::BTreeMap::new();
    for sm in last.scope_metrics() {
        for m in sm.metrics() {
            if let AggregatedMetrics::U64(MetricData::Sum(sum)) = m.data() {
                let total: u64 = sum.data_points().map(|dp| dp.value()).sum();
                sums.insert(m.name().to_owned(), total);
            }
        }
    }
    assert_eq!(
        sums.get("control_api.runs.started"),
        Some(&u64::from(MAX_RUNNING))
    );
    assert_eq!(sums.get("control_api.runs.rejected"), Some(&1));
    env.finish().await;
}
