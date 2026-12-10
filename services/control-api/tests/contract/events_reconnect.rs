//! Contract tests for SSE reconnect with `Last-Event-ID` (T075; US4-2, FR-007, quickstart
//! scenario 9).
//!
//! Source: api/v1/main.tsp (`Runs.events`) and the generated api/v1/openapi.yaml,
//! specs/001-tracer-bullet/spec.md US4 acceptance scenario 2, research.md R5 (SSE, live fan-out
//! with PostgreSQL `LISTEN`/`NOTIFY`).
//!
//! Setup per test: a throwaway database (env `CONTROL_API_TEST_DATABASE_URL`, superuser URL),
//! the migrations from `migrations/`, the app in process on 127.0.0.1:0 with a pool that
//! connects as `control_api_runtime`. The ingest API drives live chunks and the final state.
//!
//! Behaviour the tests fix:
//! - each `chunk` event has `id: <seq>`, so a browser `EventSource` sends the last seq on
//!   reconnect;
//! - a reconnect with `Last-Event-ID: <n>` gives the chunks with seq > n, in order, with no
//!   duplicate and no gap, then the live chunks, then the final `state` event, then the end;
//! - an id at or above the last seq gives no old chunk: only live chunks and the `state` event.
//!   A whole number above the seq range (`int32`, also above `int64`) counts as "after all";
//! - an id that is not a whole number (empty, text, negative, decimal, hex): full replay from
//!   seq 1. Replay repeats text but loses none; a client never gets such an id from the server;
//! - the id `0` is a whole number below the first seq: full replay from seq 1;
//! - whitespace around the id is ignored (HTTP drops it);
//! - the `state` event has no `id`: the client keeps the last chunk seq as its resume point;
//! - a dropped connection releases its `LISTEN` database connection;
//! - open streams share one `LISTEN` connection (T180): more open streams than the pool size
//!   leave start, stop, get and ingest answering, and every stream still gets live events.
//!
//! SQL rule (constitution VIII): all SQL lives in `tests/**/sql/*.sql`. `run_sql` is the single
//! place that loads SQL text.

use std::str::FromStr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use control_api::{
    ControlApiConfig, RunWorkflowInput, StartFuture, Started, StopFuture, Stopped, WorkflowStarter,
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
const COUNT_LISTENERS: &str = include_str!("sql/count_listeners.sql");

/// The published public contract, emitted from `api/v1/main.tsp`.
const OPENAPI: &str = include_str!("../../api/v1/openapi.yaml");

const OWNER: &str = "owner-a";
const INGEST_TOKEN: &str = "ingest-test-token";
const EVENTS_PATH: &str = "/v1/runs/{id}/events";
/// Upper bound for one SSE read; a live event must arrive well within it.
const EVENT_TIMEOUT: Duration = Duration::from_secs(10);
/// Upper bound for the server to release the resources of a dropped stream.
const RELEASE_TIMEOUT: Duration = Duration::from_secs(5);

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

    /// Pool for the app: every connection runs as `control_api_runtime`. A short acquire
    /// timeout makes a starved pool fail fast.
    async fn runtime_pool(&self, size: u32) -> sqlx::PgPool {
        PgPoolOptions::new()
            .max_connections(size)
            .acquire_timeout(Duration::from_secs(3))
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

/// Accepts every start and stop (only the pool test starts and stops runs).
struct AcceptingStarter;

impl WorkflowStarter for AcceptingStarter {
    fn start_run(&self, _input: RunWorkflowInput) -> StartFuture<'_> {
        Box::pin(async { Ok(Started::New) })
    }
    fn stop_run(&self, _run_id: String) -> StopFuture<'_> {
        Box::pin(async { Ok(Stopped::Signaled) })
    }
    fn describe_run(&self, run_id: String) -> control_api::DescribeFuture<'_> {
        panic!("the reconnect tests describe no workflow: {run_id}");
    }
}

struct Env {
    db: TestDb,
    base: String,
    /// The ingest API has its own port (T190).
    ingest_base: String,
    client: reqwest::Client,
}

impl Env {
    async fn start() -> Self {
        Self::start_with(5, 2).await
    }

    async fn start_with(pool_size: u32, max_running_runs: u32) -> Self {
        let db = TestDb::create().await;
        let config = ControlApiConfig {
            owner_id: OWNER.to_string(),
            max_prompt_chars: 100,
            max_running_runs,
            max_page_size: 50,
            ingest_token: INGEST_TOKEN.to_string(),
            cors_allowed_origins: vec![],
        };
        let routers = control_api::routers(
            config,
            db.runtime_pool(pool_size).await,
            Arc::new(AcceptingStarter),
        );
        let addr = serve_router(routers.public).await;
        let ingest_addr = serve_router(routers.ingest).await;
        Self {
            db,
            base: format!("http://{addr}"),
            ingest_base: format!("http://{ingest_addr}"),
            client: reqwest::Client::new(),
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

    /// Inserts a run of `OWNER` as admin with chunks seq 1..=n.
    async fn fixture_run(&self, state: &str, chunks: &[&str]) -> String {
        let id = uuid::Uuid::now_v7().to_string();
        let mut admin = self.admin().await;
        let last_seq = chunks.len().to_string();
        run_sql(
            &mut admin,
            INSERT_RUN_FIXTURE,
            &[&id, OWNER, "p", state, "", &last_seq],
        )
        .await
        .expect("insert run fixture");
        for (i, text) in chunks.iter().enumerate() {
            let seq = (i + 1).to_string();
            run_sql(&mut admin, INSERT_CHUNK, &[&id, OWNER, &seq, text])
                .await
                .expect("insert chunk fixture");
        }
        id
    }

    /// Ingests chunks `(seq, text)` through the internal API. Expects `204`.
    async fn ingest_chunks(&self, id: &str, chunks: &[(i64, &str)]) {
        let items: Vec<_> = chunks
            .iter()
            .map(|(seq, text)| serde_json::json!({ "seq": seq, "text": text }))
            .collect();
        self.ingest(id, "chunks", serde_json::json!({ "items": items }), 204)
            .await;
    }

    /// Ends the run through the internal API. Expects `200`.
    async fn ingest_state(&self, id: &str, state: &str) {
        self.ingest(id, "state", serde_json::json!({ "state": state }), 200)
            .await;
    }

    async fn ingest(&self, id: &str, what: &str, body: serde_json::Value, expected: u16) {
        let resp = self
            .client
            .post(format!("{}/internal/v1/runs/{id}/{what}", self.ingest_base))
            .bearer_auth(INGEST_TOKEN)
            .header("X-Owner-Id", OWNER)
            .json(&body)
            .send()
            .await
            .expect("ingest request");
        assert_eq!(resp.status(), expected, "ingest {what} status");
    }

    /// Opens `GET /v1/runs/{id}/events`, optionally with `Last-Event-ID`. Checks the status and
    /// the media type against the contract.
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
        assert_declared_sse(
            resp.headers()
                .get("content-type")
                .map(|v| v.to_str().expect("content-type text")),
        );
        SseReader::new(resp)
    }

    /// Number of database sessions of this test database that listen on a channel.
    async fn listeners(&self) -> i64 {
        let mut admin = self.admin().await;
        let rows = run_sql(&mut admin, COUNT_LISTENERS, &[&self.db.name])
            .await
            .expect("count listeners");
        admin.close().await.expect("close failed");
        rows[0].get::<i64, _>(0)
    }

    /// Waits until `listeners()` is `expected`. Panics after `RELEASE_TIMEOUT`.
    async fn wait_listeners(&self, expected: i64) {
        let deadline = tokio::time::Instant::now() + RELEASE_TIMEOUT;
        loop {
            let now = self.listeners().await;
            if now == expected {
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "listening sessions: {now}, expected {expected}"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

// ---------- OpenAPI check ----------

/// Checks that `200 text/event-stream` and the `Last-Event-ID` header are declared for the
/// events operation.
fn assert_declared_sse(content_type: Option<&str>) {
    let spec: serde_json::Value = serde_yaml::from_str(OPENAPI).expect("openapi.yaml parses");
    let op = &spec["paths"][EVENTS_PATH]["get"];
    let media = content_type
        .expect("content-type header")
        .split(';')
        .next()
        .expect("media type")
        .trim()
        .to_owned();
    assert!(
        op["responses"]["200"]["content"][&media].is_object(),
        "content type {media} is not declared for 200"
    );
    let declares_header = op["parameters"].as_array().is_some_and(|params| {
        params
            .iter()
            .any(|p| p["in"] == "header" && p["name"] == "Last-Event-ID")
    });
    assert!(declares_header, "Last-Event-ID is not a declared header");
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

    /// The next event is a `chunk` with `id: <seq>` and data `{seq, text}`.
    async fn expect_chunk(&mut self, seq: i64, text: &str) {
        let event = self
            .next()
            .await
            .expect("stream ended before a chunk event");
        assert_eq!(event.event, "chunk", "expected chunk {seq}, got {event:?}");
        assert_eq!(
            event.id.as_deref(),
            Some(seq.to_string().as_str()),
            "chunk id"
        );
        let json = event.json();
        assert_eq!(json["seq"], seq, "chunk seq");
        assert_eq!(json["text"], text, "chunk text");
    }

    /// The next event is the final `state` event, without an `id`.
    async fn expect_state(&mut self, state: &str) {
        let event = self
            .next()
            .await
            .expect("stream ended before the state event");
        assert_eq!(event.event, "state", "expected the state, got {event:?}");
        assert_eq!(event.id, None, "the state event has no id");
        assert_eq!(event.json()["state"], state, "state");
    }

    async fn expect_end(&mut self) {
        if let Some(event) = self.next().await {
            panic!("stream must end after the final state, got {event:?}");
        }
    }
}

// ---------- reconnect during a run ----------

#[tokio::test]
async fn reconnect_mid_run_gives_later_chunks_once_then_live_then_state() {
    let env = Env::start().await;
    let id = env.fixture_run("running", &["one", "two"]).await;

    let mut first = env.events(&id, None).await;
    first.expect_chunk(1, "one").await;
    first.expect_chunk(2, "two").await;
    env.ingest_chunks(&id, &[(3, "three")]).await;
    first.expect_chunk(3, "three").await;
    drop(first);

    // Stored while no client is connected.
    env.ingest_chunks(&id, &[(4, "four"), (5, "five")]).await;

    let mut second = env.events(&id, Some("3")).await;
    second.expect_chunk(4, "four").await;
    second.expect_chunk(5, "five").await;
    // Live after the reconnect.
    env.ingest_chunks(&id, &[(6, "six")]).await;
    second.expect_chunk(6, "six").await;
    env.ingest_state(&id, "completed").await;
    second.expect_state("completed").await;
    second.expect_end().await;
    env.finish().await;
}

#[tokio::test]
async fn reconnect_after_the_run_ended_gives_the_rest_then_state() {
    let env = Env::start().await;
    let id = env.fixture_run("running", &["one"]).await;

    let mut first = env.events(&id, None).await;
    first.expect_chunk(1, "one").await;
    drop(first);

    env.ingest_chunks(&id, &[(2, "two"), (3, "three")]).await;
    env.ingest_state(&id, "completed").await;

    let mut second = env.events(&id, Some("1")).await;
    second.expect_chunk(2, "two").await;
    second.expect_chunk(3, "three").await;
    second.expect_state("completed").await;
    second.expect_end().await;
    env.finish().await;
}

#[tokio::test]
async fn reconnect_at_the_last_seq_of_a_running_run_gives_only_live_events() {
    let env = Env::start().await;
    let id = env.fixture_run("running", &["one", "two"]).await;

    let mut events = env.events(&id, Some("2")).await;
    env.ingest_chunks(&id, &[(3, "three")]).await;
    events.expect_chunk(3, "three").await;
    env.ingest_state(&id, "stopped").await;
    events.expect_state("stopped").await;
    events.expect_end().await;
    env.finish().await;
}

#[tokio::test]
async fn reconnect_twice_in_a_row_repeats_nothing() {
    let env = Env::start().await;
    let id = env.fixture_run("running", &["one"]).await;

    let mut last = "1".to_owned();
    for seq in 2..=4_i64 {
        let mut events = env.events(&id, Some(&last)).await;
        let text = format!("text {seq}");
        env.ingest_chunks(&id, &[(seq, &text)]).await;
        events.expect_chunk(seq, &text).await;
        last = seq.to_string();
        drop(events);
    }
    env.ingest_state(&id, "completed").await;
    let mut events = env.events(&id, Some(&last)).await;
    events.expect_state("completed").await;
    events.expect_end().await;
    env.finish().await;
}

// ---------- Last-Event-ID values ----------

#[tokio::test]
async fn an_id_at_or_above_the_last_seq_of_a_final_run_gives_only_the_state() {
    let env = Env::start().await;
    let id = env.fixture_run("completed", &["one", "two", "three"]).await;
    // 2147483648 is above int32; 99999999999999999999 is above int64.
    for last in ["3", "4", "2147483647", "2147483648", "99999999999999999999"] {
        let mut events = env.events(&id, Some(last)).await;
        events.expect_state("completed").await;
        events.expect_end().await;
    }
    env.finish().await;
}

#[tokio::test]
async fn an_id_that_is_not_a_whole_number_replays_from_the_start() {
    let env = Env::start().await;
    let id = env.fixture_run("completed", &["one", "two"]).await;
    for last in ["", "abc", "-1", "1.5", "0x1", "1 2"] {
        let mut events = env.events(&id, Some(last)).await;
        events.expect_chunk(1, "one").await;
        events.expect_chunk(2, "two").await;
        events.expect_state("completed").await;
        events.expect_end().await;
    }
    env.finish().await;
}

#[tokio::test]
async fn an_id_of_zero_replays_from_the_start() {
    let env = Env::start().await;
    let id = env.fixture_run("completed", &["one", "two"]).await;
    let mut events = env.events(&id, Some("0")).await;
    events.expect_chunk(1, "one").await;
    events.expect_chunk(2, "two").await;
    events.expect_state("completed").await;
    events.expect_end().await;
    env.finish().await;
}

#[tokio::test]
async fn whitespace_around_the_id_is_ignored() {
    let env = Env::start().await;
    let id = env.fixture_run("completed", &["one", "two"]).await;
    for last in [" 1", "1 ", "\t1\t"] {
        let mut events = env.events(&id, Some(last)).await;
        events.expect_chunk(2, "two").await;
        events.expect_state("completed").await;
        events.expect_end().await;
    }
    env.finish().await;
}

// ---------- resources of a dropped stream ----------

#[tokio::test]
async fn a_dropped_stream_releases_its_listening_connection() {
    let env = Env::start().await;
    let id = env.fixture_run("running", &["one"]).await;
    assert_eq!(env.listeners().await, 0, "no listener before the stream");

    let mut events = env.events(&id, None).await;
    events.expect_chunk(1, "one").await;
    env.wait_listeners(1).await;
    drop(events);
    // A reload must not hold a database connection until the next keep-alive.
    env.wait_listeners(0).await;

    // The reconnect still gets live events.
    let mut events = env.events(&id, Some("1")).await;
    env.ingest_chunks(&id, &[(2, "two")]).await;
    events.expect_chunk(2, "two").await;
    env.ingest_state(&id, "completed").await;
    events.expect_state("completed").await;
    events.expect_end().await;
    env.wait_listeners(0).await;
    env.finish().await;
}

// ---------- open streams above the pool size (T180) ----------

/// Pool size of the app in the test below. The test opens more streams than this.
const SMALL_POOL: u32 = 3;
const OPEN_STREAMS: usize = 8;
/// Upper bound for one request while the streams are open.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// T180 (FR-004, FR-007, research R5): open event streams share one `LISTEN` connection, so
/// streams above the pool size do not starve start, stop, get and ingest.
#[tokio::test]
async fn open_streams_above_the_pool_size_leave_the_api_answering() {
    let env = Env::start_with(SMALL_POOL, 100).await;
    let mut ids = Vec::new();
    let mut streams = Vec::new();
    for _ in 0..OPEN_STREAMS {
        let id = env.fixture_run("running", &["one"]).await;
        let mut events = env.events(&id, None).await;
        // The first chunk arrives after the stream listens (it listens before it reads).
        events.expect_chunk(1, "one").await;
        ids.push(id);
        streams.push(events);
    }
    assert!(
        env.listeners().await <= 1,
        "the open streams share one listening connection"
    );

    let within = |what: &'static str| {
        move |r: Result<reqwest::Result<reqwest::Response>, _>| {
            r.unwrap_or_else(|_| panic!("{what} did not answer within the timeout"))
                .unwrap_or_else(|e| panic!("{what} request failed: {e}"))
        }
    };
    let started = tokio::time::timeout(
        REQUEST_TIMEOUT,
        env.client
            .post(format!("{}/v1/runs", env.base))
            .json(&serde_json::json!({ "prompt": "hello" }))
            .send(),
    )
    .await;
    assert_eq!(within("start")(started).status(), 201, "start");

    let read = tokio::time::timeout(
        REQUEST_TIMEOUT,
        env.client
            .get(format!("{}/v1/runs/{}", env.base, ids[0]))
            .send(),
    )
    .await;
    assert_eq!(within("get")(read).status(), 200, "get");

    let stopped = tokio::time::timeout(
        REQUEST_TIMEOUT,
        env.client
            .post(format!("{}/v1/runs/{}/stop", env.base, ids[0]))
            .send(),
    )
    .await;
    assert_eq!(within("stop")(stopped).status(), 200, "stop");
    streams[0].expect_state("stopped").await;
    streams[0].expect_end().await;

    // Ingest still answers, and every other stream gets its live chunk and final state.
    for (id, events) in ids.iter().zip(streams.iter_mut()).skip(1) {
        tokio::time::timeout(REQUEST_TIMEOUT, env.ingest_chunks(id, &[(2, "two")]))
            .await
            .expect("ingest chunks did not answer within the timeout");
        events.expect_chunk(2, "two").await;
        tokio::time::timeout(REQUEST_TIMEOUT, env.ingest_state(id, "completed"))
            .await
            .expect("ingest state did not answer within the timeout");
        events.expect_state("completed").await;
        events.expect_end().await;
    }
    drop(streams);
    env.wait_listeners(0).await;
    env.finish().await;
}
