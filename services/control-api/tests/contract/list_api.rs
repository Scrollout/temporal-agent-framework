//! Contract tests for `GET /v1/runs` (T067; US3, FR-007a).
//!
//! Source: api/v1/main.tsp (`Runs.list`, `RunPage`, `RunSummary`) and the generated
//! api/v1/openapi.yaml, specs/001-tracer-bullet/data-model.md ("Run": the id is a UUID v7, so
//! "newest first" is a sort by id; row-level security by owner), spec.md FR-007a.
//!
//! Test-first (T067): the route does not exist until T070. These tests fail until then.
//!
//! Setup per test: a throwaway database (env `CONTROL_API_TEST_DATABASE_URL`, superuser URL),
//! the migrations from `migrations/`, the app in process on 127.0.0.1:0 with a pool that
//! connects as `control_api_runtime`, and a fake workflow starter that must never be called.
//!
//! Behaviour the tests fix:
//! - items are the owner's runs, newest first by `id` (not by `createdAt`), each with `id`,
//!   `state`, `createdAt` only;
//! - `limit` caps the page; no `limit`, or one above `ControlApiConfig::max_page_size`, gives
//!   `max_page_size` items;
//! - `nextCursor` is set only if more runs follow; sending it back gives the next page; the
//!   pages hold every run once, also if a new run starts between two pages;
//! - runs of another owner never appear;
//! - a `limit` below 1 or not a whole number, or a `cursor` that is not a run id: `400`
//!   Problem, as declared in the contract;
//! - the store fails: `500` Problem, as declared in the contract (T134).
//!
//! Assumption the implementation must meet (not fixed elsewhere): the cursor is a position
//! (the id of the last run of the page), not a session; a client may not build one, but a run
//! id of another owner as cursor reveals nothing (row-level security still applies).
//!
//! SQL rule (constitution VIII): all SQL lives in `tests/**/sql/*.sql`. `run_sql` is the single
//! place that loads SQL text.

use std::str::FromStr;
use std::sync::{Arc, OnceLock};

use control_api::{ControlApiConfig, RunWorkflowInput, StartFuture, StopFuture, WorkflowStarter};
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgRow};
use sqlx::{Connection, PgConnection};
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
const INSERT_RUN_FIXTURE: &str = include_str!("sql/insert_run_fixture.sql");

/// The published public contract, emitted from `api/v1/main.tsp`.
const OPENAPI: &str = include_str!("../../api/v1/openapi.yaml");

const OWNER: &str = "owner-a";
const OTHER_OWNER: &str = "owner-b";
const LIST_PATH: &str = "/v1/runs";
const MAX_PAGE_SIZE: u32 = 3;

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

/// Listing never starts or stops a workflow.
struct NoStarter;

impl WorkflowStarter for NoStarter {
    fn start_run(&self, input: RunWorkflowInput) -> StartFuture<'_> {
        panic!("the list endpoint must not start a workflow: {input:?}");
    }

    fn stop_run(&self, run_id: String) -> StopFuture<'_> {
        panic!("the list endpoint must not stop a workflow: {run_id}");
    }
    fn describe_run(&self, run_id: String) -> control_api::DescribeFuture<'_> {
        panic!("the list tests describe no workflow: {run_id}");
    }
}

struct Env {
    db: TestDb,
    base: String,
    client: reqwest::Client,
}

impl Env {
    async fn start() -> Self {
        let db = TestDb::create().await;
        let config = ControlApiConfig {
            owner_id: OWNER.to_string(),
            max_prompt_chars: 100,
            max_running_runs: 10,
            max_page_size: MAX_PAGE_SIZE,
            ingest_token: "ingest-test-token".to_string(),
            cors_allowed_origins: vec![],
        };
        let routers = control_api::routers(config, db.runtime_pool().await, Arc::new(NoStarter));
        let addr = serve_router(routers.public).await;
        Self {
            db,
            base: format!("http://{addr}"),
            client: reqwest::Client::new(),
        }
    }

    async fn finish(self) {
        self.db.drop_database().await;
    }

    /// Inserts one run per `(id, state)` as admin, in the given order.
    async fn insert_runs(&self, owner: &str, runs: &[(&str, &str)]) {
        let mut admin = PgConnection::connect_with(&self.db.options)
            .await
            .expect("cannot connect");
        for (id, state) in runs {
            let reason = if *state == "failed" { "a reason" } else { "" };
            run_sql(
                &mut admin,
                INSERT_RUN_FIXTURE,
                &[id, owner, "a prompt", state, reason, "0"],
            )
            .await
            .expect("insert run fixture");
        }
        admin.close().await.expect("close failed");
    }

    async fn get(&self, path_and_query: &str) -> reqwest::Response {
        self.client
            .get(format!("{}{path_and_query}", self.base))
            .send()
            .await
            .expect("get request")
    }

    /// One page, checked against the contract.
    async fn page(&self, query: &str) -> serde_json::Value {
        assert_response_matches_spec(self.get(&format!("{LIST_PATH}{query}")).await, 200).await
    }

    /// Follows `nextCursor` from the first page with `limit` until no cursor is left.
    async fn all_pages(&self, limit: u32) -> Vec<Vec<String>> {
        let mut pages = Vec::new();
        let mut query = format!("?limit={limit}");
        loop {
            let page = self.page(&query).await;
            pages.push(page_ids(&page));
            match next_cursor(&page) {
                Some(cursor) => query = format!("?limit={limit}&cursor={cursor}"),
                None => return pages,
            }
            assert!(pages.len() <= 20, "paging does not end");
        }
    }
}

/// `n` new UUID v7 ids, oldest first.
fn new_ids(n: usize) -> Vec<String> {
    let mut ids: Vec<String> = (0..n).map(|_| uuid::Uuid::now_v7().to_string()).collect();
    // now_v7 is monotonic in one process; sort anyway, so "oldest first" holds by definition.
    ids.sort();
    ids
}

/// Each id with the same state, for [`Env::insert_runs`].
fn all_in<'a>(ids: &'a [String], state: &'a str) -> Vec<(&'a str, &'a str)> {
    ids.iter().map(|id| (id.as_str(), state)).collect()
}

/// Newest first by id (data-model.md Run.id).
fn newest_first(ids: &[String]) -> Vec<String> {
    let mut sorted = ids.to_vec();
    sorted.sort_by(|a, b| b.cmp(a));
    sorted
}

fn page_ids(page: &serde_json::Value) -> Vec<String> {
    page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|item| item["id"].as_str().expect("id").to_owned())
        .collect()
}

fn next_cursor(page: &serde_json::Value) -> Option<String> {
    match page.get("nextCursor") {
        None | Some(serde_json::Value::Null) => None,
        Some(cursor) => {
            let cursor = cursor.as_str().expect("nextCursor is a string");
            assert!(!cursor.is_empty(), "nextCursor is empty");
            Some(cursor.to_owned())
        }
    }
}

// ---------- OpenAPI checks ----------

fn spec() -> serde_json::Value {
    serde_yaml::from_str(OPENAPI).expect("openapi.yaml parses")
}

/// Checks status, content type, and body schema (with `format` checks) against the spec.
/// Returns the body as JSON.
async fn assert_response_matches_spec(resp: reqwest::Response, expected: u16) -> serde_json::Value {
    assert_eq!(resp.status(), expected, "GET {LIST_PATH} status");
    let content_type = resp
        .headers()
        .get("content-type")
        .map(|v| v.to_str().expect("content-type text").to_owned())
        .expect("content-type header");
    let body = resp.text().await.expect("body");
    let spec = spec();
    let declared = &spec["paths"][LIST_PATH]["get"]["responses"][expected.to_string()];
    assert!(
        declared.is_object(),
        "GET {LIST_PATH} {expected} is not in openapi.yaml"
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
        panic!("GET {LIST_PATH} {expected} body breaks {schema}: {e}\nbody: {body}");
    }
    json
}

/// A Problem (RFC 9457) body with the given status and a readable `detail`, checked against
/// the declared answer in openapi.yaml.
async fn assert_problem_body(resp: reqwest::Response, status: u16) {
    let json = assert_response_matches_spec(resp, status).await;
    assert_eq!(json["status"], status, "problem status field");
    let detail = json["detail"].as_str().unwrap_or_default();
    assert!(!detail.trim().is_empty(), "problem needs a readable detail");
}

// ---------- order and fields ----------

#[tokio::test]
async fn list_returns_the_runs_newest_first_by_id() {
    let env = Env::start().await;
    let ids = new_ids(3);
    // Insert out of id order: createdAt then disagrees with the id order. The id decides.
    env.insert_runs(
        OWNER,
        &[
            (&ids[1], "completed"),
            (&ids[2], "failed"),
            (&ids[0], "running"),
        ],
    )
    .await;

    let page = env.page("").await;
    assert_eq!(page_ids(&page), newest_first(&ids));
    assert!(next_cursor(&page).is_none(), "all runs fit: no nextCursor");

    for item in page["items"].as_array().expect("items") {
        let id = item["id"].as_str().expect("id");
        let keys: Vec<&str> = item
            .as_object()
            .expect("item")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys.len(), 3, "RunSummary has id, state, createdAt: {item}");
        let run = assert_json_ok(env.get(&format!("/v1/runs/{id}")).await).await;
        assert_eq!(item["state"], run["state"], "state of {id}");
        assert_eq!(item["createdAt"], run["createdAt"], "createdAt of {id}");
    }
    let states: Vec<&str> = page["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|i| i["state"].as_str().expect("state"))
        .collect();
    assert_eq!(states, ["failed", "completed", "running"]);
    env.finish().await;
}

async fn assert_json_ok(resp: reqwest::Response) -> serde_json::Value {
    assert_eq!(resp.status(), 200);
    resp.json().await.expect("JSON body")
}

#[tokio::test]
async fn list_without_runs_is_an_empty_page() {
    let env = Env::start().await;
    let page = env.page("").await;
    assert_eq!(page["items"], serde_json::json!([]));
    assert!(next_cursor(&page).is_none());
    env.finish().await;
}

// ---------- paging ----------

#[tokio::test]
async fn cursor_paging_returns_every_run_once_newest_first() {
    let env = Env::start().await;
    let ids = new_ids(5);
    env.insert_runs(OWNER, &all_in(&ids, "completed")).await;

    let pages = env.all_pages(2).await;
    let sizes: Vec<usize> = pages.iter().map(Vec::len).collect();
    assert_eq!(sizes, [2, 2, 1], "pages of limit 2");
    assert_eq!(pages.concat(), newest_first(&ids));
    env.finish().await;
}

#[tokio::test]
async fn last_full_page_has_no_next_cursor() {
    let env = Env::start().await;
    let ids = new_ids(4);
    env.insert_runs(OWNER, &all_in(&ids, "running")).await;

    let pages = env.all_pages(2).await;
    assert_eq!(pages.len(), 2, "no empty third page: {pages:?}");
    assert_eq!(pages.concat(), newest_first(&ids));
    env.finish().await;
}

#[tokio::test]
async fn a_run_started_between_pages_does_not_shift_the_next_page() {
    let env = Env::start().await;
    let ids = new_ids(4);
    env.insert_runs(OWNER, &all_in(&ids, "completed")).await;

    let first = env.page("?limit=2").await;
    let cursor = next_cursor(&first).expect("more runs follow");
    let newer = new_ids(1);
    env.insert_runs(OWNER, &[(&newer[0], "running")]).await;
    let second = env.page(&format!("?limit=2&cursor={cursor}")).await;

    let expected = newest_first(&ids);
    assert_eq!(page_ids(&first), expected[..2]);
    assert_eq!(page_ids(&second), expected[2..], "no duplicate, no gap");
    // The new run is first on a fresh first page.
    assert_eq!(page_ids(&env.page("?limit=2").await)[0], newer[0]);
    env.finish().await;
}

#[tokio::test]
async fn page_size_defaults_to_and_is_capped_at_the_configured_maximum() {
    let env = Env::start().await;
    let ids = new_ids(MAX_PAGE_SIZE as usize + 2);
    env.insert_runs(OWNER, &all_in(&ids, "completed")).await;
    let expected = newest_first(&ids);

    for query in ["", "?limit=1000"] {
        let page = env.page(query).await;
        assert_eq!(
            page_ids(&page),
            expected[..MAX_PAGE_SIZE as usize],
            "query {query:?}"
        );
        assert!(next_cursor(&page).is_some(), "query {query:?}");
    }
    let page = env.page("?limit=1").await;
    assert_eq!(page_ids(&page), expected[..1]);
    env.finish().await;
}

// ---------- owner ----------

#[tokio::test]
async fn list_shows_only_the_runs_of_the_session_owner() {
    let env = Env::start().await;
    let ids = new_ids(6);
    // Interleave owners, so a foreign run sits between the owner's runs and at page edges.
    let (mine, foreign): (Vec<_>, Vec<_>) = ids.iter().enumerate().partition(|(i, _)| i % 2 == 0);
    let mine: Vec<String> = mine.into_iter().map(|(_, id)| id.clone()).collect();
    let foreign: Vec<String> = foreign.into_iter().map(|(_, id)| id.clone()).collect();
    env.insert_runs(OWNER, &all_in(&mine, "running")).await;
    env.insert_runs(OTHER_OWNER, &all_in(&foreign, "running"))
        .await;

    let page = env.page("").await;
    assert_eq!(page_ids(&page), newest_first(&mine));
    let pages = env.all_pages(1).await;
    assert_eq!(
        pages.concat(),
        newest_first(&mine),
        "paging also hides them"
    );
    env.finish().await;
}

#[tokio::test]
async fn a_foreign_run_id_as_cursor_reveals_nothing() {
    let env = Env::start().await;
    let ids = new_ids(3);
    env.insert_runs(OWNER, &[(&ids[0], "completed"), (&ids[2], "completed")])
        .await;
    env.insert_runs(OTHER_OWNER, &[(&ids[1], "running")]).await;

    // A cursor is only a position: runs older than it, of this owner only.
    let page = env.page(&format!("?cursor={}", ids[2])).await;
    assert_eq!(page_ids(&page), [ids[0].clone()]);
    env.finish().await;
}

// ---------- invalid input ----------

#[tokio::test]
async fn invalid_limit_or_cursor_gives_400() {
    let env = Env::start().await;
    for query in [
        "?limit=0",
        "?limit=-1",
        "?limit=x",
        "?limit=2.5",
        "?limit=2147483648", // above the declared int32
        "?cursor=not-a-cursor",
        "?cursor=",
    ] {
        assert_problem_body(env.get(&format!("{LIST_PATH}{query}")).await, 400).await;
    }
    env.finish().await;
}

// ---------- store failure ----------

#[tokio::test]
async fn list_whose_store_fails_gives_500() {
    // A closed pool: every store call fails. Needs no database.
    let pool = PgPoolOptions::new().connect_lazy_with(PgConnectOptions::new());
    pool.close().await;
    let config = ControlApiConfig {
        owner_id: OWNER.to_string(),
        max_prompt_chars: 100,
        max_running_runs: 10,
        max_page_size: MAX_PAGE_SIZE,
        ingest_token: "ingest-test-token".to_string(),
        cors_allowed_origins: vec![],
    };
    let routers = control_api::routers(config, pool, Arc::new(NoStarter));
    let addr = serve_router(routers.public).await;
    let resp = reqwest::get(format!("http://{addr}{LIST_PATH}"))
        .await
        .expect("get request");
    assert_problem_body(resp, 500).await;
}
