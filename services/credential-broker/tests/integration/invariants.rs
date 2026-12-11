//! Probe function `invariant_violations(max_pending_age_seconds)` of the `credential_broker`
//! database (spec 002, FR-022; T045).
//!
//! Source: specs/002-formal-verification/data-model.md, "InvariantProbe".
//!
//! Checks:
//! - `P-TOKEN-02`: a run with more `forwarded` records than the sum of its token limits counts
//!   once; a token with `request_count > request_limit` counts once. The table constraint
//!   blocks the second case, so the test drops the constraint first (a runtime-only seeded
//!   defect, FR-015: the probe is the defence in depth behind the constraint);
//! - `P-AUDIT-03`: a `pending` record older than the configured age counts once; a fresh one
//!   does not;
//! - the runtime role gets only `(property_id, violations)`, counts only;
//! - the function is `SECURITY DEFINER`, owned by `credential_broker_migrator`, has a pinned
//!   `search_path`, and `PUBLIC` cannot execute it.
//!
//! Setup: as `access_control.rs`. The admin user seeds the rows; the probe runs as
//! `credential_broker_runtime`. All SQL lives in `tests/integration/sql/*.sql`.

use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;

use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgRow};
use sqlx::{Column, Connection, PgConnection, Row};
use tokio::sync::Mutex;

const CREATE_DATABASE: &str = include_str!("sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("sql/drop_database.sql");
const SET_ROLE_RUNTIME: &str = include_str!("sql/set_role_runtime.sql");
const INSERT_TOKEN_FIXTURE: &str = include_str!("sql/insert_token_fixture.sql");
const SEED_AUDIT: &str = include_str!("sql/invariants_seed_audit.sql");
const DROP_REQUEST_COUNT_CHECK: &str = include_str!("sql/drop_request_count_check.sql");
const VIOLATIONS: &str = include_str!("sql/invariant_violations.sql");
const FUNCTION_ATTRIBUTES: &str = include_str!("sql/invariant_function_attributes.sql");

/// Probe properties of credential-broker, in the fixed order of the function result.
const PROPERTIES: [&str; 2] = ["P-TOKEN-02", "P-AUDIT-03"];
/// The default maximum age of a `pending` record: 15 min.
const MAX_PENDING_AGE: &str = "900";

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

struct TestDb {
    name: String,
    options: PgConnectOptions,
}

impl TestDb {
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
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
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

    async fn runtime_session(&self) -> PgConnection {
        let mut conn = self.admin_session().await;
        run_sql(&mut conn, SET_ROLE_RUNTIME, &[])
            .await
            .expect("set role");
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

/// A token hash for the tests: 32 bytes as hex, from a short prefix.
fn h(prefix: &str) -> String {
    format!("{prefix:0<64}")
}

/// A token of `run` with a request limit and count (valid for 1 h). One active token per run:
/// earlier tokens of a run are revoked.
async fn seed_token(
    admin: &mut PgConnection,
    hash: &str,
    run: &str,
    revoked: bool,
    limit: i32,
    count: i32,
) {
    run_sql(
        admin,
        INSERT_TOKEN_FIXTURE,
        &[
            &h(hash),
            run,
            "3600",
            &revoked.to_string(),
            &limit.to_string(),
            &count.to_string(),
        ],
    )
    .await
    .expect("seed token");
}

/// An audit record of `run`, `secs_ago` old, with `outcome`.
async fn seed_audit(admin: &mut PgConnection, run: &str, secs_ago: u32, outcome: &str) {
    run_sql(admin, SEED_AUDIT, &[run, &secs_ago.to_string(), outcome])
        .await
        .expect("seed audit record");
}

async fn probe(conn: &mut PgConnection, max_age: &str) -> Vec<(String, i64)> {
    let rows = run_sql(conn, VIOLATIONS, &[max_age])
        .await
        .expect("invariant_violations failed");
    rows.iter()
        .map(|r| (r.get::<String, _>(0), r.get::<i64, _>(1)))
        .collect()
}

fn counts(token: i64, audit: i64) -> Vec<(String, i64)> {
    PROPERTIES
        .iter()
        .map(|p| (*p).to_owned())
        .zip([token, audit])
        .collect()
}

/// Healthy rows: forwarded records within the token limits, final and fresh pending records.
async fn seed_healthy(admin: &mut PgConnection) {
    seed_token(admin, "aa", "run-good", false, 2, 2).await;
    seed_token(admin, "ab", "run-two-tokens", true, 1, 1).await;
    seed_token(admin, "ac", "run-two-tokens", false, 1, 1).await;
    for run in ["run-good", "run-good", "run-two-tokens", "run-two-tokens"] {
        seed_audit(admin, run, 60, "forwarded").await;
    }
    seed_audit(admin, "run-good", 5000, "upstream_error").await;
    seed_audit(admin, "run-good", 5000, "rejected_limit").await;
    seed_audit(admin, "run-good", 10, "pending").await;
}

#[tokio::test]
async fn healthy_rows_give_zero_counts_in_a_fixed_order() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    seed_healthy(&mut admin).await;
    let mut runtime = db.runtime_session().await;
    assert_eq!(probe(&mut runtime, MAX_PENDING_AGE).await, counts(0, 0));
    db.drop_database().await;
}

/// P-TOKEN-02: more `forwarded` records than the sum of the token limits of the run. A run
/// with two tokens may forward up to the sum of both limits.
#[tokio::test]
async fn forwarded_records_above_the_token_limits_count_per_run() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    seed_healthy(&mut admin).await;
    seed_token(&mut admin, "b1", "run-over", false, 1, 1).await;
    for _ in 0..2 {
        seed_audit(&mut admin, "run-over", 30, "forwarded").await;
    }
    // A forwarded record without any token also exceeds a limit sum of 0.
    seed_audit(&mut admin, "run-no-token", 30, "forwarded").await;
    let mut runtime = db.runtime_session().await;
    assert_eq!(probe(&mut runtime, MAX_PENDING_AGE).await, counts(2, 0));
    db.drop_database().await;
}

/// P-TOKEN-02, defence in depth: the constraint `run_tokens_request_count_within_limit`
/// blocks `request_count > request_limit`. Without it (runtime-only seeded defect), the probe
/// still finds the token.
#[tokio::test]
async fn token_above_its_request_limit_counts_once() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    run_sql(&mut admin, DROP_REQUEST_COUNT_CHECK, &[])
        .await
        .expect("drop the constraint");
    seed_token(&mut admin, "c1", "run-count", false, 1, 3).await;
    let mut runtime = db.runtime_session().await;
    assert_eq!(probe(&mut runtime, MAX_PENDING_AGE).await, counts(1, 0));
    db.drop_database().await;
}

/// P-AUDIT-03: a `pending` record older than the configured age.
#[tokio::test]
async fn old_pending_record_counts() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    seed_healthy(&mut admin).await;
    seed_audit(&mut admin, "run-stuck", 1000, "pending").await;
    let mut runtime = db.runtime_session().await;
    assert_eq!(probe(&mut runtime, MAX_PENDING_AGE).await, counts(0, 1));
    // A larger maximum age: the same record is not old yet.
    assert_eq!(probe(&mut runtime, "1800").await, counts(0, 0));
    db.drop_database().await;
}

/// The runtime role gets two columns with counts only. It still cannot read the tables.
#[tokio::test]
async fn runtime_role_gets_counts_only() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    seed_audit(&mut admin, "run-secret-id", 1000, "pending").await;
    let mut runtime = db.runtime_session().await;
    let rows = run_sql(&mut runtime, VIOLATIONS, &[MAX_PENDING_AGE])
        .await
        .expect("probe");
    let names: Vec<&str> = rows[0].columns().iter().map(|c| c.name()).collect();
    assert_eq!(names, ["property_id", "violations"]);
    for row in &rows {
        let property = row.get::<String, _>(0);
        assert!(PROPERTIES.contains(&property.as_str()), "{property}");
        assert!(!property.contains("run-secret-id"));
    }
    db.drop_database().await;
}

/// Hardening (data-model.md "InvariantProbe").
#[tokio::test]
async fn function_is_hardened() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    let rows = run_sql(&mut admin, FUNCTION_ATTRIBUTES, &[])
        .await
        .expect("attributes");
    assert_eq!(rows.len(), 1, "one function invariant_violations");
    let row = &rows[0];
    assert!(row.get::<bool, _>("definer"), "SECURITY DEFINER");
    assert_eq!(row.get::<String, _>("owner"), "credential_broker_migrator");
    assert_eq!(
        row.get::<String, _>("config"),
        "search_path=pg_catalog, public"
    );
    let acl = row.get::<String, _>("acl");
    let entries: Vec<&str> = acl.split(',').collect();
    assert!(
        !entries.iter().any(|e| e.starts_with('=')),
        "PUBLIC can execute: {acl}"
    );
    assert!(
        entries
            .iter()
            .any(|e| e.starts_with("credential_broker_runtime=X")),
        "runtime role cannot execute: {acl}"
    );
    db.drop_database().await;
}
