//! Contract tests for the control-api internal ingest API.
//!
//! Source: api/v1/internal.md §2 (copy of specs/001-tracer-bullet/contracts/
//! internal-contracts.md §2), specs/001-tracer-bullet/data-model.md ("Run": Run.state,
//! Run.ended_at, Run.last_seq, state transitions; "OutputChunk": OutputChunk.seq,
//! OutputChunk.owner_id; "Data ownership and access control"), spec.md FR-005, FR-006.
//!
//! Test-first (T045): the app was `todo!()` until T050–T053. These tests fail until
//! then.
//!
//! Setup per test: a throwaway database (env `CONTROL_API_TEST_DATABASE_URL`, superuser URL),
//! the migrations from `migrations/`, the app in process on 127.0.0.1:0 with a pool that
//! connects as `control_api_runtime`, and a fake workflow starter.
//!
//! Assumptions the implementation must meet (not fixed in internal.md):
//! - authentication is `Authorization: Bearer <ingest_token>`; a missing or wrong credential
//!   gives `401` and changes nothing;
//! - a missing or empty `X-Owner-Id` gives `400`; an unknown run, and a run of another owner
//!   (hidden by row-level security), give `404`; neither changes anything;
//! - `chunks`: `seq` below 1 gives `400`; a duplicate `seq` (stored before, or twice in one
//!   request) keeps the first text; `Run.last_seq` is the highest stored `seq` and never goes
//!   down;
//! - `state`: only final states (`completed`, `stopped`, `failed`) are accepted, anything else
//!   gives `400`; `failureReason` is stored only with `failed`; the `200` answer is the stored
//!   final state `{ state, failureReason? }` (T125).
//!
//! SQL rule (constitution VIII): all SQL lives in `tests/contract/sql/*.sql` and the shared
//! files of the access tests. `run_sql` is the single place that loads SQL text.

use std::str::FromStr;
use std::sync::{Arc, OnceLock};

use control_api::{ControlApiConfig, RunWorkflowInput, StartFuture, StopFuture, WorkflowStarter};
use serde_json::json;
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
const COUNT_CHUNKS: &str = include_str!("../integration/sql/count_chunks.sql");
const INSERT_RUN_FIXTURE: &str = include_str!("sql/insert_run_fixture.sql");
const RUN_STATE_ROW: &str = include_str!("sql/run_state_row.sql");
const CHUNKS_OF_RUN: &str = include_str!("sql/chunks_of_run.sql");

const OWNER: &str = "owner-a";
const OTHER_OWNER: &str = "owner-b";
const INGEST_TOKEN: &str = "ingest-test-token";
const FINAL_STATES: [&str; 3] = ["completed", "stopped", "failed"];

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

/// The ingest API never starts a workflow; this starter fails the test if it is called.
struct NoStarter;

impl WorkflowStarter for NoStarter {
    fn start_run(&self, input: RunWorkflowInput) -> StartFuture<'_> {
        panic!("the ingest API must not start a workflow: {input:?}");
    }
    fn stop_run(&self, run_id: String) -> StopFuture<'_> {
        panic!("the ingest API must not stop a workflow: {run_id}");
    }
    fn describe_run(&self, run_id: String) -> control_api::DescribeFuture<'_> {
        panic!("the ingest tests describe no workflow: {run_id}");
    }
}

/// Stored state of one run, read as admin.
#[derive(Debug, PartialEq, Eq)]
struct RunState {
    state: String,
    failure_reason: Option<String>,
    ended_at: Option<String>,
    last_seq: i32,
}

/// How a request authenticates and names the owner.
#[derive(Clone, Copy)]
struct Caller<'a> {
    token: Option<&'a str>,
    owner: Option<&'a str>,
}

const AGENT_RUNTIME: Caller<'static> = Caller {
    token: Some(INGEST_TOKEN),
    owner: Some(OWNER),
};

struct Env {
    db: TestDb,
    /// The ingest API has its own port (T190).
    ingest_base: String,
    client: reqwest::Client,
}

impl Env {
    async fn start() -> Self {
        let db = TestDb::create().await;
        let config = ControlApiConfig {
            owner_id: OWNER.to_string(),
            max_prompt_chars: 100,
            max_running_runs: 10,
            max_page_size: 50,
            ingest_token: INGEST_TOKEN.to_string(),
            cors_allowed_origins: vec![],
        };
        let routers = control_api::routers(config, db.runtime_pool().await, Arc::new(NoStarter));
        let ingest_addr = serve_router(routers.ingest).await;
        Self {
            db,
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

    /// Inserts a run as admin. `failure_reason` empty → NULL. Final states get `ended_at`.
    async fn fixture_run(
        &self,
        owner: &str,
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
            &[&id, owner, "prompt", state, failure_reason, &last_seq],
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

    async fn run_state(&self, id: &str) -> RunState {
        let mut admin = self.admin().await;
        let rows = run_sql(&mut admin, RUN_STATE_ROW, &[id])
            .await
            .expect("run state row");
        assert_eq!(rows.len(), 1, "the run exists");
        let row = &rows[0];
        RunState {
            state: row.get("state"),
            failure_reason: row.get("failure_reason"),
            ended_at: row.get("ended_at"),
            last_seq: row.get("last_seq"),
        }
    }

    /// Stored chunks of one run as `(seq, text)`, in seq order. Checks each chunk has the
    /// owner of the run (data-model.md OutputChunk.owner_id).
    async fn chunks(&self, id: &str, owner: &str) -> Vec<(i32, String)> {
        let mut admin = self.admin().await;
        let rows = run_sql(&mut admin, CHUNKS_OF_RUN, &[id])
            .await
            .expect("chunks of run");
        rows.iter()
            .map(|row| {
                assert_eq!(row.get::<String, _>("owner_id"), owner, "chunk owner");
                (row.get("seq"), row.get("text"))
            })
            .collect()
    }

    async fn count_all_chunks(&self) -> i64 {
        let mut admin = self.admin().await;
        let rows = run_sql(&mut admin, COUNT_CHUNKS, &[])
            .await
            .expect("count chunks");
        rows[0].get::<i64, _>(0)
    }

    async fn post(
        &self,
        caller: Caller<'_>,
        id: &str,
        what: &str,
        body: serde_json::Value,
    ) -> reqwest::Response {
        let mut req = self
            .client
            .post(format!("{}/internal/v1/runs/{id}/{what}", self.ingest_base))
            .json(&body);
        if let Some(token) = caller.token {
            req = req.bearer_auth(token);
        }
        if let Some(owner) = caller.owner {
            req = req.header("X-Owner-Id", owner);
        }
        req.send().await.expect("ingest request")
    }

    /// `POST /internal/v1/runs/{id}/chunks` as agent-runtime. Returns the status.
    async fn post_chunks(&self, id: &str, items: &[(i64, &str)]) -> u16 {
        let items: Vec<_> = items
            .iter()
            .map(|(seq, text)| json!({ "seq": seq, "text": text }))
            .collect();
        self.post(AGENT_RUNTIME, id, "chunks", json!({ "items": items }))
            .await
            .status()
            .as_u16()
    }

    /// `POST /internal/v1/runs/{id}/state` as agent-runtime. Returns the status.
    async fn post_state(&self, id: &str, body: serde_json::Value) -> u16 {
        self.post_state_answer(id, body).await.0
    }

    /// As [`post_state`](Self::post_state); also returns the JSON answer (`Null` if none) and
    /// its `Content-Type`.
    async fn post_state_answer(
        &self,
        id: &str,
        body: serde_json::Value,
    ) -> (u16, serde_json::Value, Option<String>) {
        let resp = self.post(AGENT_RUNTIME, id, "state", body).await;
        let status = resp.status().as_u16();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .map(|v| v.to_str().unwrap_or_default().to_owned());
        let bytes = resp.bytes().await.expect("answer body");
        let answer = if bytes.is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_slice(&bytes).expect("JSON answer")
        };
        (status, answer, content_type)
    }
}

fn owned(chunks: &[(i32, &str)]) -> Vec<(i32, String)> {
    chunks.iter().map(|(s, t)| (*s, (*t).to_owned())).collect()
}

// ---------- POST /internal/v1/runs/{id}/chunks ----------

#[tokio::test]
async fn chunks_are_stored_with_the_owner_and_advance_last_seq() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;

    assert_eq!(env.post_chunks(&id, &[(1, "one"), (2, "two")]).await, 204);
    assert_eq!(env.post_chunks(&id, &[(3, "three")]).await, 204);

    assert_eq!(
        env.chunks(&id, OWNER).await,
        owned(&[(1, "one"), (2, "two"), (3, "three")])
    );
    let run = env.run_state(&id).await;
    assert_eq!(run.last_seq, 3, "last_seq is the last stored seq");
    assert_eq!(run.state, "running", "chunks do not change the state");
    assert_eq!(run.ended_at, None);
    env.finish().await;
}

#[tokio::test]
async fn a_replayed_seq_is_ignored() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    assert_eq!(env.post_chunks(&id, &[(1, "one"), (2, "two")]).await, 204);

    // Activity retry: the same batch again, then an overlapping batch with other text.
    assert_eq!(env.post_chunks(&id, &[(1, "one"), (2, "two")]).await, 204);
    assert_eq!(
        env.post_chunks(&id, &[(2, "changed"), (3, "three")]).await,
        204
    );

    assert_eq!(
        env.chunks(&id, OWNER).await,
        owned(&[(1, "one"), (2, "two"), (3, "three")]),
        "a duplicate seq keeps the first text (data-model.md OutputChunk.seq)"
    );
    assert_eq!(env.run_state(&id).await.last_seq, 3);
    env.finish().await;
}

#[tokio::test]
async fn a_seq_twice_in_one_request_keeps_the_first() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    assert_eq!(
        env.post_chunks(&id, &[(1, "first"), (1, "second"), (2, "two")])
            .await,
        204
    );
    assert_eq!(
        env.chunks(&id, OWNER).await,
        owned(&[(1, "first"), (2, "two")])
    );
    env.finish().await;
}

#[tokio::test]
async fn a_late_lower_seq_does_not_lower_last_seq() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    assert_eq!(env.post_chunks(&id, &[(3, "three")]).await, 204);
    assert_eq!(env.post_chunks(&id, &[(1, "one")]).await, 204);
    assert_eq!(
        env.chunks(&id, OWNER).await,
        owned(&[(1, "one"), (3, "three")])
    );
    assert_eq!(
        env.run_state(&id).await.last_seq,
        3,
        "last_seq never goes down"
    );
    env.finish().await;
}

#[tokio::test]
async fn a_seq_below_1_gives_400_and_stores_nothing() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    for seq in [0, -1] {
        assert_eq!(
            env.post_chunks(&id, &[(seq, "bad")]).await,
            400,
            "seq {seq}"
        );
    }
    assert_eq!(env.count_all_chunks().await, 0);
    assert_eq!(env.run_state(&id).await.last_seq, 0);
    env.finish().await;
}

#[tokio::test]
async fn chunks_after_a_final_state_give_409() {
    let env = Env::start().await;
    for state in FINAL_STATES {
        let reason = if state == "failed" {
            "renew the credential"
        } else {
            ""
        };
        let id = env.fixture_run(OWNER, state, reason, &["one"]).await;
        let before = env.run_state(&id).await;

        assert_eq!(
            env.post_chunks(&id, &[(2, "late")]).await,
            409,
            "new chunk after {state}"
        );
        assert_eq!(
            env.post_chunks(&id, &[(1, "one")]).await,
            409,
            "replayed chunk after {state}"
        );

        assert_eq!(
            env.chunks(&id, OWNER).await,
            owned(&[(1, "one")]),
            "no chunk is accepted after {state} (data-model.md OutputChunk, FR-005)"
        );
        assert_eq!(env.run_state(&id).await, before, "the run is unchanged");
    }
    env.finish().await;
}

#[tokio::test]
async fn chunks_after_a_final_state_set_through_ingest_give_409() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    assert_eq!(env.post_chunks(&id, &[(1, "one")]).await, 204);
    assert_eq!(
        env.post_state(&id, json!({ "state": "stopped" })).await,
        200
    );

    assert_eq!(env.post_chunks(&id, &[(2, "late")]).await, 409);
    assert_eq!(env.chunks(&id, OWNER).await, owned(&[(1, "one")]));
    assert_eq!(env.run_state(&id).await.last_seq, 1);
    env.finish().await;
}

// ---------- POST /internal/v1/runs/{id}/state ----------

#[tokio::test]
async fn a_final_state_sets_ended_at() {
    let env = Env::start().await;
    for state in ["completed", "stopped"] {
        let id = env.fixture_run(OWNER, "running", "", &[]).await;
        assert_eq!(env.post_state(&id, json!({ "state": state })).await, 200);
        let run = env.run_state(&id).await;
        assert_eq!(run.state, state);
        assert_eq!(run.failure_reason, None, "no failure reason for {state}");
        assert!(run.ended_at.is_some(), "ended_at is set for {state}");
    }
    env.finish().await;
}

#[tokio::test]
async fn failed_stores_the_failure_reason() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    let body = json!({ "state": "failed", "failureReason": "renew the credential" });
    assert_eq!(env.post_state(&id, body).await, 200);
    let run = env.run_state(&id).await;
    assert_eq!(run.state, "failed");
    assert_eq!(run.failure_reason.as_deref(), Some("renew the credential"));
    assert!(run.ended_at.is_some(), "ended_at is set");
    env.finish().await;
}

#[tokio::test]
async fn a_final_state_is_written_once() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    assert_eq!(
        env.post_state(&id, json!({ "state": "completed" })).await,
        200
    );
    let first = env.run_state(&id).await;
    assert_eq!(first.state, "completed");
    assert!(first.ended_at.is_some());

    // Later calls give 200 and change nothing: not the state, the reason, or ended_at
    // (data-model.md Run.state "Final states never change", Run.ended_at "first transition").
    for body in [
        json!({ "state": "completed" }),
        json!({ "state": "stopped" }),
        json!({ "state": "failed", "failureReason": "too late" }),
    ] {
        assert_eq!(env.post_state(&id, body.clone()).await, 200, "{body}");
        assert_eq!(env.run_state(&id).await, first, "unchanged after {body}");
    }
    env.finish().await;
}

/// T125: the answer is the final state that control-api holds, so agent-runtime can end the
/// workflow with it.
#[tokio::test]
async fn the_answer_carries_the_stored_final_state() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    let (status, answer, content_type) = env
        .post_state_answer(&id, json!({ "state": "completed" }))
        .await;
    assert_eq!(status, 200);
    assert_eq!(
        answer,
        json!({ "state": "completed" }),
        "no failureReason key"
    );
    assert_eq!(content_type.as_deref(), Some("application/json"));

    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    let body = json!({ "state": "failed", "failureReason": "renew the credential" });
    let (status, answer, _) = env.post_state_answer(&id, body.clone()).await;
    assert_eq!(status, 200);
    assert_eq!(answer, body);
    env.finish().await;
}

/// T125: a stop stored `stopped` first (e.g. after `executeInSandbox` ended, before the
/// report). The later report changes nothing, and the answer names the stored state.
#[tokio::test]
async fn the_answer_to_a_late_report_is_the_state_stored_first() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "stopped", "", &[]).await;
    let (status, answer, _) = env
        .post_state_answer(&id, json!({ "state": "completed" }))
        .await;
    assert_eq!(status, 200);
    assert_eq!(answer, json!({ "state": "stopped" }));

    let id = env
        .fixture_run(OWNER, "failed", "renew the credential", &[])
        .await;
    let (status, answer, _) = env
        .post_state_answer(&id, json!({ "state": "stopped" }))
        .await;
    assert_eq!(status, 200);
    assert_eq!(
        answer,
        json!({ "state": "failed", "failureReason": "renew the credential" })
    );
    env.finish().await;
}

#[tokio::test]
async fn a_state_that_is_not_final_gives_400() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    let before = env.run_state(&id).await;
    for body in [
        json!({ "state": "running" }),
        json!({ "state": "unknown" }),
        json!({}),
        json!({ "state": "completed", "failureReason": "only with failed" }),
    ] {
        assert_eq!(env.post_state(&id, body.clone()).await, 400, "{body}");
    }
    assert_eq!(env.run_state(&id).await, before, "the run is unchanged");
    env.finish().await;
}

// ---------- Authentication and owner ----------

#[tokio::test]
async fn a_missing_or_wrong_credential_gives_401() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    let before = env.run_state(&id).await;
    let callers = [
        Caller {
            token: None,
            owner: Some(OWNER),
        },
        Caller {
            token: Some("wrong-token"),
            owner: Some(OWNER),
        },
    ];
    for caller in callers {
        let resp = env
            .post(
                caller,
                &id,
                "chunks",
                json!({ "items": [{ "seq": 1, "text": "x" }] }),
            )
            .await;
        assert_eq!(resp.status(), 401, "chunks without a valid credential");
        let resp = env
            .post(caller, &id, "state", json!({ "state": "completed" }))
            .await;
        assert_eq!(resp.status(), 401, "state without a valid credential");
    }
    assert_eq!(env.count_all_chunks().await, 0);
    assert_eq!(env.run_state(&id).await, before, "the run is unchanged");
    env.finish().await;
}

#[tokio::test]
async fn a_missing_owner_header_gives_400() {
    let env = Env::start().await;
    let id = env.fixture_run(OWNER, "running", "", &[]).await;
    let before = env.run_state(&id).await;
    for owner in [None, Some("")] {
        let caller = Caller {
            token: Some(INGEST_TOKEN),
            owner,
        };
        let resp = env
            .post(
                caller,
                &id,
                "chunks",
                json!({ "items": [{ "seq": 1, "text": "x" }] }),
            )
            .await;
        assert_eq!(resp.status(), 400, "chunks with owner {owner:?}");
        let resp = env
            .post(caller, &id, "state", json!({ "state": "completed" }))
            .await;
        assert_eq!(resp.status(), 400, "state with owner {owner:?}");
    }
    assert_eq!(env.count_all_chunks().await, 0);
    assert_eq!(env.run_state(&id).await, before, "the run is unchanged");
    env.finish().await;
}

#[tokio::test]
async fn an_unknown_or_foreign_run_gives_404() {
    let env = Env::start().await;
    // A run of owner A, addressed with X-Owner-Id of owner B: row-level security hides it.
    let foreign = env.fixture_run(OWNER, "running", "", &[]).await;
    let before = env.run_state(&foreign).await;
    let wrong_owner = Caller {
        token: Some(INGEST_TOKEN),
        owner: Some(OTHER_OWNER),
    };
    let unknown = uuid::Uuid::now_v7().to_string();
    let targets = [
        (wrong_owner, foreign.as_str()),
        (AGENT_RUNTIME, unknown.as_str()),
        (AGENT_RUNTIME, "not-a-uuid"),
    ];
    for (caller, id) in targets {
        let resp = env
            .post(
                caller,
                id,
                "chunks",
                json!({ "items": [{ "seq": 1, "text": "x" }] }),
            )
            .await;
        assert_eq!(resp.status(), 404, "chunks for {id}");
        let resp = env
            .post(caller, id, "state", json!({ "state": "completed" }))
            .await;
        assert_eq!(resp.status(), 404, "state for {id}");
    }
    assert_eq!(env.count_all_chunks().await, 0);
    assert_eq!(
        env.run_state(&foreign).await,
        before,
        "the run is unchanged"
    );
    env.finish().await;
}
