//! Contract fuzzing of the public API with Schemathesis (`task control-api:api-fuzz`).
//!
//! Ignored by default: it needs PostgreSQL (env `CONTROL_API_TEST_DATABASE_URL`, superuser URL)
//! and the `schemathesis` CLI (env `SCHEMATHESIS`, default `schemathesis` on PATH).
//! Setup: a throwaway database with the migrations, the app in process on 127.0.0.1:0, and a
//! fake workflow starter that ends each run soon after its start, so event streams close.
//! Schemathesis sends generated requests from `api/v1/openapi.yaml` with every check.
//! Accepted gaps: `api/v1/schemathesis.toml`.
//!
//! SQL rule (constitution VIII): SQL text comes only from the shared `.sql` files.

use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use control_api::{
    ControlApiConfig, DescribeFuture, RunWorkflowInput, StartFuture, Started, StopFuture, Stopped,
    WorkflowStarter, WorkflowStatus,
};
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, PgConnection};
use tokio::net::TcpListener;

const CREATE_DATABASE: &str = include_str!("../integration/sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("../integration/sql/drop_database.sql");
const END_RUN: &str = include_str!("sql/end_run.sql");

const SPEC_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/api/v1");

/// Runs one SQL file with text binds.
async fn run_sql(conn: &mut PgConnection, sql: &'static str, binds: &[&str]) {
    let mut query = sqlx::query(sql); // sql-check: allow loads text of a reviewed .sql file via include_str!
    for bind in binds {
        query = query.bind(*bind);
    }
    query.execute(&mut *conn).await.expect("sql failed");
}

/// Ends each run as `completed` shortly after its start.
struct EndingStarter {
    db: PgConnectOptions,
}

impl WorkflowStarter for EndingStarter {
    fn start_run(&self, input: RunWorkflowInput) -> StartFuture<'_> {
        let db = self.db.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let mut conn = PgConnection::connect_with(&db).await.expect("connect");
            run_sql(&mut conn, END_RUN, &[&input.run_id, "completed"]).await;
        });
        Box::pin(async { Ok(Started::New) })
    }
    fn stop_run(&self, _run_id: String) -> StopFuture<'_> {
        Box::pin(async { Ok(Stopped::NotRunning) })
    }
    fn describe_run(&self, _run_id: String) -> DescribeFuture<'_> {
        Box::pin(async { Ok(WorkflowStatus::Running) })
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs PostgreSQL and the schemathesis CLI: task control-api:api-fuzz"]
async fn public_api_matches_its_contract_under_generated_requests() {
    let url = std::env::var("CONTROL_API_TEST_DATABASE_URL")
        .expect("CONTROL_API_TEST_DATABASE_URL is not set");
    let admin = PgConnectOptions::from_str(&url).expect("CONTROL_API_TEST_DATABASE_URL");
    let name = format!("control_api_fuzz_{}", uuid::Uuid::now_v7().simple());
    let mut conn = PgConnection::connect_with(&admin).await.expect("connect");
    let create = CREATE_DATABASE.replace("{db}", &name);
    run_sql(&mut conn, Box::leak(create.into_boxed_str()), &[]).await;
    let db = admin.clone().database(&name);
    let mut migrated = PgConnection::connect_with(&db).await.expect("connect");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    Migrator::new(dir.as_path())
        .await
        .expect("migrations")
        .run(&mut migrated)
        .await
        .expect("migrations failed");
    migrated.close().await.expect("close");

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect_with(db.clone().options([("role", "control_api_runtime")]))
        .await
        .expect("cannot connect as control_api_runtime");
    let config = ControlApiConfig {
        owner_id: "owner-fuzz".to_owned(),
        max_prompt_chars: 20_000,
        max_running_runs: 1_000,
        max_page_size: 50,
        ingest_token: "ingest-fuzz-token".to_owned(),
        cors_allowed_origins: vec![],
    };
    let routers = control_api::routers(config, pool, Arc::new(EndingStarter { db }));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, routers.public).await.expect("serve") });

    let bin = std::env::var("SCHEMATHESIS").unwrap_or_else(|_| "schemathesis".to_owned());
    let examples = std::env::var("SCHEMATHESIS_MAX_EXAMPLES").unwrap_or_else(|_| "50".to_owned());
    let status = tokio::process::Command::new(&bin)
        .current_dir(SPEC_DIR)
        .args(["--config-file", "schemathesis.toml", "run", "openapi.yaml"])
        .args(["--url", &format!("http://{addr}")])
        .args([
            "--checks",
            "all",
            "--max-examples",
            &examples,
            "--request-timeout",
            "10",
        ])
        .args(["--no-color"])
        .status()
        .await
        .unwrap_or_else(|e| panic!("cannot run {bin}: {e}"));

    let drop = DROP_DATABASE.replace("{db}", &name);
    run_sql(&mut conn, Box::leak(drop.into_boxed_str()), &[]).await;
    assert!(
        status.success(),
        "schemathesis found failures (see its report above)"
    );
}
