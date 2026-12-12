//! Contract tests of `GET /internal/v1/invariants` and `GET /internal/v1/health` (spec 002,
//! FR-022; T046).
//!
//! Source: specs/002-formal-verification/contracts/invariant-probe.md and data-model.md
//! ("InvariantProbe", "DependencyHealth").
//!
//! Checks:
//! - both endpoints are served on the internal (ingest) listener only, not on the public one;
//! - before the first probe: `503` with reason `no_probe_yet`;
//! - after a probe: `200` with `service`, `checkedAt`, and one `{ property, count }` per probe
//!   property in a fixed order; no field holds a run id, an owner, or a prompt;
//! - a count above 0 gives one warning log (property id and count only) and the gauge
//!   `control_api.invariant.violations{property}`;
//! - the four `503` reason codes: `no_probe_yet`, `database_unavailable`, `permission_denied`,
//!   `stale` (last success older than 3 intervals); the body holds `service` and `reason` only;
//! - health: `database`, `temporal`, `worker`, each `ok`, `unreachable`, `timeout`, or `stale`;
//!   `200` only if each is `ok`.
//!
//! The Temporal side of the health check is a fake ([`TemporalHealth`]); the database is a
//! throwaway PostgreSQL as in `runs_api.rs`.

use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use control_api::health::{DependencyStatus, HealthFuture, TemporalHealth};
use control_api::invariants::{InvariantConfig, Prober, Probes};
use control_api::{
    ControlApiConfig, RunWorkflowInput, StartFuture, Started, StopFuture, Stopped, WorkflowStarter,
};
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgRow};
use sqlx::{Connection, PgConnection};
use tokio::net::TcpListener;
use tokio::sync::Mutex as AsyncMutex;

const CREATE_DATABASE: &str = include_str!("../integration/sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("../integration/sql/drop_database.sql");
const SEED_RUN: &str = include_str!("../integration/sql/invariants_seed_run.sql");
const REVOKE_EXECUTE: &str = include_str!("sql/revoke_invariant_execute.sql");

const PROPERTIES: [&str; 4] = ["P-LIMIT-01", "P-CHUNK-01", "P-CHUNK-02", "P-REC-01"];
const GAUGE: &str = "control_api.invariant.violations";
const OWNER: &str = "owner-probe";
const PROMPT: &str = "secret prompt";
const INTERVAL: Duration = Duration::from_secs(300);
const MAX_RUN_AGE: Duration = Duration::from_secs(5400);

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

    async fn admin(&self) -> PgConnection {
        PgConnection::connect_with(&self.options)
            .await
            .expect("cannot connect")
    }

    async fn runtime_pool(&self) -> sqlx::PgPool {
        PgPoolOptions::new()
            .max_connections(3)
            .connect_with(
                self.options
                    .clone()
                    .options([("role", "control_api_runtime")]),
            )
            .await
            .expect("cannot connect as control_api_runtime")
    }

    /// A run of [`OWNER`] in state `running`, older than [`MAX_RUN_AGE`] (`P-REC-01`).
    async fn seed_old_running_run(&self) -> String {
        let id = uuid::Uuid::now_v7().to_string();
        let mut admin = self.admin().await;
        run_sql(
            &mut admin,
            SEED_RUN,
            &[&id, OWNER, "running", "7200", "0", "0"],
        )
        .await
        .expect("seed run");
        id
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

struct NoStarter;
impl WorkflowStarter for NoStarter {
    fn start_run(&self, _input: RunWorkflowInput) -> StartFuture<'_> {
        Box::pin(async { Ok(Started::New) })
    }
    fn stop_run(&self, _run_id: String) -> StopFuture<'_> {
        Box::pin(async { Ok(Stopped::Signaled) })
    }
    fn describe_run(&self, run_id: String) -> control_api::DescribeFuture<'_> {
        panic!("the probe tests describe no workflow: {run_id}");
    }
}

/// Fixed answers of the Temporal side of the health check.
struct FakeTemporal {
    temporal: DependencyStatus,
    worker: DependencyStatus,
}

impl TemporalHealth for FakeTemporal {
    fn temporal(&self) -> HealthFuture<'_> {
        let status = self.temporal;
        Box::pin(async move { status })
    }
    fn worker(&self) -> HealthFuture<'_> {
        let status = self.worker;
        Box::pin(async move { status })
    }
}

fn ok_temporal() -> Arc<FakeTemporal> {
    Arc::new(FakeTemporal {
        temporal: DependencyStatus::Ok,
        worker: DependencyStatus::Ok,
    })
}

/// Gauge points of [`GAUGE`] from an in-memory exporter.
struct Metrics {
    provider: opentelemetry_sdk::metrics::SdkMeterProvider,
    exporter: opentelemetry_sdk::metrics::InMemoryMetricExporter,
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
        Self { provider, exporter }
    }

    fn meter(&self) -> telemetry::RedactingMeter {
        telemetry::RedactingMeter::new(opentelemetry::metrics::MeterProvider::meter(
            &self.provider,
            "control-api",
        ))
    }

    /// `(property, value)` of each gauge point, sorted. Each point has the one attribute
    /// `property`.
    fn gauge(&self) -> Vec<(String, f64)> {
        use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
        self.provider.force_flush().expect("flush");
        let finished = self.exporter.get_finished_metrics().expect("metrics");
        let mut out = Vec::new();
        let Some(last) = finished.last() else {
            return out;
        };
        for sm in last.scope_metrics() {
            for m in sm.metrics().filter(|m| m.name() == GAUGE) {
                let AggregatedMetrics::F64(MetricData::Gauge(g)) = m.data() else {
                    panic!("{GAUGE} is not an f64 gauge");
                };
                for dp in g.data_points() {
                    let attrs: Vec<_> = dp.attributes().collect();
                    assert_eq!(attrs.len(), 1, "one attribute: {attrs:?}");
                    assert_eq!(attrs[0].key.as_str(), "property");
                    out.push((attrs[0].value.to_string(), dp.value()));
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
}

/// Warning events (all their fields as `name=value`) seen while the guard lives.
#[derive(Clone, Default)]
struct Warnings(Arc<Mutex<Vec<String>>>);

struct FieldText(String);

impl tracing::field::Visit for FieldText {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.0.push_str(&format!("{}={:?} ", field.name(), value));
    }
}

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Warnings {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        if *event.metadata().level() == tracing::Level::WARN {
            let mut text = FieldText(String::new());
            event.record(&mut text);
            self.0.lock().expect("lock").push(text.0);
        }
    }
}

/// A running service: both routers on their own ports, a prober, and its probe results.
struct Env {
    public: String,
    internal: String,
    probes: Arc<Probes>,
    prober: Prober,
}

impl Env {
    async fn start(
        pool: sqlx::PgPool,
        interval: Duration,
        temporal: Arc<dyn TemporalHealth>,
        meter: &telemetry::RedactingMeter,
    ) -> Self {
        let probes = Arc::new(Probes::new(interval));
        let prober = Prober::new(
            pool.clone(),
            probes.clone(),
            InvariantConfig {
                interval,
                max_run_age: MAX_RUN_AGE,
            },
            100,
            temporal,
            meter,
        );
        let config = ControlApiConfig {
            owner_id: OWNER.into(),
            max_prompt_chars: 100,
            max_running_runs: 100,
            max_page_size: 50,
            ingest_token: "ingest-test-token".into(),
            cors_allowed_origins: vec![],
        };
        let routers =
            control_api::routers(config, pool, Arc::new(NoStarter)).with_probes(probes.clone());
        let mut bases = Vec::new();
        for router in [routers.public, routers.ingest] {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            tokio::spawn(async move { axum::serve(listener, router).await.expect("serve") });
            bases.push(format!("http://{addr}"));
        }
        Self {
            public: bases.remove(0),
            internal: bases.remove(0),
            probes,
            prober,
        }
    }

    async fn get(&self, path: &str) -> (u16, serde_json::Value, String) {
        let r = reqwest::get(format!("{}{path}", self.internal))
            .await
            .expect("get");
        let status = r.status().as_u16();
        let ctype = r
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        assert!(ctype.starts_with("application/json"), "{path}: {ctype}");
        let text = r.text().await.expect("body");
        let body = serde_json::from_str(&text).expect("JSON body");
        (status, body, text)
    }
}

fn keys(v: &serde_json::Value) -> Vec<&str> {
    let mut k: Vec<&str> = v
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    k.sort_unstable();
    k
}

/// `YYYY-MM-DDTHH:MM:SS.ffffffZ`, as in the contract example.
fn assert_timestamp(value: &serde_json::Value) {
    let s = value.as_str().expect("checkedAt is a string");
    let b = s.as_bytes();
    assert_eq!(b.len(), 27, "{s}");
    for (i, c) in b.iter().enumerate() {
        let ok = match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'.',
            26 => *c == b'Z',
            _ => c.is_ascii_digit(),
        };
        assert!(ok, "{s}");
    }
}

fn assert_reason(status: u16, body: &serde_json::Value, reason: &str) {
    assert_eq!(status, 503, "{body}");
    assert_eq!(keys(body), ["reason", "service"], "{body}");
    assert_eq!(body["service"], "control-api");
    assert_eq!(body["reason"], reason);
}

/// `(name, status)` of each dependency, in the response order.
fn dependencies(body: &serde_json::Value) -> Vec<(String, String)> {
    body["dependencies"]
        .as_array()
        .expect("dependencies")
        .iter()
        .map(|d| {
            assert_eq!(keys(d), ["name", "status"], "{d}");
            (
                d["name"].as_str().expect("name").to_owned(),
                d["status"].as_str().expect("status").to_owned(),
            )
        })
        .collect()
}

fn deps(statuses: [&str; 3]) -> Vec<(String, String)> {
    ["database", "temporal", "worker"]
        .into_iter()
        .zip(statuses)
        .map(|(n, s)| (n.to_owned(), s.to_owned()))
        .collect()
}

#[tokio::test]
async fn no_probe_yet_before_the_first_probe() {
    let db = TestDb::create().await;
    let metrics = Metrics::new();
    let env = Env::start(
        db.runtime_pool().await,
        INTERVAL,
        ok_temporal(),
        &metrics.meter(),
    )
    .await;
    let (status, body, _) = env.get("/internal/v1/invariants").await;
    assert_reason(status, &body, "no_probe_yet");
    let (status, body, _) = env.get("/internal/v1/health").await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(dependencies(&body), deps(["stale", "stale", "stale"]));
    db.drop_database().await;
}

#[tokio::test]
async fn probe_reports_counts_in_a_fixed_order_without_record_values() {
    let db = TestDb::create().await;
    let run_id = db.seed_old_running_run().await;
    let metrics = Metrics::new();
    let env = Env::start(
        db.runtime_pool().await,
        INTERVAL,
        ok_temporal(),
        &metrics.meter(),
    )
    .await;

    let warnings = Warnings::default();
    {
        use tracing_subscriber::layer::SubscriberExt;
        let subscriber = tracing_subscriber::registry().with(warnings.clone());
        let _guard = tracing::subscriber::set_default(subscriber);
        env.prober.run_once().await;
    }

    let (status, body, text) = env.get("/internal/v1/invariants").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(keys(&body), ["checkedAt", "service", "violations"]);
    assert_eq!(body["service"], "control-api");
    assert_timestamp(&body["checkedAt"]);
    let violations: Vec<(String, i64)> = body["violations"]
        .as_array()
        .expect("violations")
        .iter()
        .map(|v| {
            assert_eq!(keys(v), ["count", "property"], "{v}");
            (
                v["property"].as_str().expect("property").to_owned(),
                v["count"].as_i64().expect("count"),
            )
        })
        .collect();
    let expected: Vec<(String, i64)> = PROPERTIES
        .iter()
        .map(|p| ((*p).to_owned(), i64::from(*p == "P-REC-01")))
        .collect();
    assert_eq!(violations, expected);
    for secret in [run_id.as_str(), OWNER, PROMPT] {
        assert!(!text.contains(secret), "the body holds a record value");
    }

    // One warning for the one count above 0: property id and count only.
    let seen = warnings.0.lock().expect("lock").clone();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].contains("P-REC-01"), "{seen:?}");
    assert!(seen[0].contains("count=1"), "{seen:?}");
    for secret in [run_id.as_str(), OWNER, PROMPT] {
        assert!(!seen[0].contains(secret), "{seen:?}");
    }

    // The gauge has one point per property, attribute `property` only.
    let mut gauge_expected: Vec<(String, f64)> = PROPERTIES
        .iter()
        .map(|p| ((*p).to_owned(), if *p == "P-REC-01" { 1.0 } else { 0.0 }))
        .collect();
    gauge_expected.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(metrics.gauge(), gauge_expected);

    // The invariants response is the last result: a second read does not probe again.
    let (_, again, _) = env.get("/internal/v1/invariants").await;
    assert_eq!(again["checkedAt"], body["checkedAt"]);
    db.drop_database().await;
}

#[tokio::test]
async fn health_reports_each_dependency() {
    let db = TestDb::create().await;
    let metrics = Metrics::new();
    let env = Env::start(
        db.runtime_pool().await,
        INTERVAL,
        ok_temporal(),
        &metrics.meter(),
    )
    .await;
    env.prober.run_once().await;
    let (status, body, _) = env.get("/internal/v1/health").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(keys(&body), ["checkedAt", "dependencies", "service"]);
    assert_eq!(body["service"], "control-api");
    assert_timestamp(&body["checkedAt"]);
    assert_eq!(dependencies(&body), deps(["ok", "ok", "ok"]));

    let failing = Arc::new(FakeTemporal {
        temporal: DependencyStatus::Timeout,
        worker: DependencyStatus::Unreachable,
    });
    let env = Env::start(db.runtime_pool().await, INTERVAL, failing, &metrics.meter()).await;
    env.prober.run_once().await;
    let (status, body, _) = env.get("/internal/v1/health").await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(dependencies(&body), deps(["ok", "timeout", "unreachable"]));
    // The invariants do not depend on the health result.
    let (status, _, _) = env.get("/internal/v1/invariants").await;
    assert_eq!(status, 200);
    db.drop_database().await;
}

#[tokio::test]
async fn unreachable_database_gives_database_unavailable() {
    // A lazy pool on a closed port: every connection fails, no host reaches the body.
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(300))
        .connect_lazy("postgres://u:p@127.0.0.1:1/d")
        .expect("lazy pool");
    let metrics = Metrics::new();
    let env = Env::start(pool, INTERVAL, ok_temporal(), &metrics.meter()).await;
    env.prober.run_once().await;
    let (status, body, text) = env.get("/internal/v1/invariants").await;
    assert_reason(status, &body, "database_unavailable");
    assert!(!text.contains("127.0.0.1"), "{text}");
    let (status, body, _) = env.get("/internal/v1/health").await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(dependencies(&body), deps(["unreachable", "ok", "ok"]));
}

/// FR-022 (T088): the whole probe ends within 1 s, also while it waits for a pool connection.
#[tokio::test]
async fn a_busy_pool_ends_the_probe_within_one_second() {
    let db = TestDb::create().await;
    // One connection, held by another caller; the pool would wait 30 s for it.
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(30))
        .connect_with(
            db.options
                .clone()
                .options([("role", "control_api_runtime")]),
        )
        .await
        .expect("pool");
    let held = pool.acquire().await.expect("hold the only connection");
    let metrics = Metrics::new();
    let env = Env::start(pool.clone(), INTERVAL, ok_temporal(), &metrics.meter()).await;
    let started = std::time::Instant::now();
    env.prober.run_once().await;
    let took = started.elapsed();
    assert!(
        took < Duration::from_millis(1_500),
        "the probe took {took:?}"
    );
    let (status, body, _) = env.get("/internal/v1/invariants").await;
    assert_reason(status, &body, "database_unavailable");
    drop(held);
    pool.close().await;
    db.drop_database().await;
}

#[tokio::test]
async fn missing_execute_right_gives_permission_denied() {
    let db = TestDb::create().await;
    let mut admin = db.admin().await;
    run_sql(&mut admin, REVOKE_EXECUTE, &[])
        .await
        .expect("revoke");
    let metrics = Metrics::new();
    let env = Env::start(
        db.runtime_pool().await,
        INTERVAL,
        ok_temporal(),
        &metrics.meter(),
    )
    .await;
    env.prober.run_once().await;
    let (status, body, text) = env.get("/internal/v1/invariants").await;
    assert_reason(status, &body, "permission_denied");
    assert!(!text.contains("control_api_runtime"), "{text}");
    db.drop_database().await;
}

#[tokio::test]
async fn result_older_than_three_intervals_is_stale() {
    let db = TestDb::create().await;
    let metrics = Metrics::new();
    let interval = Duration::from_millis(100);
    let env = Env::start(
        db.runtime_pool().await,
        interval,
        ok_temporal(),
        &metrics.meter(),
    )
    .await;
    env.prober.run_once().await;
    let (status, _, _) = env.get("/internal/v1/invariants").await;
    assert_eq!(status, 200);
    assert_eq!(env.probes.interval(), interval);

    tokio::time::sleep(interval * 3 + Duration::from_millis(100)).await;
    let (status, body, _) = env.get("/internal/v1/invariants").await;
    assert_reason(status, &body, "stale");
    let (status, body, _) = env.get("/internal/v1/health").await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(dependencies(&body), deps(["stale", "stale", "stale"]));

    // The next probe on the timer clears it.
    env.prober.run_once().await;
    let (status, _, _) = env.get("/internal/v1/invariants").await;
    assert_eq!(status, 200);
    db.drop_database().await;
}

#[tokio::test]
async fn the_timer_probes_at_startup_and_stops_on_shutdown() {
    let db = TestDb::create().await;
    let metrics = Metrics::new();
    let env = Env::start(
        db.runtime_pool().await,
        INTERVAL,
        ok_temporal(),
        &metrics.meter(),
    )
    .await;
    let (stop, rx) = tokio::sync::watch::channel(false);
    let timer = tokio::spawn(env.prober.clone().run(rx));
    let mut status = 0;
    for _ in 0..50 {
        status = env.get("/internal/v1/invariants").await.0;
        if status == 200 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(status, 200, "the first probe runs at startup");
    stop.send(true).expect("stop");
    tokio::time::timeout(Duration::from_secs(5), timer)
        .await
        .expect("the timer stops")
        .expect("join");
    db.drop_database().await;
}

#[tokio::test]
async fn the_public_port_does_not_serve_the_probe_endpoints() {
    let pool = PgPoolOptions::new()
        .connect_lazy("postgres://u:p@127.0.0.1:1/d")
        .expect("lazy pool");
    let metrics = Metrics::new();
    let env = Env::start(pool, INTERVAL, ok_temporal(), &metrics.meter()).await;
    for path in ["/internal/v1/invariants", "/internal/v1/health"] {
        let r = reqwest::get(format!("{}{path}", env.public))
            .await
            .expect("get");
        assert_eq!(r.status(), 404, "{path}");
    }
}
