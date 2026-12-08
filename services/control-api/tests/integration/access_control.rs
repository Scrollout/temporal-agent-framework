//! Access tests for the `control_api` database.
//!
//! Source: specs/001-tracer-bullet/data-model.md, section "Data ownership and access control"
//! (roles per database, row-level security, column-level security, Tests).
//!
//! Checks, as role `control_api_runtime`:
//! - owner A sees 0 rows of owner B (runs, output chunks);
//! - a session without `app.owner_id` sees 0 rows;
//! - forbidden column updates fail with SQLSTATE 42501 (owner_id, prompt, created_at, id);
//! - output chunks accept no UPDATE and no DELETE (42501).
//!
//! Setup: each test creates a throwaway database on the server named by
//! `CONTROL_API_TEST_DATABASE_URL` (superuser URL; no default), applies the SQL files in
//! `migrations/`, then runs `SET ROLE control_api_runtime`. The role must exist after the
//! migrations (T024). Until T024 lands these tests fail.
//!
//! SQL rule (constitution VIII): all SQL lives in `tests/integration/sql/*.sql`. The compile-time
//! `query_file!` macros need a live schema or offline data, and the schema is created at run
//! time here. So `query_file` is not usable; `run_sql` is the single place that loads SQL from
//! a file text and binds parameters. No value is ever joined into SQL text, except the
//! generated database name in the two `{db}` statements (hex only, made by the test).

use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;

use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgRow};
use sqlx::{Connection, PgConnection, Row};
use tokio::sync::Mutex;

const CREATE_DATABASE: &str = include_str!("sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("sql/drop_database.sql");
const SET_ROLE_RUNTIME: &str = include_str!("sql/set_role_runtime.sql");
const SET_OWNER: &str = include_str!("sql/set_owner.sql");
const ROLE_ATTRIBUTES: &str = include_str!("sql/role_attributes.sql");
const TABLE_OWNER: &str = include_str!("sql/table_owner_is_current_user.sql");
const INSERT_RUN: &str = include_str!("sql/insert_run.sql");
const INSERT_CHUNK: &str = include_str!("sql/insert_chunk.sql");
const COUNT_RUNS: &str = include_str!("sql/count_runs.sql");
const COUNT_CHUNKS: &str = include_str!("sql/count_chunks.sql");
const COUNT_RUNS_BY_ID: &str = include_str!("sql/count_runs_by_id.sql");
const UPDATE_RUN_ALLOWED: &str = include_str!("sql/update_run_allowed_columns.sql");
const UPDATE_RUN_OWNER_ID: &str = include_str!("sql/update_run_owner_id.sql");
const UPDATE_RUN_PROMPT: &str = include_str!("sql/update_run_prompt.sql");
const UPDATE_RUN_CREATED_AT: &str = include_str!("sql/update_run_created_at.sql");
const UPDATE_RUN_ID: &str = include_str!("sql/update_run_id.sql");
const DELETE_RUN: &str = include_str!("sql/delete_run.sql");
const UPDATE_CHUNK_TEXT: &str = include_str!("sql/update_chunk_text.sql");
const UPDATE_CHUNK_SEQ: &str = include_str!("sql/update_chunk_seq.sql");
const DELETE_CHUNK: &str = include_str!("sql/delete_chunk.sql");

const OWNER_A: &str = "owner-a";
const OWNER_B: &str = "owner-b";
const INSUFFICIENT_PRIVILEGE: &str = "42501";

/// Roles are cluster-wide. Setup runs one test at a time so migrations do not race.
static SETUP_LOCK: Mutex<()> = Mutex::const_new(());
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

async fn count(conn: &mut PgConnection, sql: &'static str, binds: &[&str]) -> i64 {
    let rows = run_sql(conn, sql, binds).await.expect("count query failed");
    rows[0].get::<i64, _>(0)
}

fn sqlstate(err: sqlx::Error) -> String {
    match err {
        sqlx::Error::Database(db) => db.code().map(|c| c.to_string()).unwrap_or_default(),
        other => panic!("expected a database error, got: {other}"),
    }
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
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        let migrator = Migrator::new(dir.as_path())
            .await
            .expect("cannot read services/control-api/migrations (written in T024)");
        migrator
            .run(&mut migrated)
            .await
            .expect("migrations failed");
        migrated.close().await.expect("close failed");
        conn.close().await.expect("close failed");
        Self { name, options }
    }

    /// New session as `control_api_runtime`, with no `app.owner_id`.
    async fn runtime_session(&self) -> PgConnection {
        let mut conn = PgConnection::connect_with(&self.options)
            .await
            .expect("cannot connect");
        run_sql(&mut conn, SET_ROLE_RUNTIME, &[])
            .await
            .expect("role control_api_runtime is missing (created by T024)");
        conn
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

/// One transaction as `owner`. Returns the result of the statement; always rolls back.
async fn in_owner_tx(
    conn: &mut PgConnection,
    owner: &str,
    sql: &'static str,
    binds: &[&str],
) -> Result<Vec<PgRow>, sqlx::Error> {
    let mut tx = conn.begin().await.expect("begin failed");
    run_sql(&mut tx, SET_OWNER, &[owner])
        .await
        .expect("set owner failed");
    let result = run_sql(&mut tx, sql, binds).await;
    tx.rollback().await.expect("rollback failed");
    result
}

/// Commits a run and one chunk for `owner`.
async fn seed(conn: &mut PgConnection, owner: &str) -> String {
    let run_id = uuid::Uuid::now_v7().to_string();
    let mut tx = conn.begin().await.expect("begin failed");
    run_sql(&mut tx, SET_OWNER, &[owner])
        .await
        .expect("set owner failed");
    run_sql(&mut tx, INSERT_RUN, &[&run_id, owner, "hello"])
        .await
        .expect("insert run failed");
    run_sql(&mut tx, INSERT_CHUNK, &[&run_id, owner, "1", "part one"])
        .await
        .expect("insert chunk failed");
    tx.commit().await.expect("commit failed");
    run_id
}

async fn assert_denied(
    conn: &mut PgConnection,
    owner: &str,
    sql: &'static str,
    binds: &[&str],
    what: &str,
) {
    let err = in_owner_tx(conn, owner, sql, binds)
        .await
        .expect_err(&format!("{what} must fail"));
    assert_eq!(
        sqlstate(err),
        INSUFFICIENT_PRIVILEGE,
        "{what}: wrong SQLSTATE"
    );
}

#[tokio::test]
async fn runtime_role_is_not_superuser_and_not_table_owner() {
    let db = TestDb::create().await;
    let mut conn = db.runtime_session().await;
    let rows = run_sql(&mut conn, ROLE_ATTRIBUTES, &[])
        .await
        .expect("query failed");
    assert!(
        !rows[0].get::<bool, _>("rolsuper"),
        "runtime role is superuser"
    );
    assert!(
        !rows[0].get::<bool, _>("rolbypassrls"),
        "runtime role bypasses RLS"
    );
    assert_eq!(
        count(&mut conn, TABLE_OWNER, &[]).await,
        0,
        "runtime role owns a table"
    );
    conn.close().await.expect("close failed");
    db.drop_database().await;
}

#[tokio::test]
async fn owner_a_cannot_see_owner_b_rows() {
    let db = TestDb::create().await;
    let mut conn = db.runtime_session().await;
    let run_a = seed(&mut conn, OWNER_A).await;
    let run_b = seed(&mut conn, OWNER_B).await;

    for (owner, own, other) in [(OWNER_A, &run_a, &run_b), (OWNER_B, &run_b, &run_a)] {
        let runs = in_owner_tx(&mut conn, owner, COUNT_RUNS, &[])
            .await
            .expect("count runs");
        assert_eq!(runs[0].get::<i64, _>(0), 1, "{owner} sees runs of others");
        let chunks = in_owner_tx(&mut conn, owner, COUNT_CHUNKS, &[])
            .await
            .expect("count chunks");
        assert_eq!(
            chunks[0].get::<i64, _>(0),
            1,
            "{owner} sees chunks of others"
        );
        let own_row = in_owner_tx(&mut conn, owner, COUNT_RUNS_BY_ID, &[own])
            .await
            .expect("own");
        assert_eq!(
            own_row[0].get::<i64, _>(0),
            1,
            "{owner} cannot see its own run"
        );
        let other_row = in_owner_tx(&mut conn, owner, COUNT_RUNS_BY_ID, &[other])
            .await
            .expect("x");
        assert_eq!(
            other_row[0].get::<i64, _>(0),
            0,
            "{owner} sees a run of another owner"
        );
    }

    // Writes for another owner are refused by the RLS policy (WITH CHECK).
    let id = uuid::Uuid::now_v7().to_string();
    assert_denied(
        &mut conn,
        OWNER_A,
        INSERT_RUN,
        &[&id, OWNER_B, "x"],
        "insert run for B",
    )
    .await;
    // Rows of another owner are neither updatable nor deletable: 0 rows touched.
    let touched = in_owner_tx(&mut conn, OWNER_A, UPDATE_RUN_ALLOWED, &[&run_b])
        .await
        .expect("update of an invisible row is a no-op");
    assert!(touched.is_empty());
    conn.close().await.expect("close failed");
    db.drop_database().await;
}

#[tokio::test]
async fn session_without_owner_sees_no_rows() {
    let db = TestDb::create().await;
    let mut seeder = db.runtime_session().await;
    seed(&mut seeder, OWNER_A).await;
    seed(&mut seeder, OWNER_B).await;

    // Fresh session: `app.owner_id` was never set.
    let mut fresh = db.runtime_session().await;
    assert_eq!(
        count(&mut fresh, COUNT_RUNS, &[]).await,
        0,
        "runs visible without owner"
    );
    assert_eq!(
        count(&mut fresh, COUNT_CHUNKS, &[]).await,
        0,
        "chunks visible without owner"
    );

    // Same session after a transaction-local setting ended: the value is reset or empty.
    let runs = in_owner_tx(&mut seeder, OWNER_A, COUNT_RUNS, &[])
        .await
        .expect("count");
    assert_eq!(runs[0].get::<i64, _>(0), 1);
    assert_eq!(
        count(&mut seeder, COUNT_RUNS, &[]).await,
        0,
        "owner leaked past the transaction"
    );
    assert_eq!(
        count(&mut seeder, COUNT_CHUNKS, &[]).await,
        0,
        "owner leaked past the transaction"
    );

    // An empty owner matches nothing.
    let runs = in_owner_tx(&mut fresh, "", COUNT_RUNS, &[])
        .await
        .expect("count");
    assert_eq!(runs[0].get::<i64, _>(0), 0, "empty owner sees rows");

    // Without an owner no row can be written.
    let mut tx = fresh.begin().await.expect("begin failed");
    let id = uuid::Uuid::now_v7().to_string();
    let err = run_sql(&mut tx, INSERT_RUN, &[&id, OWNER_A, "x"])
        .await
        .expect_err("insert");
    assert_eq!(
        sqlstate(err),
        INSUFFICIENT_PRIVILEGE,
        "insert without owner"
    );
    tx.rollback().await.expect("rollback failed");

    seeder.close().await.expect("close failed");
    fresh.close().await.expect("close failed");
    db.drop_database().await;
}

#[tokio::test]
async fn run_allows_only_the_granted_column_updates() {
    let db = TestDb::create().await;
    let mut conn = db.runtime_session().await;
    let run = seed(&mut conn, OWNER_A).await;
    let other = uuid::Uuid::now_v7().to_string();

    // Allowed: state, failure_reason, ended_at, last_seq.
    in_owner_tx(&mut conn, OWNER_A, UPDATE_RUN_ALLOWED, &[&run])
        .await
        .expect("allowed update");

    // Forbidden: owner_id, prompt, created_at, id; and DELETE (no grant).
    assert_denied(
        &mut conn,
        OWNER_A,
        UPDATE_RUN_OWNER_ID,
        &[&run, OWNER_B],
        "update owner_id",
    )
    .await;
    assert_denied(
        &mut conn,
        OWNER_A,
        UPDATE_RUN_PROMPT,
        &[&run],
        "update prompt",
    )
    .await;
    assert_denied(
        &mut conn,
        OWNER_A,
        UPDATE_RUN_CREATED_AT,
        &[&run],
        "update created_at",
    )
    .await;
    assert_denied(
        &mut conn,
        OWNER_A,
        UPDATE_RUN_ID,
        &[&run, &other],
        "update id",
    )
    .await;
    assert_denied(&mut conn, OWNER_A, DELETE_RUN, &[&run], "delete run").await;
    conn.close().await.expect("close failed");
    db.drop_database().await;
}

#[tokio::test]
async fn output_chunks_are_append_only() {
    let db = TestDb::create().await;
    let mut conn = db.runtime_session().await;
    let run = seed(&mut conn, OWNER_A).await;

    assert_denied(
        &mut conn,
        OWNER_A,
        UPDATE_CHUNK_TEXT,
        &[&run],
        "update chunk text",
    )
    .await;
    assert_denied(
        &mut conn,
        OWNER_A,
        UPDATE_CHUNK_SEQ,
        &[&run],
        "update chunk seq",
    )
    .await;
    assert_denied(&mut conn, OWNER_A, DELETE_CHUNK, &[&run], "delete chunk").await;

    let chunks = in_owner_tx(&mut conn, OWNER_A, COUNT_CHUNKS, &[])
        .await
        .expect("count");
    assert_eq!(chunks[0].get::<i64, _>(0), 1, "chunk changed");
    conn.close().await.expect("close failed");
    db.drop_database().await;
}
