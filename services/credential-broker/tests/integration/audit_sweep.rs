//! Audit sweeper (spec 002, T095; P-AUDIT-03): the broker step that ends `pending` audit records
//! older than the configured age.
//!
//! Source: specs/001-tracer-bullet/data-model.md ("CredentialUseRecord") and
//! services/credential-broker/verification/run_tokens.qnt (`sweep`, `P_AUDIT_03`).
//!
//! Checks:
//! - `end_stale_credential_uses(min_age_seconds)` sets each `pending` record older than the age
//!   to `unknown_result` and returns the count; a fresh `pending` record and a final record do
//!   not change (P-AUDIT-02);
//! - a late completion of a swept record changes nothing (P-AUDIT-02);
//! - after a sweep, the probe counts no old `pending` record (P-AUDIT-03);
//! - the function is `SECURITY DEFINER`, owned by `credential_broker_migrator`, has a pinned
//!   `search_path`, and `PUBLIC` cannot execute it;
//! - [`Sweeper`]: one sweep ends the old records and counts them in the metric; the timer sweeps
//!   at startup and stops on shutdown; a missing right gives `permission_denied`.
//!
//! Setup: as `invariants.rs`. All SQL lives in `tests/integration/sql/*.sql`.

use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;
use std::time::Duration;

use credential_broker::sweep::{
    ENDED_OUTCOME, METRIC_SWEEP_ENDED, SweepConfig, SweepFailure, Sweeper,
};
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgRow};
use sqlx::{Connection, PgConnection, PgPool, Row};
use tokio::sync::{Mutex, watch};

const CREATE_DATABASE: &str = include_str!("sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("sql/drop_database.sql");
const SET_ROLE_RUNTIME: &str = include_str!("sql/set_role_runtime.sql");
const SEED_AUDIT: &str = include_str!("sql/invariants_seed_audit.sql");
const VIOLATIONS: &str = include_str!("sql/invariant_violations.sql");
const AUDIT_ROWS: &str = include_str!("sql/audit_rows.sql");
const COMPLETE: &str = include_str!("sql/complete_credential_use.sql");
const END_STALE: &str = include_str!("sql/end_stale_credential_uses.sql");
const END_STALE_ATTRIBUTES: &str = include_str!("sql/end_stale_function_attributes.sql");
const REVOKE_END_STALE: &str = include_str!("sql/revoke_end_stale_execute.sql");
const RECORD_ID: &str = include_str!("sql/audit_record_id.sql");

/// The default maximum age of a `pending` record (15 min), and the sweep age of the default
/// interval (60 s) and deadline (5 s): 900 - 60 - 5.
const MAX_PENDING_AGE: &str = "900";
const MIN_AGE: Duration = Duration::from_secs(835);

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

    async fn runtime_pool(&self) -> PgPool {
        PgPoolOptions::new()
            .max_connections(2)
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

/// An audit record of `run`, `secs_ago` old, with `outcome`.
async fn seed_audit(admin: &mut PgConnection, run: &str, secs_ago: u32, outcome: &str) {
    run_sql(admin, SEED_AUDIT, &[run, &secs_ago.to_string(), outcome])
        .await
        .expect("seed audit record");
}

/// The records as (run_id, outcome), in id order.
async fn outcomes(admin: &mut PgConnection) -> Vec<(String, String)> {
    run_sql(admin, AUDIT_ROWS, &[])
        .await
        .expect("audit rows")
        .iter()
        .map(|r| (r.get("run_id"), r.get("outcome")))
        .collect()
}

/// One old pending record, one fresh pending record, and old final records.
async fn seed_mixed(admin: &mut PgConnection) {
    seed_audit(admin, "run-stuck", 1000, "pending").await;
    seed_audit(admin, "run-live", 10, "pending").await;
    seed_audit(admin, "run-done", 1000, "forwarded").await;
    seed_audit(admin, "run-failed", 1000, "upstream_error").await;
    seed_audit(admin, "run-rejected", 1000, "rejected_token").await;
}

fn expected_after_sweep() -> Vec<(String, String)> {
    [
        ("run-stuck", ENDED_OUTCOME),
        ("run-live", "pending"),
        ("run-done", "forwarded"),
        ("run-failed", "upstream_error"),
        ("run-rejected", "rejected_token"),
    ]
    .into_iter()
    .map(|(r, o)| (r.to_owned(), o.to_owned()))
    .collect()
}

async fn end_stale(conn: &mut PgConnection, min_age_secs: u64) -> i64 {
    let rows = run_sql(conn, END_STALE, &[&min_age_secs.to_string()])
        .await
        .expect("end_stale_credential_uses");
    rows[0].get::<i64, _>("ended")
}

/// The P-AUDIT-03 count of the probe.
async fn old_pending(conn: &mut PgConnection) -> i64 {
    let rows = run_sql(conn, VIOLATIONS, &[MAX_PENDING_AGE])
        .await
        .expect("invariant_violations");
    rows.iter()
        .find(|r| r.get::<String, _>(0) == "P-AUDIT-03")
        .map(|r| r.get::<i64, _>(1))
        .expect("P-AUDIT-03 row")
}

#[tokio::test]
async fn the_function_ends_only_old_pending_records() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    seed_mixed(&mut admin).await;
    let mut runtime = db.runtime_session().await;
    assert_eq!(old_pending(&mut runtime).await, 1);
    assert_eq!(end_stale(&mut runtime, MIN_AGE.as_secs()).await, 1);
    assert_eq!(outcomes(&mut admin).await, expected_after_sweep());
    assert_eq!(
        old_pending(&mut runtime).await,
        0,
        "P-AUDIT-03 after a sweep"
    );
    // A second sweep finds nothing: the step is idempotent.
    assert_eq!(end_stale(&mut runtime, MIN_AGE.as_secs()).await, 0);
    assert_eq!(outcomes(&mut admin).await, expected_after_sweep());
    db.drop_database().await;
}

/// P-AUDIT-02: the proxy completes a record after the sweep ended it; the outcome stays.
#[tokio::test]
async fn a_late_completion_does_not_change_a_swept_record() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    seed_audit(&mut admin, "run-late", 1000, "pending").await;
    let id: i32 = run_sql(&mut admin, RECORD_ID, &["run-late"])
        .await
        .expect("id")[0]
        .get("id");
    let mut runtime = db.runtime_session().await;
    assert_eq!(end_stale(&mut runtime, MIN_AGE.as_secs()).await, 1);
    let mut query = sqlx::query(COMPLETE); // sql-check: allow loads text of a reviewed .sql file via include_str!
    query = query.bind(id).bind(200_i32).bind("forwarded");
    let done: bool = query
        .fetch_one(&mut runtime)
        .await
        .expect("complete")
        .get("done");
    assert!(!done, "complete_credential_use changed a swept record");
    assert_eq!(
        outcomes(&mut admin).await,
        [("run-late".to_owned(), ENDED_OUTCOME.to_owned())]
    );
    db.drop_database().await;
}

/// Hardening, as `invariant_violations` (data-model.md "InvariantProbe").
#[tokio::test]
async fn the_function_is_hardened() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    let rows = run_sql(&mut admin, END_STALE_ATTRIBUTES, &[])
        .await
        .expect("attributes");
    assert_eq!(rows.len(), 1, "one function end_stale_credential_uses");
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

/// The default settings: 60 s interval, so the sweep age is 900 - 60 - 5 s.
fn config() -> SweepConfig {
    SweepConfig::new(Duration::from_secs(900), Duration::from_secs(60)).expect("valid settings")
}

struct Metrics {
    exporter: opentelemetry_sdk::metrics::InMemoryMetricExporter,
    provider: opentelemetry_sdk::metrics::SdkMeterProvider,
}

impl Metrics {
    fn new() -> Self {
        use opentelemetry_sdk::metrics::{
            InMemoryMetricExporter, PeriodicReader, SdkMeterProvider,
        };
        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_reader(PeriodicReader::builder(exporter.clone()).build())
            .build();
        Self { exporter, provider }
    }

    fn meter(&self) -> telemetry::RedactingMeter {
        telemetry::RedactingMeter::new(opentelemetry::metrics::MeterProvider::meter(
            &self.provider,
            "test",
        ))
    }

    /// The sum of the ended counter.
    fn ended(&self) -> u64 {
        use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
        self.provider.force_flush().expect("flush");
        let mut total = 0;
        for rm in self.exporter.get_finished_metrics().expect("metrics") {
            for scope in rm.scope_metrics() {
                for metric in scope.metrics() {
                    if metric.name() != METRIC_SWEEP_ENDED {
                        continue;
                    }
                    if let AggregatedMetrics::U64(MetricData::Sum(sum)) = metric.data() {
                        total = sum.data_points().map(|p| p.value()).sum();
                    }
                }
            }
        }
        total
    }
}

#[tokio::test]
async fn one_sweep_ends_the_old_records_and_counts_them() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    seed_mixed(&mut admin).await;
    let metrics = Metrics::new();
    let sweeper = Sweeper::new(db.runtime_pool().await, config(), &metrics.meter());
    assert_eq!(sweeper.run_once().await, Ok(1));
    assert_eq!(outcomes(&mut admin).await, expected_after_sweep());
    assert_eq!(sweeper.run_once().await, Ok(0));
    assert_eq!(metrics.ended(), 1);
    db.drop_database().await;
}

#[tokio::test]
async fn the_timer_sweeps_at_startup_and_stops_on_shutdown() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    seed_mixed(&mut admin).await;
    let metrics = Metrics::new();
    let sweeper = Sweeper::new(db.runtime_pool().await, config(), &metrics.meter());
    let (stop, rx) = watch::channel(false);
    let timer = tokio::spawn(sweeper.run(rx));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while outcomes(&mut admin).await != expected_after_sweep() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "no sweep at startup"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), timer)
        .await
        .expect("the timer stops on shutdown")
        .expect("join");
    db.drop_database().await;
}

#[tokio::test]
async fn a_missing_right_gives_permission_denied() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    seed_mixed(&mut admin).await;
    run_sql(&mut admin, REVOKE_END_STALE, &[])
        .await
        .expect("revoke");
    let metrics = Metrics::new();
    let sweeper = Sweeper::new(db.runtime_pool().await, config(), &metrics.meter());
    let failure = sweeper.run_once().await.expect_err("no right");
    assert_eq!(failure, SweepFailure::PermissionDenied);
    assert_eq!(failure.code(), "permission_denied");
    assert_eq!(outcomes(&mut admin).await[0].1, "pending");
    db.drop_database().await;
}

#[tokio::test]
async fn an_unreachable_database_gives_database_unavailable() {
    // A port with no server: the pool connects lazily and fails within the deadline.
    let options = PgConnectOptions::new()
        .host("127.0.0.1")
        .port(1)
        .username("none");
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(10))
        .connect_lazy_with(options);
    let metrics = Metrics::new();
    let sweeper = Sweeper::new(pool, config(), &metrics.meter());
    let started = std::time::Instant::now();
    let failure = sweeper.run_once().await.expect_err("no database");
    assert_eq!(failure.code(), "database_unavailable");
    assert!(started.elapsed() < Duration::from_secs(7), "deadline");
}
