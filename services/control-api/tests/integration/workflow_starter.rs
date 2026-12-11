//! Integration tests of `TemporalStarter` (T055, stop signal T064) and the run reconciler (T121)
//! against the Temporal CLI dev server.
//!
//! Source: specs/001-tracer-bullet/contracts/internal-contracts.md §1: task queue
//! `<prefix>.runs`, workflow type `agent-runtime.RunWorkflow`, workflow ID `run-<run id>`,
//! input `{ runId, ownerId, prompt }`, signal `stop` with no payload.
//!
//! No worker polls the queue: the test checks the started execution, not its result.
//!
//! Setup: `CONTROL_API_TEST_TEMPORAL` MUST name the Temporal CLI executable (a path), or be
//! `download` to let the SDK download and cache the default CLI version. No default: if the
//! variable is unset the test fails with a message (no silent skip). `task test` sets it.
//! The reconciler test also needs `CONTROL_API_TEST_DATABASE_URL` (superuser URL of a
//! PostgreSQL 16 server; `task test` starts one): it makes a throwaway database per test.

use std::path::Path;
use std::str::FromStr;
use std::time::Duration;

use base64::Engine;
use control_api::reconcile::{self, ReconcileReport};
use control_api::store::{FinalState, RunState, RunStore, StartOutcome};
use control_api::temporal::{TemporalStarter, TemporalTimeouts};
use control_api::{
    DescribeFuture, RunWorkflowInput, StartError, StartFuture, Started, StopFuture, Stopped,
    WorkflowStarter, WorkflowStatus,
};
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, PgConnection};
use temporalio_client::{
    UntypedWorkflow, WorkflowDescribeOptions, WorkflowFetchHistoryOptions, WorkflowTerminateOptions,
};
use temporalio_sdk::testing::{
    EphemeralExe, EphemeralExeVersion, LocalServer, LocalWorkflowEnvironmentOptions,
    WorkflowEnvironment,
};

const ENV_VAR: &str = "CONTROL_API_TEST_TEMPORAL";
const PREFIX: &str = "agent-runtime-test";
const RUN_ID: &str = "0193a5b2-7c00-7000-8000-000000000001";
/// Bounds of the Temporal calls; in production they come from configuration (T193).
const TIMEOUTS: TemporalTimeouts = TemporalTimeouts {
    start: Duration::from_secs(10),
    stop: Duration::from_secs(10),
    describe: Duration::from_secs(10),
};

fn server_executable() -> EphemeralExe {
    let value = std::env::var(ENV_VAR).unwrap_or_else(|_| {
        panic!(
            "{ENV_VAR} is not set: set it to the path of the Temporal CLI executable, or to \
             `download` to let the SDK download the default CLI"
        )
    });
    if value == "download" {
        EphemeralExe::CachedDownload {
            version: EphemeralExeVersion::Default,
            dest_dir: None,
            ttl: None,
        }
    } else {
        EphemeralExe::ExistingPath(value)
    }
}

/// The JSON input of the first history event (`WorkflowExecutionStarted`).
async fn started_input(client: &temporalio_client::Client, workflow_id: &str) -> serde_json::Value {
    let history = client
        .get_workflow_handle::<UntypedWorkflow>(workflow_id)
        .fetch_history(WorkflowFetchHistoryOptions::default())
        .to_json()
        .await
        .expect("fetch history");
    let history: serde_json::Value = serde_json::from_slice(&history).expect("history JSON");
    let data = history["events"][0]["attributes"]["WorkflowExecutionStartedEventAttributes"]
        ["input"]["payloads"][0]["data"]
        .as_str()
        .expect("input payload of the start event");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .expect("base64 payload");
    serde_json::from_slice(&bytes).expect("JSON payload")
}

async fn start_temporal() -> WorkflowEnvironment<LocalServer> {
    WorkflowEnvironment::start_local(
        LocalWorkflowEnvironmentOptions::builder()
            .server_executable(server_executable())
            .startup_timeout(Duration::from_secs(30))
            .build(),
    )
    .await
    .expect("start the Temporal dev server")
}

#[tokio::test]
async fn starts_run_workflow_per_contract_and_a_second_start_is_a_success() {
    let env = start_temporal().await;
    let client = env.client().clone();
    let starter = TemporalStarter::new(client.clone(), PREFIX, TIMEOUTS);
    let input = RunWorkflowInput {
        run_id: RUN_ID.to_owned(),
        owner_id: "owner-a".to_owned(),
        prompt: "say hello".to_owned(),
    };

    assert_eq!(
        starter
            .start_run(input.clone())
            .await
            .expect("first start succeeds"),
        Started::New
    );

    let workflow_id = format!("run-{RUN_ID}");
    let described = client
        .get_workflow_handle::<UntypedWorkflow>(workflow_id.as_str())
        .describe(WorkflowDescribeOptions::default())
        .await
        .expect("describe the started workflow");
    assert_eq!(described.id(), workflow_id);
    assert_eq!(described.workflow_type(), "agent-runtime.RunWorkflow");
    assert_eq!(described.task_queue(), "agent-runtime-test.runs");
    let first_run = described.run_id().to_owned();

    assert_eq!(
        started_input(&client, &workflow_id).await,
        serde_json::json!({"runId": RUN_ID, "ownerId": "owner-a", "prompt": "say hello"})
    );

    assert_eq!(
        starter
            .start_run(input)
            .await
            .expect("a second start of the same run is a success"),
        Started::Existing
    );
    let again = client
        .get_workflow_handle::<UntypedWorkflow>(workflow_id.as_str())
        .describe(WorkflowDescribeOptions::default())
        .await
        .expect("describe again");
    assert_eq!(
        again.run_id(),
        first_run,
        "the second start must not create a new execution"
    );
}

/// The `WorkflowExecutionSignaled` events of a workflow's history, as JSON.
async fn signals(client: &temporalio_client::Client, workflow_id: &str) -> Vec<serde_json::Value> {
    let history = client
        .get_workflow_handle::<UntypedWorkflow>(workflow_id)
        .fetch_history(WorkflowFetchHistoryOptions::default())
        .to_json()
        .await
        .expect("fetch history");
    let history: serde_json::Value = serde_json::from_slice(&history).expect("history JSON");
    history["events"]
        .as_array()
        .expect("events")
        .iter()
        .filter_map(|e| e["attributes"].get("WorkflowExecutionSignaledEventAttributes"))
        .cloned()
        .collect()
}

#[tokio::test]
async fn stop_signals_a_running_workflow_and_reports_a_missing_or_closed_one() {
    let env = start_temporal().await;
    let client = env.client().clone();
    let starter = TemporalStarter::new(client.clone(), PREFIX, TIMEOUTS);
    let run_id = "0193a5b2-7c00-7000-8000-000000000002";
    let input = RunWorkflowInput {
        run_id: run_id.to_owned(),
        owner_id: "owner-a".to_owned(),
        prompt: "say hello".to_owned(),
    };
    starter.start_run(input).await.expect("start");

    assert_eq!(
        starter
            .stop_run(run_id.to_owned())
            .await
            .expect("stop of a running workflow succeeds"),
        Stopped::Signaled
    );
    let workflow_id = format!("run-{run_id}");
    let signaled = signals(&client, &workflow_id).await;
    assert_eq!(signaled.len(), 1, "one signal: {signaled:?}");
    assert_eq!(signaled[0]["signal_name"], "stop");
    let payloads = signaled[0]["input"]["payloads"].as_array();
    assert!(
        payloads.is_none_or(|p| p.is_empty()),
        "the stop signal has no payload: {signaled:?}"
    );

    client
        .get_workflow_handle::<UntypedWorkflow>(workflow_id.as_str())
        .terminate(WorkflowTerminateOptions::default())
        .await
        .expect("terminate");
    assert_eq!(
        starter
            .stop_run(run_id.to_owned())
            .await
            .expect("stop of a closed workflow is not an error"),
        Stopped::NotRunning
    );
    assert_eq!(
        starter
            .stop_run(uuid::Uuid::now_v7().to_string())
            .await
            .expect("stop of an unknown workflow is not an error"),
        Stopped::NotRunning
    );
}

// --- T121: reconciler -------------------------------------------------------------------------

const CREATE_DATABASE: &str = include_str!("sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("sql/drop_database.sql");
const OWNER: &str = "owner-a";

fn admin_options() -> PgConnectOptions {
    let url = std::env::var("CONTROL_API_TEST_DATABASE_URL").expect(
        "CONTROL_API_TEST_DATABASE_URL is not set. Set it to a superuser URL of a PostgreSQL 16 \
         server, e.g. postgres://user:pass@host:port/postgres",
    );
    PgConnectOptions::from_str(&url).expect("CONTROL_API_TEST_DATABASE_URL is not valid")
}

/// Runs one statement of a reviewed `.sql` file (database name filled in, hex only).
async fn run_admin_sql(conn: &mut PgConnection, template: &str, name: &str) {
    let sql: &'static str = Box::leak(template.replace("{db}", name).into_boxed_str());
    sqlx::query(sql) // sql-check: allow runs text of a reviewed .sql file via include_str!
        .execute(&mut *conn)
        .await
        .expect("admin statement failed");
}

/// A throwaway, migrated database and a store that connects as `control_api_runtime`.
struct TestDb {
    name: String,
    pool: sqlx::PgPool,
    store: RunStore,
}

impl TestDb {
    async fn new() -> Self {
        let name = format!("control_api_test_{}", uuid::Uuid::now_v7().simple());
        let admin = admin_options();
        let mut conn = PgConnection::connect_with(&admin)
            .await
            .expect("cannot connect as admin");
        run_admin_sql(&mut conn, CREATE_DATABASE, &name).await;
        conn.close().await.expect("close failed");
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
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options.options([("role", "control_api_runtime")]))
            .await
            .expect("cannot connect as control_api_runtime");
        Self {
            name,
            store: RunStore::new(pool.clone()),
            pool,
        }
    }

    async fn start(&self, prompt: &str) -> String {
        let id = uuid::Uuid::now_v7().to_string();
        match self
            .store
            .start(OWNER, &id, prompt, 100)
            .await
            .expect("store the run")
        {
            StartOutcome::Started(run) => run.id,
            StartOutcome::LimitReached => panic!("limit reached"),
        }
    }

    async fn finish(self) {
        self.pool.close().await;
        let mut conn = PgConnection::connect_with(&admin_options())
            .await
            .expect("connect");
        run_admin_sql(&mut conn, DROP_DATABASE, &self.name).await;
        conn.close().await.expect("close failed");
    }
}

async fn workflow_exists(client: &temporalio_client::Client, run_id: &str) -> bool {
    client
        .get_workflow_handle::<UntypedWorkflow>(format!("run-{run_id}").as_str())
        .describe(WorkflowDescribeOptions::default())
        .await
        .is_ok()
}

/// T121: control-api stopped after storing a run and before starting its workflow. The
/// reconciler starts the missing workflow once; runs with a workflow and final runs are left
/// alone; younger runs wait for the minimum age.
#[tokio::test]
async fn reconciler_starts_the_workflow_of_a_run_that_has_none() {
    let env = start_temporal().await;
    let client = env.client().clone();
    let starter = TemporalStarter::new(client.clone(), PREFIX, TIMEOUTS);
    let db = TestDb::new().await;

    // A run whose workflow never started (control-api stopped in between).
    let orphan = db.start("orphan prompt").await;
    // A run started normally.
    let started = db.start("started prompt").await;
    starter
        .start_run(RunWorkflowInput {
            run_id: started.clone(),
            owner_id: OWNER.to_owned(),
            prompt: "started prompt".to_owned(),
        })
        .await
        .expect("start the normal run");
    // A run that already ended: never restarted.
    let ended = db.start("ended prompt").await;
    db.store
        .set_final_state(OWNER, &ended, &FinalState::Completed)
        .await
        .expect("end the run");

    // Younger than the minimum age: nothing happens yet.
    let young = reconcile::reconcile_once(&db.store, &starter, OWNER, Duration::from_secs(3600))
        .await
        .expect("reconcile");
    assert_eq!(young, ReconcileReport::default());
    assert!(!workflow_exists(&client, &orphan).await);

    let first = reconcile::reconcile_once(&db.store, &starter, OWNER, Duration::ZERO)
        .await
        .expect("reconcile");
    assert_eq!(
        first,
        ReconcileReport {
            recovered: 1,
            already_started: 1,
            ended: 0,
            failed: 0
        }
    );
    assert!(workflow_exists(&client, &orphan).await);
    assert!(
        !workflow_exists(&client, &ended).await,
        "a final run is not restarted"
    );
    assert_eq!(
        started_input(&client, &format!("run-{orphan}")).await,
        serde_json::json!({"runId": orphan, "ownerId": OWNER, "prompt": "orphan prompt"})
    );

    let second = reconcile::reconcile_once(&db.store, &starter, OWNER, Duration::ZERO)
        .await
        .expect("reconcile");
    assert_eq!(
        second,
        ReconcileReport {
            recovered: 0,
            already_started: 2,
            ended: 0,
            failed: 0
        },
        "a second pass starts nothing"
    );

    db.finish().await;
    env.shutdown().await.expect("stop the Temporal dev server");
}

// --- T183: a running run whose workflow is closed --------------------------------------------

async fn stored(db: &TestDb, id: &str) -> control_api::store::StoredRun {
    db.store
        .get(OWNER, id)
        .await
        .expect("read the run")
        .expect("the run exists")
}

/// T183 (SC-001, FR-007b): the workflow of a run closed without storing a final state (e.g.
/// `reportState` ended non-retryable). The reconciler describes the workflow and ends the run
/// `failed` with a readable reason, so it frees its slot of the run limit. A running workflow
/// is left alone.
#[tokio::test]
async fn reconciler_ends_a_running_run_whose_workflow_is_closed() {
    let env = start_temporal().await;
    let client = env.client().clone();
    let starter = TemporalStarter::new(client.clone(), PREFIX, TIMEOUTS);
    let db = TestDb::new().await;

    let closed = db.start("closed prompt").await;
    let live = db.start("live prompt").await;
    for (id, prompt) in [(&closed, "closed prompt"), (&live, "live prompt")] {
        starter
            .start_run(RunWorkflowInput {
                run_id: id.clone(),
                owner_id: OWNER.to_owned(),
                prompt: prompt.to_owned(),
            })
            .await
            .expect("start the workflow");
    }
    assert_eq!(
        starter
            .describe_run(live.clone())
            .await
            .expect("describe a running workflow"),
        WorkflowStatus::Running
    );
    client
        .get_workflow_handle::<UntypedWorkflow>(format!("run-{closed}").as_str())
        .terminate(WorkflowTerminateOptions::default())
        .await
        .expect("terminate");
    assert!(
        matches!(
            starter.describe_run(closed.clone()).await,
            Ok(WorkflowStatus::Closed(FinalState::Failed {
                reason: Some(_)
            }))
        ),
        "a terminated workflow is closed and failed"
    );
    assert_eq!(
        starter
            .describe_run(uuid::Uuid::now_v7().to_string())
            .await
            .expect("describe an unknown workflow"),
        WorkflowStatus::NotFound
    );

    let report = reconcile::reconcile_once(&db.store, &starter, OWNER, Duration::ZERO)
        .await
        .expect("reconcile");
    assert_eq!(
        report,
        ReconcileReport {
            recovered: 0,
            already_started: 1,
            ended: 1,
            failed: 0
        }
    );
    let run = stored(&db, &closed).await;
    assert_eq!(run.state, RunState::Failed);
    let reason = run.failure_reason.expect("a readable reason");
    assert!(reason.contains("terminated"), "{reason}");
    assert!(!reason.contains("closed prompt"), "no prompt in the reason");
    assert_eq!(stored(&db, &live).await.state, RunState::Running);
    assert_eq!(
        db.store.count_running(OWNER).await.expect("count"),
        1,
        "the closed run no longer holds a slot"
    );

    let again = reconcile::reconcile_once(&db.store, &starter, OWNER, Duration::ZERO)
        .await
        .expect("reconcile");
    assert_eq!(again.ended, 0, "a second pass changes nothing");

    db.finish().await;
    env.shutdown().await.expect("stop the Temporal dev server");
}

/// A workflow that completed with a result: the reconciler stores the result state.
struct ClosedStarter(FinalState);

impl WorkflowStarter for ClosedStarter {
    fn start_run(&self, _input: RunWorkflowInput) -> StartFuture<'_> {
        Box::pin(async { Ok(Started::Existing) })
    }
    fn stop_run(&self, run_id: String) -> StopFuture<'_> {
        panic!("the reconciler sends no stop: {run_id}");
    }
    fn describe_run(&self, _run_id: String) -> DescribeFuture<'_> {
        let state = self.0.clone();
        Box::pin(async move { Ok(WorkflowStatus::Closed(state)) })
    }
}

#[tokio::test]
async fn reconciler_stores_the_result_state_of_a_closed_workflow() {
    let db = TestDb::new().await;
    let completed = db.start("prompt").await;
    let report = reconcile::reconcile_once(
        &db.store,
        &ClosedStarter(FinalState::Completed),
        OWNER,
        Duration::ZERO,
    )
    .await
    .expect("reconcile");
    assert_eq!(report.ended, 1);
    let run = stored(&db, &completed).await;
    assert_eq!(run.state, RunState::Completed);
    assert_eq!(run.failure_reason, None);
    db.finish().await;
}

// --- T203: a start whose outcome is unknown, and a definite rejection --------------------------

/// T203 (SC-001, Constitution II): a start that times out has an unknown outcome, not a
/// rejection: the workflow may exist. The run stays `running`; the reconciler starts the
/// workflow (`Started::New`) or finds it (`Started::Existing`), and never starts it twice.
#[tokio::test]
async fn a_start_timeout_is_unknown_and_the_reconciler_resolves_it() {
    let env = start_temporal().await;
    let client = env.client().clone();
    let starter = TemporalStarter::new(client.clone(), PREFIX, TIMEOUTS);
    let no_time = TemporalStarter::new(
        client.clone(),
        PREFIX,
        TemporalTimeouts {
            start: Duration::ZERO,
            ..TIMEOUTS
        },
    );
    let db = TestDb::new().await;

    // The start call gets no time: its outcome is unknown.
    let timed_out = db.start("timed out prompt").await;
    let result = no_time
        .start_run(RunWorkflowInput {
            run_id: timed_out.clone(),
            owner_id: OWNER.to_owned(),
            prompt: "timed out prompt".to_owned(),
        })
        .await;
    assert!(
        matches!(result, Err(StartError::Unknown(_))),
        "a timeout is an unknown outcome: {result:?}"
    );

    // The start reached Temporal, but its answer was lost (the same unknown outcome).
    let lost = db.start("lost prompt").await;
    starter
        .start_run(RunWorkflowInput {
            run_id: lost.clone(),
            owner_id: OWNER.to_owned(),
            prompt: "lost prompt".to_owned(),
        })
        .await
        .expect("start");

    let report = reconcile::reconcile_once(&db.store, &starter, OWNER, Duration::ZERO)
        .await
        .expect("reconcile");
    assert_eq!(report.failed, 0, "{report:?}");
    assert_eq!(report.ended, 0, "{report:?}");
    assert_eq!(
        report.recovered + report.already_started,
        2,
        "each run gets its one workflow: {report:?}"
    );
    for (id, prompt) in [(&timed_out, "timed out prompt"), (&lost, "lost prompt")] {
        assert!(workflow_exists(&client, id).await);
        assert_eq!(
            started_input(&client, &format!("run-{id}")).await,
            serde_json::json!({"runId": id, "ownerId": OWNER, "prompt": prompt})
        );
        assert_eq!(stored(&db, id).await.state, RunState::Running);
    }
    let again = reconcile::reconcile_once(&db.store, &starter, OWNER, Duration::ZERO)
        .await
        .expect("reconcile");
    assert_eq!(
        again,
        ReconcileReport {
            recovered: 0,
            already_started: 2,
            ended: 0,
            failed: 0
        },
        "a second pass starts nothing"
    );

    db.finish().await;
    env.shutdown().await.expect("stop the Temporal dev server");
}

/// T203: Temporal answers and refuses the start (here: a workflow ID over the server's length
/// limit gives `InvalidArgument`). No workflow exists: the start is a definite rejection.
#[tokio::test]
async fn a_refused_start_is_a_definite_rejection() {
    let env = start_temporal().await;
    let client = env.client().clone();
    let starter = TemporalStarter::new(client.clone(), PREFIX, TIMEOUTS);
    let too_long = "x".repeat(2000);
    let result = starter
        .start_run(RunWorkflowInput {
            run_id: too_long.clone(),
            owner_id: OWNER.to_owned(),
            prompt: "secret prompt".to_owned(),
        })
        .await;
    match result {
        Err(StartError::Rejected(e)) => assert!(!e.contains("secret prompt"), "{e}"),
        other => panic!("a refused start is a definite rejection: {other:?}"),
    }
    env.shutdown().await.expect("stop the Temporal dev server");
}

/// Refuses every start.
struct RejectingStarter;

impl WorkflowStarter for RejectingStarter {
    fn start_run(&self, _input: RunWorkflowInput) -> StartFuture<'_> {
        Box::pin(async { Err(StartError::Rejected("InvalidArgument".to_owned())) })
    }
    fn stop_run(&self, run_id: String) -> StopFuture<'_> {
        panic!("the reconciler sends no stop: {run_id}");
    }
    fn describe_run(&self, run_id: String) -> DescribeFuture<'_> {
        panic!("a rejected start is not described: {run_id}");
    }
}

/// Gives no definite answer to any start.
struct UnknownStarter;

impl WorkflowStarter for UnknownStarter {
    fn start_run(&self, _input: RunWorkflowInput) -> StartFuture<'_> {
        Box::pin(async { Err(StartError::Unknown("timed out".to_owned())) })
    }
    fn stop_run(&self, run_id: String) -> StopFuture<'_> {
        panic!("the reconciler sends no stop: {run_id}");
    }
    fn describe_run(&self, run_id: String) -> DescribeFuture<'_> {
        panic!("an unknown start is not described: {run_id}");
    }
}

/// T203: in a reconcile pass, a definite rejection ends the run `failed` with a readable reason
/// (it frees its slot); an unknown outcome leaves the run `running` for the next pass.
#[tokio::test]
async fn reconciler_ends_a_rejected_run_and_keeps_an_unknown_one() {
    let db = TestDb::new().await;
    let rejected = db.start("rejected prompt").await;
    let report = reconcile::reconcile_once(&db.store, &RejectingStarter, OWNER, Duration::ZERO)
        .await
        .expect("reconcile");
    assert_eq!(
        report,
        ReconcileReport {
            recovered: 0,
            already_started: 0,
            ended: 1,
            failed: 0
        }
    );
    let run = stored(&db, &rejected).await;
    assert_eq!(run.state, RunState::Failed);
    let reason = run.failure_reason.expect("a readable reason");
    assert!(reason.contains("Start a new run"), "{reason}");
    assert!(
        !reason.contains("InvalidArgument"),
        "no internal detail: {reason}"
    );

    let unknown = db.start("unknown prompt").await;
    let report = reconcile::reconcile_once(&db.store, &UnknownStarter, OWNER, Duration::ZERO)
        .await
        .expect("reconcile");
    assert_eq!(report.failed, 1, "{report:?}");
    assert_eq!(stored(&db, &unknown).await.state, RunState::Running);
    db.finish().await;
}

/// Spec 002 (data-model.md "DependencyHealth"): the Temporal side of `GET /internal/v1/health`.
/// `temporal` is a describe call on the namespace; `worker` needs a poller on `<prefix>.runs`.
#[tokio::test]
async fn health_check_describes_the_namespace_and_the_pollers_of_the_run_queue() {
    use control_api::health::{DependencyStatus, TemporalHealth};
    use control_api::temporal::TemporalHealthCheck;
    use temporalio_client::NamespacedClient;
    use temporalio_common::protos::temporal::api::enums::v1::TaskQueueKind;
    use temporalio_common::protos::temporal::api::taskqueue::v1::TaskQueue;
    use temporalio_common::protos::temporal::api::workflowservice::v1::PollWorkflowTaskQueueRequest;

    let env = start_temporal().await;
    let client = env.client().clone();
    let namespace = client.namespace();
    let health = TemporalHealthCheck::new(client.clone(), &namespace, PREFIX);
    assert_eq!(health.temporal().await, DependencyStatus::Ok);
    // No worker polls the run task queue yet.
    assert_eq!(health.worker().await, DependencyStatus::Unreachable);

    let unknown = TemporalHealthCheck::new(client.clone(), "no-such-namespace", PREFIX);
    assert_eq!(unknown.temporal().await, DependencyStatus::Unreachable);

    // A long poll on the run task queue stands in for the agent-runtime worker.
    let mut service = client.connection().workflow_service();
    let poll = PollWorkflowTaskQueueRequest {
        namespace: namespace.clone(),
        task_queue: Some(TaskQueue {
            name: format!("{PREFIX}.runs"),
            kind: TaskQueueKind::Normal as i32,
            ..Default::default()
        }),
        identity: "health-test-poller".to_owned(),
        ..Default::default()
    };
    let poller = tokio::spawn(async move {
        let _ = service
            .poll_workflow_task_queue(temporalio_client::tonic::Request::new(poll))
            .await;
    });
    let mut status = DependencyStatus::Unreachable;
    for _ in 0..50 {
        status = health.worker().await;
        if status == DependencyStatus::Ok {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(status, DependencyStatus::Ok, "the poller is seen");
    poller.abort();
}
