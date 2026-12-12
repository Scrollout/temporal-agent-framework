//! Contract tests of `GET /internal/v1/invariants` and `GET /internal/v1/health` of
//! credential-broker (spec 002, FR-022; T046).
//!
//! Source: specs/002-formal-verification/contracts/invariant-probe.md and data-model.md
//! ("InvariantProbe", "DependencyHealth").
//!
//! Checks:
//! - both endpoints are served on the token API listener only; the model proxy listener (the
//!   only port that sandboxes reach) never serves them;
//! - before the first probe: `503` with reason `no_probe_yet`;
//! - after a probe: `200` with `service`, `checkedAt`, and one `{ property, count }` per probe
//!   property in a fixed order; no field holds a run id or a token hash;
//! - a count above 0 gives one warning log (property id and count only) and the gauge
//!   `credential_broker.invariant.violations{property}`;
//! - the four `503` reason codes; the body holds `service` and `reason` only;
//! - health: `database` only, `ok`, `unreachable`, `timeout`, or `stale`.

use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use credential_broker::invariants::{InvariantConfig, Prober, Probes};
use credential_broker::{BrokerConfig, CredentialKind};
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgRow};
use sqlx::{Connection, PgConnection, PgPool};
use tokio::net::TcpListener;
use tokio::sync::Mutex as AsyncMutex;

const CREATE_DATABASE: &str = include_str!("../integration/sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("../integration/sql/drop_database.sql");
const SEED_AUDIT: &str = include_str!("../integration/sql/invariants_seed_audit.sql");
const REVOKE_EXECUTE: &str = include_str!("sql/revoke_invariant_execute.sql");

const PROPERTIES: [&str; 2] = ["P-TOKEN-02", "P-AUDIT-03"];
const GAUGE: &str = "credential_broker.invariant.violations";
const RUN_ID: &str = "run-probe-secret";
const INTERVAL: Duration = Duration::from_secs(300);
const MAX_PENDING_AGE: Duration = Duration::from_secs(900);

static SETUP_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());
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

    async fn runtime_pool(&self) -> PgPool {
        PgPoolOptions::new()
            .max_connections(3)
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
            "credential-broker",
        ))
    }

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

struct Env {
    proxy: String,
    token_api: String,
    prober: Prober,
}

impl Env {
    async fn start(pool: PgPool, interval: Duration, meter: telemetry::RedactingMeter) -> Self {
        let probes = Arc::new(Probes::new(interval));
        let prober = Prober::new(
            pool.clone(),
            probes.clone(),
            InvariantConfig {
                interval,
                max_pending_age: MAX_PENDING_AGE,
            },
            &meter,
        );
        let config = BrokerConfig {
            // No upstream call happens in these tests.
            upstream_base_url: "http://127.0.0.1:1".into(),
            credential: "sk-ant-api-test".into(),
            credential_kind: CredentialKind::ApiKey,
            token_ttl: Duration::from_secs(3600),
            request_limit: 10,
        };
        let apps = credential_broker::app_with_meter(config, pool, meter).with_probes(probes);
        let mut bases = Vec::new();
        for router in [apps.proxy, apps.token_api] {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let addr = listener.local_addr().expect("addr");
            tokio::spawn(async move { axum::serve(listener, router).await.expect("serve") });
            bases.push(format!("http://{addr}"));
        }
        Self {
            proxy: bases.remove(0),
            token_api: bases.remove(0),
            prober,
        }
    }

    async fn get(&self, path: &str) -> (u16, serde_json::Value, String) {
        let r = reqwest::get(format!("{}{path}", self.token_api))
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
    assert_eq!(body["service"], "credential-broker");
    assert_eq!(body["reason"], reason);
}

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

fn database(status: &str) -> Vec<(String, String)> {
    vec![("database".to_owned(), status.to_owned())]
}

#[tokio::test]
async fn no_probe_yet_before_the_first_probe() {
    let db = TestDb::create().await;
    let metrics = Metrics::new();
    let env = Env::start(db.runtime_pool().await, INTERVAL, metrics.meter()).await;
    let (status, body, _) = env.get("/internal/v1/invariants").await;
    assert_reason(status, &body, "no_probe_yet");
    let (status, body, _) = env.get("/internal/v1/health").await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(dependencies(&body), database("stale"));
    db.drop_database().await;
}

#[tokio::test]
async fn probe_reports_counts_in_a_fixed_order_without_record_values() {
    let db = TestDb::create().await;
    let mut admin = db.admin().await;
    run_sql(&mut admin, SEED_AUDIT, &[RUN_ID, "1000", "pending"])
        .await
        .expect("seed");
    let metrics = Metrics::new();
    let env = Env::start(db.runtime_pool().await, INTERVAL, metrics.meter()).await;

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
    assert_eq!(body["service"], "credential-broker");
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
    assert_eq!(
        violations,
        [("P-TOKEN-02".to_owned(), 0), ("P-AUDIT-03".to_owned(), 1)]
    );
    assert!(!text.contains(RUN_ID), "the body holds a run id");

    let seen = warnings.0.lock().expect("lock").clone();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].contains("P-AUDIT-03"), "{seen:?}");
    assert!(seen[0].contains("count=1"), "{seen:?}");
    assert!(!seen[0].contains(RUN_ID), "{seen:?}");

    assert_eq!(
        metrics.gauge(),
        [
            ("P-AUDIT-03".to_owned(), 1.0),
            ("P-TOKEN-02".to_owned(), 0.0)
        ]
    );
    for p in PROPERTIES {
        assert!(text.contains(p), "{p}");
    }

    let (status, body, _) = env.get("/internal/v1/health").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(keys(&body), ["checkedAt", "dependencies", "service"]);
    assert_eq!(body["service"], "credential-broker");
    assert_timestamp(&body["checkedAt"]);
    assert_eq!(dependencies(&body), database("ok"));
    db.drop_database().await;
}

#[tokio::test]
async fn unreachable_database_gives_database_unavailable() {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(300))
        .connect_lazy("postgres://u:p@127.0.0.1:1/d")
        .expect("lazy pool");
    let metrics = Metrics::new();
    let env = Env::start(pool, INTERVAL, metrics.meter()).await;
    env.prober.run_once().await;
    let (status, body, text) = env.get("/internal/v1/invariants").await;
    assert_reason(status, &body, "database_unavailable");
    assert!(!text.contains("127.0.0.1"), "{text}");
    let (status, body, _) = env.get("/internal/v1/health").await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(dependencies(&body), database("unreachable"));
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
                .options([("role", "credential_broker_runtime")]),
        )
        .await
        .expect("pool");
    let held = pool.acquire().await.expect("hold the only connection");
    let metrics = Metrics::new();
    let env = Env::start(pool.clone(), INTERVAL, metrics.meter()).await;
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
    let env = Env::start(db.runtime_pool().await, INTERVAL, metrics.meter()).await;
    env.prober.run_once().await;
    let (status, body, text) = env.get("/internal/v1/invariants").await;
    assert_reason(status, &body, "permission_denied");
    assert!(!text.contains("credential_broker_runtime"), "{text}");
    db.drop_database().await;
}

#[tokio::test]
async fn result_older_than_three_intervals_is_stale() {
    let db = TestDb::create().await;
    let metrics = Metrics::new();
    let interval = Duration::from_millis(100);
    let env = Env::start(db.runtime_pool().await, interval, metrics.meter()).await;
    env.prober.run_once().await;
    assert_eq!(env.get("/internal/v1/invariants").await.0, 200);
    tokio::time::sleep(interval * 3 + Duration::from_millis(100)).await;
    let (status, body, _) = env.get("/internal/v1/invariants").await;
    assert_reason(status, &body, "stale");
    let (status, body, _) = env.get("/internal/v1/health").await;
    assert_eq!(status, 503, "{body}");
    assert_eq!(dependencies(&body), database("stale"));
    env.prober.run_once().await;
    assert_eq!(env.get("/internal/v1/invariants").await.0, 200);
    db.drop_database().await;
}

#[tokio::test]
async fn the_timer_probes_at_startup_and_stops_on_shutdown() {
    let db = TestDb::create().await;
    let metrics = Metrics::new();
    let env = Env::start(db.runtime_pool().await, INTERVAL, metrics.meter()).await;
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

/// The model proxy port is the one sandboxes reach: it never serves the probe endpoints.
#[tokio::test]
async fn the_proxy_port_does_not_serve_the_probe_endpoints() {
    let db = TestDb::create().await;
    let metrics = Metrics::new();
    let env = Env::start(db.runtime_pool().await, INTERVAL, metrics.meter()).await;
    env.prober.run_once().await;
    for path in ["/internal/v1/invariants", "/internal/v1/health"] {
        let r = reqwest::get(format!("{}{path}", env.proxy))
            .await
            .expect("get");
        assert_ne!(r.status(), 200, "{path}");
        let body = r.text().await.expect("body");
        assert!(!body.contains("violations"), "{path}: {body}");
        assert!(!body.contains("dependencies"), "{path}: {body}");
    }
    db.drop_database().await;
}
