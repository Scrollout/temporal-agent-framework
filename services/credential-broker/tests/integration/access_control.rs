//! Access tests for the `credential_broker` database.
//!
//! Source: specs/001-tracer-bullet/data-model.md, section "Data ownership and access control"
//! (roles per database, column-level security, Tests), and contracts/internal-contracts.md
//! section 3 (token check: exists, not expired, not revoked, under the request limit).
//!
//! Checks, as role `credential_broker_runtime`:
//! - the role is not superuser, has no BYPASSRLS and owns no table;
//! - `SELECT token_hash` and `SELECT *` on `run_tokens` fail with SQLSTATE 42501;
//! - the `SECURITY DEFINER` function `consume_run_token(bytea) RETURNS TABLE (outcome text, run_id text)` works for the
//!   runtime role and returns exactly one row `(outcome, run_id)`: ok (counted once), rejected_limit (run_id, no change) or rejected_token (NULL run_id, no change);
//! - `run_tokens`: INSERT works; UPDATE of `revoked_at` works; UPDATE of any other column
//!   (including `request_count`) and DELETE fail with 42501; `token_hash` must be 32 bytes;
//! - `credential_use_records` is insert-only: INSERT works; SELECT, UPDATE, DELETE and TRUNCATE
//!   fail with 42501;
//! - the `SECURITY DEFINER` functions `begin_credential_use(run_id text) RETURNS integer` and
//!   `complete_credential_use(id integer, upstream_status integer, outcome text) RETURNS boolean`
//!   work for the runtime role (T176): begin writes a `pending` record; complete sets the final
//!   outcome of a `pending` record once, and changes no other record.
//!
//! Assumptions for the migrations (T025), because data-model.md does not fix them:
//! - tables `run_tokens` and `credential_use_records`; columns as in data-model.md
//!   (`id` of the audit table is generated; `outcome` accepts the literal 'forwarded');
//! - function `consume_run_token(token_hash bytea) RETURNS TABLE (outcome text, run_id text)`, executable by the runtime role;
//! - the runtime role has USAGE on the audit id sequence, so the INSERT works.
//!
//! Setup: each test creates a throwaway database on the server named by
//! `CREDENTIAL_BROKER_TEST_DATABASE_URL` (superuser URL; no default), applies the SQL files in
//! `migrations/`, then runs `SET ROLE credential_broker_runtime`. Until T025 lands these tests
//! fail.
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
const ROLE_ATTRIBUTES: &str = include_str!("sql/role_attributes.sql");
const TABLE_OWNER: &str = include_str!("sql/table_owner_is_current_user.sql");
const INSERT_TOKEN_FIXTURE: &str = include_str!("sql/insert_token_fixture.sql");
const INSERT_TOKEN_RUNTIME: &str = include_str!("sql/insert_token_runtime.sql");
const SELECT_TOKEN_HASH: &str = include_str!("sql/select_token_hash.sql");
const SELECT_TOKEN_STAR: &str = include_str!("sql/select_token_star.sql");
const TOKEN_HASH_PRIVILEGE: &str = include_str!("sql/token_hash_select_privilege.sql");
const CONSUME_RUN_TOKEN: &str = include_str!("sql/consume_run_token.sql");
const CONSUME_IS_DEFINER: &str = include_str!("sql/consume_run_token_is_definer.sql");
const UPDATE_TOKEN_ALLOWED: &str = include_str!("sql/update_token_allowed_columns.sql");
const TOKEN_REQUEST_COUNT: &str = include_str!("sql/token_request_count.sql");
const UPDATE_TOKEN_REQUEST_COUNT: &str = include_str!("sql/update_token_request_count.sql");
const INSERT_TOKEN_SHORT_HASH: &str = include_str!("sql/insert_token_short_hash.sql");
const INSERT_TOKEN_LIMIT: &str = include_str!("sql/insert_token_limit.sql");
const UPDATE_TOKEN_HASH: &str = include_str!("sql/update_token_hash.sql");
const UPDATE_TOKEN_RUN_ID: &str = include_str!("sql/update_token_run_id.sql");
const UPDATE_TOKEN_EXPIRES_AT: &str = include_str!("sql/update_token_expires_at.sql");
const UPDATE_TOKEN_LIMIT: &str = include_str!("sql/update_token_request_limit.sql");
const DELETE_TOKENS: &str = include_str!("sql/delete_tokens.sql");
const COUNT_TOKENS: &str = include_str!("sql/count_tokens.sql");
const INSERT_AUDIT: &str = include_str!("sql/insert_audit.sql");
const UPDATE_AUDIT: &str = include_str!("sql/update_audit.sql");
const UPDATE_AUDIT_STATUS: &str = include_str!("sql/update_audit_status.sql");
const DELETE_AUDIT: &str = include_str!("sql/delete_audit.sql");
const TRUNCATE_AUDIT: &str = include_str!("sql/truncate_audit.sql");
const COUNT_AUDIT: &str = include_str!("sql/count_audit.sql");
const BEGIN_USE: &str = include_str!("sql/begin_credential_use.sql");
const COMPLETE_USE: &str = include_str!("sql/complete_credential_use.sql");
const USE_FUNCTIONS_ARE_DEFINER: &str = include_str!("sql/audit_use_functions_are_definer.sql");
const AUDIT_ROWS: &str = include_str!("sql/audit_rows.sql");

const INSUFFICIENT_PRIVILEGE: &str = "42501";
const CHECK_VIOLATION: &str = "23514";

/// A token hash for the tests: 32 bytes (SHA-256 length) as hex, from a short prefix.
fn h(prefix: &str) -> String {
    format!("{prefix:0<64}")
}

/// Roles are cluster-wide. Setup runs one test at a time so migrations do not race.
static SETUP_LOCK: Mutex<()> = Mutex::const_new(());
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
        let name = format!("credential_broker_test_{}", uuid::Uuid::now_v7().simple());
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
            .expect("cannot read services/credential-broker/migrations (written in T025)");
        migrator
            .run(&mut migrated)
            .await
            .expect("migrations failed");
        migrated.close().await.expect("close failed");
        conn.close().await.expect("close failed");
        Self { name, options }
    }

    /// New session as the admin (superuser) user, for fixtures and checks.
    async fn admin_session(&self) -> PgConnection {
        PgConnection::connect_with(&self.options)
            .await
            .expect("cannot connect")
    }

    /// New session as `credential_broker_runtime`.
    async fn runtime_session(&self) -> PgConnection {
        let mut conn = self.admin_session().await;
        run_sql(&mut conn, SET_ROLE_RUNTIME, &[])
            .await
            .expect("role credential_broker_runtime is missing (created by T025)");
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

async fn assert_denied(conn: &mut PgConnection, sql: &'static str, binds: &[&str], what: &str) {
    let err = run_sql(conn, sql, binds)
        .await
        .expect_err(&format!("{what} must fail"));
    assert_eq!(
        sqlstate(err),
        INSUFFICIENT_PRIVILEGE,
        "{what}: wrong SQLSTATE"
    );
}

/// Inserts a token fixture as admin. `expires_in_secs` may be negative (already expired).
async fn fixture(
    admin: &mut PgConnection,
    hash_hex: &str,
    run_id: &str,
    expires_in_secs: i32,
    revoked: bool,
    limit: i32,
    used: i32,
) {
    run_sql(
        admin,
        INSERT_TOKEN_FIXTURE,
        &[
            &h(hash_hex),
            run_id,
            &expires_in_secs.to_string(),
            if revoked { "true" } else { "false" },
            &limit.to_string(),
            &used.to_string(),
        ],
    )
    .await
    .expect("insert token fixture failed");
}

/// Result of `consume_run_token`: `(outcome, run_id)`. Exactly two columns, exactly one row.
async fn consume(conn: &mut PgConnection, hash_hex: &str) -> (String, Option<String>) {
    let rows = run_sql(conn, CONSUME_RUN_TOKEN, &[&h(hash_hex)])
        .await
        .expect("consume_run_token failed for the runtime role");
    assert_eq!(rows.len(), 1, "the check returns exactly one row");
    assert_eq!(rows[0].len(), 2, "the check returns (outcome, run_id) only");
    (rows[0].get("outcome"), rows[0].get("run_id"))
}

/// `consume` and compare with the expected `(outcome, run_id)`.
async fn assert_consume(
    conn: &mut PgConnection,
    hash_hex: &str,
    outcome: &str,
    run_id: Option<&str>,
    what: &str,
) {
    let got = consume(conn, hash_hex).await;
    assert_eq!(
        got,
        (outcome.to_string(), run_id.map(str::to_string)),
        "{what}"
    );
}

/// `request_count` of a token, read as admin.
async fn used(admin: &mut PgConnection, hash_hex: &str) -> i64 {
    let rows = run_sql(admin, TOKEN_REQUEST_COUNT, &[&h(hash_hex)])
        .await
        .expect("count query failed");
    rows[0].get::<i64, _>(0)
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
async fn runtime_role_cannot_read_token_hash() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    fixture(&mut admin, "aa11", "run-1", 3600, false, 10, 0).await;

    let mut conn = db.runtime_session().await;
    assert_denied(&mut conn, SELECT_TOKEN_HASH, &[], "select token_hash").await;
    assert_denied(
        &mut conn,
        SELECT_TOKEN_STAR,
        &[],
        "select star on run_tokens",
    )
    .await;
    let rows = run_sql(&mut conn, TOKEN_HASH_PRIVILEGE, &[])
        .await
        .expect("privilege query failed");
    assert!(
        !rows[0].get::<bool, _>(0),
        "runtime role holds SELECT on token_hash"
    );

    conn.close().await.expect("close failed");
    admin.close().await.expect("close failed");
    db.drop_database().await;
}

#[tokio::test]
async fn token_check_function_works_for_runtime_role() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    fixture(&mut admin, "aa01", "run-valid", 3600, false, 10, 0).await;
    fixture(&mut admin, "aa02", "run-expired", -60, false, 10, 0).await;
    fixture(&mut admin, "aa03", "run-revoked", 3600, true, 10, 0).await;
    fixture(&mut admin, "aa04", "run-limit", 3600, false, 10, 10).await;

    let mut conn = db.runtime_session().await;
    assert_eq!(
        count(&mut conn, CONSUME_IS_DEFINER, &[]).await,
        1,
        "consume_run_token is not SECURITY DEFINER"
    );
    assert_consume(&mut conn, "aa01", "ok", Some("run-valid"), "valid token").await;
    assert_eq!(
        used(&mut admin, "aa01").await,
        1,
        "valid token is counted once"
    );
    for (hash, outcome, run_id, what) in [
        ("aa02", "rejected_token", None, "expired token"),
        ("aa03", "rejected_token", None, "revoked token"),
        (
            "aa04",
            "rejected_limit",
            Some("run-limit"),
            "token at limit",
        ),
    ] {
        let before = used(&mut admin, hash).await;
        assert_consume(&mut conn, hash, outcome, run_id, what).await;
        assert_eq!(used(&mut admin, hash).await, before, "{what} was counted");
    }
    assert_consume(&mut conn, "ffff", "rejected_token", None, "unknown token").await;

    conn.close().await.expect("close failed");
    admin.close().await.expect("close failed");
    db.drop_database().await;
}

#[tokio::test]
async fn run_tokens_allow_only_the_granted_writes() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    let mut conn = db.runtime_session().await;

    run_sql(&mut conn, INSERT_TOKEN_RUNTIME, &[&h("bb01"), "run-1"])
        .await
        .expect("insert token");
    assert_eq!(count(&mut admin, COUNT_TOKENS, &[]).await, 1);
    assert_consume(&mut conn, "bb01", "ok", Some("run-1"), "inserted token").await;
    assert_eq!(used(&mut admin, "bb01").await, 1);

    // Allowed: revoked_at.
    run_sql(&mut conn, UPDATE_TOKEN_ALLOWED, &[])
        .await
        .expect("allowed update");
    assert_consume(
        &mut conn,
        "bb01",
        "rejected_token",
        None,
        "revoked token is still valid",
    )
    .await;

    // Forbidden: every other column (request_count only changes through the function),
    // and DELETE (no grant).
    assert_denied(
        &mut conn,
        UPDATE_TOKEN_REQUEST_COUNT,
        &[],
        "update request_count",
    )
    .await;
    assert_denied(&mut conn, UPDATE_TOKEN_HASH, &[], "update token_hash").await;
    assert_denied(&mut conn, UPDATE_TOKEN_RUN_ID, &[], "update run_id").await;
    assert_denied(&mut conn, UPDATE_TOKEN_EXPIRES_AT, &[], "update expires_at").await;
    assert_denied(&mut conn, UPDATE_TOKEN_LIMIT, &[], "update request_limit").await;
    assert_denied(&mut conn, DELETE_TOKENS, &[], "delete token").await;
    assert_eq!(count(&mut admin, COUNT_TOKENS, &[]).await, 1, "token lost");

    conn.close().await.expect("close failed");
    admin.close().await.expect("close failed");
    db.drop_database().await;
}

#[tokio::test]
async fn audit_is_insert_only() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    let mut conn = db.runtime_session().await;

    run_sql(&mut conn, INSERT_AUDIT, &["run-1"])
        .await
        .expect("insert audit record");
    assert_eq!(count(&mut admin, COUNT_AUDIT, &[]).await, 1);

    assert_denied(&mut conn, UPDATE_AUDIT, &[], "update audit outcome").await;
    assert_denied(&mut conn, UPDATE_AUDIT_STATUS, &[], "update audit status").await;
    assert_denied(&mut conn, DELETE_AUDIT, &[], "delete audit").await;
    assert_denied(&mut conn, TRUNCATE_AUDIT, &[], "truncate audit").await;
    // data-model.md grants INSERT only, so no SELECT either.
    assert_denied(&mut conn, COUNT_AUDIT, &[], "select audit").await;
    assert_eq!(
        count(&mut admin, COUNT_AUDIT, &[]).await,
        1,
        "audit changed"
    );

    conn.close().await.expect("close failed");
    admin.close().await.expect("close failed");
    db.drop_database().await;
}

/// `(run_id, upstream_status, outcome)` of all audit rows in insert order, read as admin.
async fn audit_rows(admin: &mut PgConnection) -> Vec<(String, Option<i32>, String)> {
    run_sql(admin, AUDIT_ROWS, &[])
        .await
        .expect("audit query failed")
        .iter()
        .map(|r| (r.get("run_id"), r.get("upstream_status"), r.get("outcome")))
        .collect()
}

/// `complete_credential_use` as the runtime role; true if a `pending` record changed.
async fn complete(conn: &mut PgConnection, id: i32, status: i32, outcome: &str) -> bool {
    let rows = run_sql(
        conn,
        COMPLETE_USE,
        &[&id.to_string(), &status.to_string(), outcome],
    )
    .await
    .expect("complete_credential_use failed for the runtime role");
    rows[0].get::<bool, _>("done")
}

#[tokio::test]
async fn audit_use_functions_record_before_and_complete_once() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    let mut conn = db.runtime_session().await;
    assert_eq!(
        count(&mut conn, USE_FUNCTIONS_ARE_DEFINER, &[]).await,
        2,
        "begin_credential_use and complete_credential_use are not both SECURITY DEFINER"
    );

    let id: i32 = run_sql(&mut conn, BEGIN_USE, &["run-1"])
        .await
        .expect("begin_credential_use failed for the runtime role")[0]
        .get("id");
    assert_eq!(
        audit_rows(&mut admin).await,
        vec![("run-1".to_string(), None, "pending".to_string())]
    );
    assert!(
        complete(&mut conn, id, 200, "forwarded").await,
        "pending record not completed"
    );
    // Once only: a completed record keeps its outcome.
    assert!(
        !complete(&mut conn, id, 500, "upstream_error").await,
        "completed twice"
    );
    // A record written with an outcome is never changed.
    run_sql(&mut conn, INSERT_AUDIT, &["run-2"])
        .await
        .expect("insert audit record");
    let other = id + 1;
    assert!(
        !complete(&mut conn, other, 500, "upstream_error").await,
        "final record changed"
    );
    // Only final proxy outcomes: not `pending`, not a rejection.
    let id3: i32 = run_sql(&mut conn, BEGIN_USE, &["run-3"])
        .await
        .expect("begin")[0]
        .get("id");
    for outcome in ["pending", "rejected_token", "rejected_limit"] {
        assert!(
            !complete(&mut conn, id3, 200, outcome).await,
            "{outcome} accepted"
        );
    }
    assert_eq!(
        audit_rows(&mut admin).await,
        vec![
            ("run-1".to_string(), Some(200), "forwarded".to_string()),
            ("run-2".to_string(), Some(200), "forwarded".to_string()),
            ("run-3".to_string(), None, "pending".to_string()),
        ]
    );
    // Direct changes stay denied.
    assert_denied(&mut conn, UPDATE_AUDIT, &[], "update audit outcome").await;

    conn.close().await.expect("close failed");
    admin.close().await.expect("close failed");
    db.drop_database().await;
}

#[tokio::test]
async fn token_hash_must_be_32_bytes() {
    let db = TestDb::create().await;
    let mut conn = db.runtime_session().await;
    // 16 bytes (32 hex chars): not a SHA-256 digest.
    let err = run_sql(
        &mut conn,
        INSERT_TOKEN_SHORT_HASH,
        &["ab".repeat(16).as_str()],
    )
    .await
    .expect_err("16-byte hash must fail");
    assert_eq!(sqlstate(err), CHECK_VIOLATION, "wrong SQLSTATE");
    conn.close().await.expect("close failed");
    db.drop_database().await;
}

#[tokio::test]
async fn limit_is_strict() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    fixture(&mut admin, "cc01", "run-strict", 3600, false, 2, 0).await;
    let mut conn = db.runtime_session().await;
    assert_consume(&mut conn, "cc01", "ok", Some("run-strict"), "first request").await;
    assert_consume(
        &mut conn,
        "cc01",
        "ok",
        Some("run-strict"),
        "second request",
    )
    .await;
    assert_consume(
        &mut conn,
        "cc01",
        "rejected_limit",
        Some("run-strict"),
        "third request",
    )
    .await;
    assert_eq!(used(&mut admin, "cc01").await, 2);
    conn.close().await.expect("close failed");
    admin.close().await.expect("close failed");
    db.drop_database().await;
}

#[tokio::test]
async fn limit_is_strict_under_concurrency() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    run_sql(
        &mut admin,
        INSERT_TOKEN_LIMIT,
        &[&h("dd01"), "run-parallel", "3"],
    )
    .await
    .expect("insert token");

    let mut sessions = Vec::new();
    for _ in 0..10 {
        sessions.push(db.runtime_session().await);
    }
    let mut tasks = Vec::new();
    for mut conn in sessions {
        tasks.push(tokio::spawn(async move {
            let result = consume(&mut conn, "dd01").await;
            conn.close().await.expect("close failed");
            result
        }));
    }
    let (mut granted, mut limited) = (0, 0);
    for task in tasks {
        match task.await.expect("task failed") {
            (outcome, Some(run_id)) if outcome == "ok" && run_id == "run-parallel" => granted += 1,
            (outcome, Some(run_id)) if outcome == "rejected_limit" && run_id == "run-parallel" => {
                limited += 1
            }
            other => panic!("unexpected result: {other:?}"),
        }
    }
    assert_eq!(granted, 3, "exactly the limit is granted");
    assert_eq!(limited, 7, "all other requests are rejected_limit");
    assert_eq!(used(&mut admin, "dd01").await, 3);
    admin.close().await.expect("close failed");
    db.drop_database().await;
}
