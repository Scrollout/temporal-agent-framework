//! Probe function `invariant_violations(max_running, max_run_age_seconds)` of the `control_api`
//! database (spec 002, FR-022; T044).
//!
//! Source: specs/002-formal-verification/data-model.md, "InvariantProbe" (`property_id`,
//! `violations`, hardening, the ADR-0017 exception).
//!
//! Checks:
//! - a seeded bad row per probe property gives a count of 1 for that property and 0 for the
//!   others (`P-LIMIT-01`, `P-CHUNK-01`, `P-CHUNK-02`, `P-REC-01`);
//! - the runtime role sees only the columns `(property_id, violations)`, in a fixed order;
//! - a session without `app.owner_id` still gets the counts (the function reads across owners);
//! - no result value holds an owner, a run id, or a prompt;
//! - the function is `SECURITY DEFINER`, owned by `control_api_migrator`, has a pinned
//!   `search_path`, and `PUBLIC` cannot execute it.
//!
//! Setup: as `access_control.rs`. The admin user (superuser) seeds the rows; the probe runs as
//! `control_api_runtime`. All SQL lives in `tests/integration/sql/*.sql`.

use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;
use std::time::Duration;

use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgRow};
use sqlx::{Column, Connection, PgConnection, Row};
use tokio::sync::Mutex;

const CREATE_DATABASE: &str = include_str!("sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("sql/drop_database.sql");
const SET_ROLE_RUNTIME: &str = include_str!("sql/set_role_runtime.sql");
const SET_OWNER: &str = include_str!("sql/set_owner.sql");
const SEED_RUN: &str = include_str!("sql/invariants_seed_run.sql");
const SEED_CHUNK: &str = include_str!("sql/invariants_seed_chunk.sql");
const VIOLATIONS: &str = include_str!("sql/invariant_violations.sql");
const FUNCTION_ATTRIBUTES: &str = include_str!("sql/invariant_function_attributes.sql");
const CHUNKS_AFTER_RUN_END: &str = include_str!("sql/chunks_after_run_end.sql");
// The store queries, unchanged, so the race test runs the SQL of the service.
const APPEND_CHUNKS: &str = include_str!("../../queries/chunks/append.sql");
const SET_FINAL_STATE: &str = include_str!("../../queries/runs/set_final_state.sql");

/// Probe properties of control-api, in the fixed order of the function result.
const PROPERTIES: [&str; 4] = ["P-LIMIT-01", "P-CHUNK-01", "P-CHUNK-02", "P-REC-01"];
/// Arguments that no good seed reaches: 100 running runs, 90 min run age.
const MAX_RUNNING: &str = "100";
const MAX_RUN_AGE: &str = "5400";
const OWNER_A: &str = "owner-a";
const OWNER_B: &str = "owner-b";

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

struct TestDb {
    name: String,
    options: PgConnectOptions,
}

impl TestDb {
    async fn create() -> Self {
        let name = format!("control_api_test_{}", uuid::Uuid::now_v7().simple());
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

    /// Superuser session in the test database: seeds rows past RLS.
    async fn admin_session(&self) -> PgConnection {
        PgConnection::connect_with(&self.options)
            .await
            .expect("cannot connect")
    }

    /// Session as `control_api_runtime`, with no `app.owner_id`.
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

/// A seeded run: state, age in seconds, seconds since its end (final states only), last_seq.
struct Run<'a> {
    owner: &'a str,
    state: &'a str,
    age_secs: u32,
    ended_secs_ago: u32,
    last_seq: i32,
}

impl Run<'_> {
    async fn seed(&self, admin: &mut PgConnection) -> String {
        let id = uuid::Uuid::now_v7().to_string();
        run_sql(
            admin,
            SEED_RUN,
            &[
                &id,
                self.owner,
                self.state,
                &self.age_secs.to_string(),
                &self.ended_secs_ago.to_string(),
                &self.last_seq.to_string(),
            ],
        )
        .await
        .expect("seed run");
        id
    }
}

async fn seed_chunk(admin: &mut PgConnection, run: &str, owner: &str, seq: i32, secs_ago: u32) {
    run_sql(
        admin,
        SEED_CHUNK,
        &[run, owner, &seq.to_string(), &secs_ago.to_string()],
    )
    .await
    .expect("seed chunk");
}

/// A healthy finished run with `chunks` chunks, all stored before its end.
async fn seed_good_run(admin: &mut PgConnection, owner: &str, chunks: i32) -> String {
    let id = Run {
        owner,
        state: "completed",
        age_secs: 600,
        ended_secs_ago: 60,
        last_seq: chunks,
    }
    .seed(admin)
    .await;
    for seq in 1..=chunks {
        seed_chunk(admin, &id, owner, seq, 120).await;
    }
    id
}

/// Calls the probe function. Returns `(property_id, violations)` rows in result order.
async fn probe(conn: &mut PgConnection, max_running: &str, max_age: &str) -> Vec<(String, i64)> {
    let rows = run_sql(conn, VIOLATIONS, &[max_running, max_age])
        .await
        .expect("invariant_violations failed");
    rows.iter()
        .map(|r| (r.get::<String, _>(0), r.get::<i64, _>(1)))
        .collect()
}

/// Counts per property, with `property` at 1 and every other property at 0.
fn only(property: &str) -> Vec<(String, i64)> {
    PROPERTIES
        .iter()
        .map(|p| ((*p).to_owned(), i64::from(*p == property)))
        .collect()
}

fn none() -> Vec<(String, i64)> {
    only("")
}

#[tokio::test]
async fn healthy_rows_give_zero_counts_in_a_fixed_order() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    seed_good_run(&mut admin, OWNER_A, 3).await;
    seed_good_run(&mut admin, OWNER_B, 0).await;
    Run {
        owner: OWNER_A,
        state: "running",
        age_secs: 10,
        ended_secs_ago: 0,
        last_seq: 0,
    }
    .seed(&mut admin)
    .await;
    let mut runtime = db.runtime_session().await;
    assert_eq!(probe(&mut runtime, MAX_RUNNING, MAX_RUN_AGE).await, none());
    db.drop_database().await;
}

/// P-LIMIT-01: one owner with more `running` runs than the maximum counts once.
#[tokio::test]
async fn limit_violation_counts_the_owner_once() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    for owner in [OWNER_A, OWNER_A, OWNER_A, OWNER_B, OWNER_B] {
        Run {
            owner,
            state: "running",
            age_secs: 10,
            ended_secs_ago: 0,
            last_seq: 0,
        }
        .seed(&mut admin)
        .await;
    }
    let mut runtime = db.runtime_session().await;
    // Owner A has 3 running runs, owner B 2: only A is above 2.
    assert_eq!(
        probe(&mut runtime, "2", MAX_RUN_AGE).await,
        only("P-LIMIT-01")
    );
    assert_eq!(probe(&mut runtime, "3", MAX_RUN_AGE).await, none());
    db.drop_database().await;
}

/// P-CHUNK-01: a chunk stored after the end of its run.
#[tokio::test]
async fn chunk_after_the_end_of_its_run_counts() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    let id = Run {
        owner: OWNER_A,
        state: "completed",
        age_secs: 600,
        ended_secs_ago: 60,
        last_seq: 1,
    }
    .seed(&mut admin)
    .await;
    seed_chunk(&mut admin, &id, OWNER_A, 1, 30).await;
    let mut runtime = db.runtime_session().await;
    assert_eq!(
        probe(&mut runtime, MAX_RUNNING, MAX_RUN_AGE).await,
        only("P-CHUNK-01")
    );
    db.drop_database().await;
}

/// P-CHUNK-01 race: a final state that waits for the run row lock of an append. The final
/// state transaction B starts first; append transaction A starts later, locks the run row,
/// stores a chunk, and commits while B waits. `ended_at` must not be before that chunk.
#[tokio::test]
async fn final_state_after_a_concurrent_append_ends_after_the_chunk() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    let id = Run {
        owner: OWNER_A,
        state: "running",
        age_secs: 10,
        ended_secs_ago: 0,
        last_seq: 0,
    }
    .seed(&mut admin)
    .await;

    // B starts first. Its first statement fixes the transaction start time.
    let mut final_conn = db.runtime_session().await;
    let mut final_tx = final_conn.begin().await.expect("begin B");
    run_sql(&mut final_tx, SET_OWNER, &[OWNER_A])
        .await
        .expect("set owner B");
    tokio::time::sleep(Duration::from_millis(200)).await;

    // A starts later, locks the run row and stores chunk 1.
    let mut append_conn = db.runtime_session().await;
    let mut append_tx = append_conn.begin().await.expect("begin A");
    run_sql(&mut append_tx, SET_OWNER, &[OWNER_A])
        .await
        .expect("set owner A");
    let rows = run_sql(&mut append_tx, APPEND_CHUNKS, &[&id, "{1}", "{hello}"])
        .await
        .expect("append");
    assert_eq!(rows[0].get::<i64, _>(1), 1, "one chunk inserted");

    // B waits for the row lock of A. A commits after a delay; then B continues.
    let final_state = async {
        let rows = run_sql(&mut final_tx, SET_FINAL_STATE, &[&id, "completed", ""])
            .await
            .expect("set final state");
        assert_eq!(rows.len(), 1, "run moved to completed");
    };
    let commit_append = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        append_tx.commit().await.expect("commit A");
    };
    tokio::join!(final_state, commit_append);
    final_tx.commit().await.expect("commit B");

    let late = run_sql(&mut admin, CHUNKS_AFTER_RUN_END, &[])
        .await
        .expect("late chunks");
    assert_eq!(
        late[0].get::<i64, _>(0),
        0,
        "chunk created_at after ended_at"
    );
    let mut runtime = db.runtime_session().await;
    assert_eq!(probe(&mut runtime, MAX_RUNNING, MAX_RUN_AGE).await, none());
    db.drop_database().await;
}

/// P-CHUNK-02: `last_seq` differs from the highest stored `seq`.
#[tokio::test]
async fn last_seq_that_differs_from_the_highest_seq_counts() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    let id = Run {
        owner: OWNER_B,
        state: "completed",
        age_secs: 600,
        ended_secs_ago: 60,
        last_seq: 2,
    }
    .seed(&mut admin)
    .await;
    seed_chunk(&mut admin, &id, OWNER_B, 1, 120).await;
    let mut runtime = db.runtime_session().await;
    assert_eq!(
        probe(&mut runtime, MAX_RUNNING, MAX_RUN_AGE).await,
        only("P-CHUNK-02")
    );
    db.drop_database().await;
}

/// P-REC-01: a `running` run older than the maximum run age.
#[tokio::test]
async fn running_run_older_than_the_maximum_age_counts() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    Run {
        owner: OWNER_A,
        state: "running",
        age_secs: 7200,
        ended_secs_ago: 0,
        last_seq: 0,
    }
    .seed(&mut admin)
    .await;
    let mut runtime = db.runtime_session().await;
    assert_eq!(
        probe(&mut runtime, MAX_RUNNING, MAX_RUN_AGE).await,
        only("P-REC-01")
    );
    // A larger maximum age: the same run is healthy.
    assert_eq!(probe(&mut runtime, MAX_RUNNING, "10800").await, none());
    db.drop_database().await;
}

/// The runtime role gets two columns, counts only. Without `app.owner_id` it still sees the
/// counts of every owner; with an owner set, the counts do not shrink to that owner.
#[tokio::test]
async fn runtime_role_gets_counts_only_across_owners() {
    let db = TestDb::create().await;
    let mut admin = db.admin_session().await;
    let mut secrets = Vec::new();
    for owner in [OWNER_A, OWNER_B] {
        let id = Run {
            owner,
            state: "running",
            age_secs: 7200,
            ended_secs_ago: 0,
            last_seq: 0,
        }
        .seed(&mut admin)
        .await;
        secrets.push(id);
        secrets.push(owner.to_owned());
    }
    let mut runtime = db.runtime_session().await;
    let rows = run_sql(&mut runtime, VIOLATIONS, &[MAX_RUNNING, MAX_RUN_AGE])
        .await
        .expect("probe without app.owner_id");
    let names: Vec<&str> = rows[0].columns().iter().map(|c| c.name()).collect();
    assert_eq!(names, ["property_id", "violations"]);
    let counts: Vec<(String, i64)> = rows
        .iter()
        .map(|r| (r.get::<String, _>(0), r.get::<i64, _>(1)))
        .collect();
    let expected: Vec<(String, i64)> = PROPERTIES
        .iter()
        .map(|p| ((*p).to_owned(), if *p == "P-REC-01" { 2 } else { 0 }))
        .collect();
    assert_eq!(counts, expected, "both owners count");
    for (property, _) in &counts {
        assert!(PROPERTIES.contains(&property.as_str()), "{property}");
        for secret in &secrets {
            assert!(
                !property.contains(secret.as_str()),
                "{property} leaks a value"
            );
        }
        assert!(!property.contains("secret prompt"));
    }

    // With app.owner_id set to one owner: the counts still cover both owners.
    let mut tx = runtime.begin().await.expect("begin");
    run_sql(&mut tx, SET_OWNER, &[OWNER_A])
        .await
        .expect("set owner");
    assert_eq!(probe(&mut tx, MAX_RUNNING, MAX_RUN_AGE).await, expected);
    tx.rollback().await.expect("rollback");
    db.drop_database().await;
}

/// Hardening (data-model.md "InvariantProbe"): definer rights of the migrator, pinned
/// search_path, no EXECUTE for PUBLIC, EXECUTE for the runtime role.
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
    assert_eq!(row.get::<String, _>("owner"), "control_api_migrator");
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
            .any(|e| e.starts_with("control_api_runtime=X")),
        "runtime role cannot execute: {acl}"
    );
    db.drop_database().await;
}
