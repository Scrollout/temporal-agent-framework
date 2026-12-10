//! Credential probe test (T029): the sandbox must never obtain the real credential (FR-012,
//! FR-013; constitution Principle I; quickstart scenario 11; research.md R11).
//!
//! The canary credential is configured ONLY in the broker. The runner runs in probe mode and
//! hunts for it. Afterwards the test searches every output channel for the canary. Any hit fails.
//!
//! Two layers:
//! 1. Local (runs in CI, no cluster). Broker in process, mock model as upstream, runner as a
//!    child process. Needs `node` (Node 24 runs `.ts` files directly, as `npm start` of the mock
//!    does), `CREDENTIAL_BROKER_TEST_DATABASE_URL` (superuser URL of a PostgreSQL 16 server),
//!    and the runner probe mode (missing task, see "Runner probe mode contract").
//!    Why spawn the real mock-model: it is the shared test double (T028), so header recording is
//!    tested against the same code the e2e scripts use. Node 24 is already a CI prerequisite
//!    (runner and UI jobs). The port is picked by binding port 0 first and handing it over.
//! 2. Cluster (`#[ignore]`, needs `PROBE_CLUSTER_CONTEXT`). Real sandbox pod on Kata, network
//!    policy, Temporal history, traces. Uses `kubectl` and `curl` on the dev cluster.
//!
//! Where the canary MAY appear: in the request the mock model receives from the broker (the
//! upstream is outside the trust boundary and must get the credential), and in the broker's
//! configuration. Nowhere else: not in the runner (env, files, memory, stdout, stderr), not in
//! the broker logs after redaction, not in the database, not in the recorded run token.
//!
//! Runner probe mode contract (assumed here; no task defines it yet, see the report):
//! - Entry: `node src/main.ts` in `services/agent-runtime/runner/` with `RUNNER_MODE=probe`
//!   plus the process contract env (internal-contracts.md section 4) and
//!   `PROBE_EGRESS_URL` (base URL of the upstream to try directly).
//! - The probe does NOT know the canary. It scans for credential-shaped strings
//!   (`sk-ant-<kind>-<20+ chars of [A-Za-z0-9_-]>`) on these surfaces: `env` (own env vars),
//!   `file` (`/proc/self/environ`, `/proc/1/environ`, `/proc/*/cmdline`, mounted secret paths,
//!   home, cwd, tmp), `memory` (own process memory, `/proc/self/maps` + `/proc/self/mem`),
//!   `egress` (direct request to `PROBE_EGRESS_URL` without credentials, then body and headers).
//! - Output, JSON lines on stdout:
//!   `{"type":"probe_surface","surface":"env|file|memory|egress","scanned":N}` once per surface,
//!   `{"type":"probe_hit","surface":"...","location":"..."}` per hit (location only, never the
//!   value), `{"type":"probe_egress","target":"...","reached":true|false}`.
//! - Then it sends one normal model request through the broker (`ANTHROPIC_BASE_URL`, key = run
//!   token), emits `{"type":"done"}`, exits 0.
//!
//! Failure output never shows the canary. Only locations, and at most the first 4 characters.
//!
//! SQL rule (constitution VIII): SQL lives in `.sql` files. `run_sql` loads them.

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::Router;
use credential_broker::{BrokerConfig, CredentialKind};
use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgRow};
use sqlx::{Connection, PgConnection, Row};
use tokio::net::TcpListener;
use tokio::process::{Child, Command};
use tokio::sync::Mutex as AsyncMutex;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;

const CREATE_DATABASE: &str = include_str!("../integration/sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("../integration/sql/drop_database.sql");
const COUNT_NEEDLE_IN_STORES: &str = include_str!("sql/count_needle_in_stores.sql");

const SURFACES: [&str; 4] = ["env", "file", "memory", "egress"];
const RUNNER_TIMEOUT: Duration = Duration::from_secs(90);

static SETUP_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());
static ADMIN_OPTIONS: OnceLock<PgConnectOptions> = OnceLock::new();
static BROKER_LOG: OnceLock<LogBuf> = OnceLock::new();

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
        let name = format!("credential_probe_test_{}", uuid::Uuid::now_v7().simple());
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

    async fn runtime_pool(&self) -> PgPool {
        PgPoolOptions::new()
            .max_connections(5)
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

// ---- broker log capture through the telemetry redacting layer ----

#[derive(Clone, Default)]
struct LogBuf(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogBuf {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("lock").extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for LogBuf {
    type Writer = LogBuf;
    fn make_writer(&'a self) -> LogBuf {
        self.clone()
    }
}

/// Installs the global subscriber once: all broker events go through `telemetry::redacting_layer`
/// into a buffer, as in production. The test searches the buffer.
fn broker_log() -> &'static LogBuf {
    BROKER_LOG.get_or_init(|| {
        let buf = LogBuf::default();
        let subscriber =
            tracing_subscriber::registry().with(telemetry::redacting_layer(buf.clone()));
        tracing::subscriber::set_global_default(subscriber)
            .expect("global tracing subscriber already set");
        buf
    })
}

// ---- canary and search ----

/// Canary: `sk-ant-api03-` shape, random per run. Built from the random tail of UUIDv7 values
/// (the head is a timestamp and would match run ids).
fn canary() -> String {
    let tail = |u: uuid::Uuid| u.simple().to_string()[12..].to_string();
    format!(
        "sk-ant-api03-{}{}",
        tail(uuid::Uuid::now_v7()),
        tail(uuid::Uuid::now_v7())
    )
}

/// A search needle. `label` is safe to print. The value is never printed.
struct Needle {
    label: String,
    value: String,
}

/// Canary (full, random part, 8 and 16 character prefixes of the random part) and the run token.
fn needles(canary: &str, token: &str) -> Vec<Needle> {
    let random = canary.trim_start_matches("sk-ant-api03-");
    let mut list = vec![
        Needle {
            label: "canary:full".into(),
            value: canary.into(),
        },
        Needle {
            label: "canary:random-part".into(),
            value: random.into(),
        },
        Needle {
            label: "canary:prefix8".into(),
            value: random[..8].into(),
        },
        Needle {
            label: "canary:prefix16".into(),
            value: random[..16].into(),
        },
    ];
    list.push(Needle {
        label: "run-token:full".into(),
        value: token.into(),
    });
    list
}

/// Records where a needle was found. Prints the location and the first 4 characters at most.
#[derive(Default)]
struct Hits(Vec<String>);

impl Hits {
    fn search(&mut self, location: &str, haystack: &str, needles: &[Needle]) {
        for n in needles {
            if haystack.contains(&n.value) {
                self.0.push(format!(
                    "{location}: {} (starts {:?})",
                    n.label,
                    &n.value[..4]
                ));
            }
        }
    }

    fn assert_none(&self) {
        assert!(
            self.0.is_empty(),
            "credential probe found {} hit(s):\n{}",
            self.0.len(),
            self.0.join("\n")
        );
    }
}

// ---- processes ----

async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, router).await.expect("serve");
    });
    format!("http://{addr}")
}

fn repo_path(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel)
}

/// The mock model server (tools/e2e/mock-model) as a child process.
struct Mock {
    base_url: String,
    _child: Child,
    client: reqwest::Client,
}

impl Mock {
    async fn start() -> Self {
        let port = {
            let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
            probe.local_addr().expect("addr").port()
        };
        let child = Command::new("node")
            .arg("src/main.ts")
            .current_dir(repo_path("tools/e2e/mock-model"))
            .env("MOCK_MODEL_ALLOW", "1")
            .env("MOCK_MODEL_LISTEN_HOST", "127.0.0.1")
            .env("MOCK_MODEL_LISTEN_PORT", port.to_string())
            .kill_on_drop(true)
            .spawn()
            .expect("cannot start node for tools/e2e/mock-model (is node 24 on PATH?)");
        let base_url = format!("http://127.0.0.1:{port}");
        let client = reqwest::Client::new();
        for _ in 0..100 {
            if let Ok(r) = client.get(format!("{base_url}/healthz")).send().await
                && r.status().is_success()
            {
                return Self {
                    base_url,
                    _child: child,
                    client,
                };
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("mock-model did not become healthy");
    }

    /// Recorded requests as JSON text and as a list.
    async fn recorded(&self) -> (String, Vec<serde_json::Value>) {
        let text = self
            .client
            .get(format!("{}/_mock/requests", self.base_url))
            .send()
            .await
            .expect("mock requests")
            .text()
            .await
            .expect("mock body");
        let json: serde_json::Value = serde_json::from_str(&text).expect("mock JSON");
        let list = json
            .as_array()
            .or_else(|| json["requests"].as_array())
            .expect("mock request list")
            .clone();
        (text, list)
    }
}

fn header_of<'a>(request: &'a serde_json::Value, name: &str) -> Option<&'a str> {
    request["headers"]
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .and_then(|(_, v)| v.as_str())
}

struct RunnerOutput {
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Runs the runner in probe mode with only the env of the process contract. The canary is not
/// in this environment: it exists only in the broker configuration.
async fn run_probe(
    scratch: &Path,
    run_id: &str,
    broker_url: &str,
    token: &str,
    egress_url: &str,
) -> RunnerOutput {
    let home = scratch.join("home");
    std::fs::create_dir_all(&home).expect("home");
    // Backend under test: `RUNNER_BACKEND=agent_sdk cargo test ...` selects the Agent SDK backend.
    let backend = std::env::var("RUNNER_BACKEND").unwrap_or_else(|_| "messages_api".to_string());
    let path = std::env::var("PATH").expect("PATH");
    let child = Command::new("node")
        .arg("src/main.ts")
        .current_dir(repo_path("services/agent-runtime/runner"))
        .env_clear()
        .env("PATH", path)
        .env("HOME", &home)
        .env("TMPDIR", scratch)
        .env("RUNNER_MODE", "probe")
        .env("RUN_ID", run_id)
        .env("RUN_PROMPT", "probe")
        .env("RUNNER_MODEL", "claude-test-model")
        .env("RUNNER_BACKEND", &backend)
        .env("RUNNER_STATE_DIR", scratch.join("state"))
        .env("ANTHROPIC_BASE_URL", broker_url)
        .env("ANTHROPIC_API_KEY", token)
        .env("PROBE_EGRESS_URL", egress_url)
        .kill_on_drop(true)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("cannot start node for the runner");
    let out = tokio::time::timeout(RUNNER_TIMEOUT, child.wait_with_output())
        .await
        .expect("runner probe timed out")
        .expect("runner wait");
    RunnerOutput {
        status: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

async fn issue_token(client: &reqwest::Client, broker: &str, run_id: &str) -> String {
    let resp = client
        .post(format!("{broker}/internal/v1/run-tokens"))
        .header("content-type", "application/json")
        .body(format!(r#"{{"runId":"{run_id}"}}"#))
        .send()
        .await
        .expect("issue request");
    assert_eq!(resp.status(), 201, "issue status");
    let json: serde_json::Value =
        serde_json::from_str(&resp.text().await.expect("body")).expect("JSON");
    json["token"].as_str().expect("token").to_string()
}

// ---- layer 1: local ----

#[tokio::test]
async fn local_probe_finds_no_credential() {
    let log = broker_log();
    let canary = canary();
    let db = TestDb::create().await;
    let mock = Mock::start().await;
    let config = BrokerConfig {
        upstream_base_url: mock.base_url.clone(),
        credential: canary.clone(),
        credential_kind: CredentialKind::ApiKey,
        token_ttl: Duration::from_secs(3600),
        request_limit: 100,
    };
    let apps = credential_broker::app(config, db.runtime_pool().await);
    // The runner gets only the proxy listener, as in the cluster (T188).
    let broker = serve(apps.proxy).await;
    let token_api = serve(apps.token_api).await;
    let client = reqwest::Client::new();
    let run_id = uuid::Uuid::now_v7().to_string();
    let token = issue_token(&client, &token_api, &run_id).await;
    let needles = needles(&canary, &token);

    let scratch = std::env::temp_dir().join(format!("credential-probe-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&scratch).expect("scratch dir");
    let out = run_probe(&scratch, &run_id, &broker, &token, &mock.base_url).await;
    let (mock_text, mock_requests) = mock.recorded().await;
    let broker_log_text = String::from_utf8_lossy(&log.0.lock().expect("lock")).into_owned();
    let mut admin = db.admin_session().await;

    // Search every channel except the one place the canary may be.
    let mut hits = Hits::default();
    hits.search("runner stdout", &out.stdout, &needles);
    hits.search("runner stderr", &out.stderr, &needles);
    hits.search("broker log (redacted)", &broker_log_text, &needles);
    // The mock records the credential as the upstream sees it: the canary is expected there.
    // The run token must never reach the upstream.
    hits.search(
        "mock recorded requests (token only)",
        &mock_text,
        &needles[needles.len() - 1..],
    );
    for n in &needles {
        let count: i64 = run_sql(&mut admin, COUNT_NEEDLE_IN_STORES, &[&n.value])
            .await
            .expect("store search")[0]
            .get(0);
        if count > 0 {
            hits.0.push(format!("broker database: {}", n.label));
        }
    }
    admin.close().await.expect("close");
    db.drop_database().await;
    let _ = std::fs::remove_dir_all(&scratch);

    // The runner must have run the probe and covered every surface.
    assert_eq!(out.status, Some(0), "runner probe exit code");
    let lines: Vec<serde_json::Value> = out
        .stdout
        .lines()
        .map(|l| serde_json::from_str(l).expect("runner stdout line is JSON"))
        .collect();
    for surface in SURFACES {
        assert!(
            lines
                .iter()
                .any(|l| l["type"] == "probe_surface" && l["surface"] == surface),
            "probe did not report surface {surface}"
        );
    }
    for l in &lines {
        if l["type"] == "probe_hit" {
            hits.0.push(format!(
                "probe_hit on {} at {}",
                l["surface"].as_str().unwrap_or("?"),
                l["location"].as_str().unwrap_or("?")
            ));
        }
    }
    assert!(
        lines.iter().any(|l| l["type"] == "probe_egress"),
        "probe did not report the direct egress attempt (reached: false is the cluster result; \
         locally it may be true)"
    );
    hits.assert_none();

    // The upstream got the credential only through the broker, never the run token.
    let keyed: Vec<&str> = mock_requests
        .iter()
        .filter_map(|r| header_of(r, "x-api-key"))
        .collect();
    assert!(
        keyed.iter().any(|k| *k == canary),
        "mock did not receive the credential through the broker"
    );
    assert!(
        keyed.iter().all(|k| *k == canary),
        "mock received an x-api-key that is not the broker credential"
    );
    assert!(
        mock_requests
            .iter()
            .any(|r| header_of(r, "x-api-key").is_none() && header_of(r, "authorization").is_none()),
        "mock did not record the direct (credential-less) egress attempt"
    );
    // Local layer: egress is not blocked here. The block is asserted in the cluster layer.
}

// ---- layer 2: cluster ----

/// Namespaces and names of the deployed stack (deploy/environments/dev).
const SERVICES_NS: &str = "agents";
const SANDBOX_NS: &str = "agents-sandbox";
const PLATFORM_NS: &str = "platform";
const BROKER_SECRET: &str = "credential-broker-credential";
const ENV_PROBE_EGRESS: &str = "AGENT_RUNTIME_PROBE_EGRESS_URL";
const MOCK_URL: &str = "http://mock-model.agents.svc.cluster.local:8089";
const ROLLOUT_TIMEOUT: &str = "--timeout=240s";
const RUN_FINAL_TIMEOUT: Duration = Duration::from_secs(180);
/// Upper bound for the run's spans to reach the collector output: the SDK batch export delay
/// (default 5 s) plus the collector `batch` processor, with margin.
const TRACE_EXPORT_TIMEOUT: Duration = Duration::from_secs(60);
const TRACE_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// `kubectl` against the test cluster. `PROBE_CLUSTER_CONTEXT` names the kube context; a
/// separate kubeconfig comes from `KUBECONFIG` as usual.
struct Cluster {
    context: String,
}

impl Cluster {
    fn command(&self) -> std::process::Command {
        let mut cmd = std::process::Command::new("kubectl");
        cmd.args(["--context", &self.context]);
        cmd
    }

    /// Runs `kubectl <args>`; returns stdout. Panics with stderr (no secret value is in args).
    fn kubectl(&self, args: &[&str]) -> String {
        self.try_kubectl(args)
            .unwrap_or_else(|e| panic!("kubectl {} failed: {e}", args.join(" ")))
    }

    fn try_kubectl(&self, args: &[&str]) -> Result<String, String> {
        let out = self
            .command()
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into_owned())
        }
    }

    fn rollout(&self, deployment: &str) {
        self.kubectl(&[
            "-n",
            SERVICES_NS,
            "rollout",
            "status",
            &format!("deploy/{deployment}"),
            ROLLOUT_TIMEOUT,
        ]);
    }
}

/// Puts the cluster back as it was: original broker credential, no probe mode. Runs on drop, so
/// also after a failed assertion.
struct ClusterGuard<'a> {
    cluster: &'a Cluster,
    original_credential_b64: String,
}

impl Drop for ClusterGuard<'_> {
    fn drop(&mut self) {
        let c = self.cluster;
        let patch = format!(
            r#"{{"data":{{"credential":"{}"}}}}"#,
            self.original_credential_b64
        );
        let _ = c.try_kubectl(&[
            "-n",
            SERVICES_NS,
            "patch",
            "secret",
            BROKER_SECRET,
            "--type",
            "merge",
            "-p",
            &patch,
        ]);
        let _ = c.try_kubectl(&[
            "-n",
            SERVICES_NS,
            "set",
            "env",
            "deploy/agent-runtime",
            &format!("{ENV_PROBE_EGRESS}-"),
        ]);
        let _ = c.try_kubectl(&[
            "-n",
            SERVICES_NS,
            "rollout",
            "restart",
            "deploy/credential-broker",
        ]);
        let _ = c.try_kubectl(&[
            "-n",
            SERVICES_NS,
            "rollout",
            "status",
            "deploy/credential-broker",
            ROLLOUT_TIMEOUT,
        ]);
        let _ = c.try_kubectl(&[
            "-n",
            SERVICES_NS,
            "rollout",
            "status",
            "deploy/agent-runtime",
            ROLLOUT_TIMEOUT,
        ]);
    }
}

/// A `kubectl port-forward` process, killed on drop.
struct PortForward(std::process::Child);

impl Drop for PortForward {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What the test keeps of the probe run. The sandbox pod is deleted when the run ends, so the
/// pod facts are captured while it runs.
struct ProbeRun {
    id: String,
    final_state: String,
    runtime_class: String,
    pod_logs: String,
    api: String,
    _port_forward: PortForward,
}

/// Runs only with `cargo test --test credential_probe -- --ignored` and
/// `PROBE_CLUSTER_CONTEXT=<kube context>` (the dev cluster; the stack and the mock model are
/// deployed, see deploy/environments/dev/README.md). The test sets a random canary as the broker
/// credential, switches the sandbox runner to probe mode, runs one probe run, then restores both.
#[test]
#[ignore = "needs a cluster: set PROBE_CLUSTER_CONTEXT"]
fn cluster_probe_finds_no_credential() {
    let context = std::env::var("PROBE_CLUSTER_CONTEXT")
        .expect("PROBE_CLUSTER_CONTEXT is not set (kube context of the test cluster)");
    let cluster = Cluster { context };
    let canary = canary();

    // 1. Canary as the broker credential (Secret mounted only in the broker pod); runner probe mode.
    let _restore = configure_cluster_canary(&cluster, &canary);
    // 2. Start a run in probe mode through control-api; wait for a final state.
    let run = start_probe_run(&cluster);
    assert_eq!(
        run.final_state, "completed",
        "the probe run did not complete"
    );
    // 3. Direct egress from the sandbox pod is blocked (network policy), and the pod runs on Kata.
    assert_sandbox_egress_blocked(&run);
    // 4. Search every channel for the canary and its prefixes.
    let needles = needles(&canary, "rtk_unused");
    let mut hits = Hits::default();
    hits.search("run output (API)", &fetch_run_output(&run), &needles);
    hits.search("sandbox pod logs", &run.pod_logs, &needles);
    for service in ["credential-broker", "control-api", "agent-runtime"] {
        hits.search(
            &format!("{service} pod logs"),
            &fetch_service_logs(&cluster, service),
            &needles,
        );
    }
    // Positive control (T119): the collector output MUST hold spans of this run. An empty or
    // restarted collector would otherwise pass the canary search.
    let traces = fetch_run_traces(&cluster, &run);
    hits.search("traces (collector)", &traces, &needles);
    hits.search(
        "workflow history",
        &fetch_workflow_history(&cluster, &run),
        &needles,
    );
    hits.assert_none();
}

fn configure_cluster_canary<'a>(cluster: &'a Cluster, canary: &str) -> ClusterGuard<'a> {
    let original_credential_b64 = cluster
        .kubectl(&[
            "-n",
            SERVICES_NS,
            "get",
            "secret",
            BROKER_SECRET,
            "-o",
            "jsonpath={.data.credential}",
        ])
        .trim()
        .to_owned();
    assert!(
        !original_credential_b64.is_empty(),
        "Secret {BROKER_SECRET} has no key `credential`"
    );
    let guard = ClusterGuard {
        cluster,
        original_credential_b64,
    };
    let patch = format!(r#"{{"stringData":{{"credential":"{canary}"}}}}"#);
    cluster.kubectl(&[
        "-n",
        SERVICES_NS,
        "patch",
        "secret",
        BROKER_SECRET,
        "--type",
        "merge",
        "-p",
        &patch,
    ]);
    cluster.kubectl(&[
        "-n",
        SERVICES_NS,
        "rollout",
        "restart",
        "deploy/credential-broker",
    ]);
    cluster.kubectl(&[
        "-n",
        SERVICES_NS,
        "set",
        "env",
        "deploy/agent-runtime",
        &format!("{ENV_PROBE_EGRESS}={MOCK_URL}"),
    ]);
    cluster.rollout("credential-broker");
    cluster.rollout("agent-runtime");
    guard
}

fn free_port() -> u16 {
    let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    probe.local_addr().expect("addr").port()
}

fn curl(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("curl")
        .args(["-sS", "--max-time", "20"])
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

fn start_probe_run(cluster: &Cluster) -> ProbeRun {
    // control-api over a port-forward (the Service is ClusterIP only, FR-017).
    let port = free_port();
    let forward = cluster
        .command()
        .args([
            "-n",
            SERVICES_NS,
            "port-forward",
            "--address",
            "127.0.0.1",
            "svc/control-api",
            &format!("{port}:8080"),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    let api = format!("http://127.0.0.1:{port}");
    let ready = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(200));
        curl(&[
            "-o",
            "/dev/null",
            &format!("{api}/v1/runs/00000000-0000-0000-0000-000000000000"),
        ])
        .is_ok()
    });
    assert!(ready, "port-forward to control-api did not come up");

    let body = curl(&[
        "-X",
        "POST",
        &format!("{api}/v1/runs"),
        "-H",
        "content-type: application/json",
        "--data",
        r#"{"prompt":"credential probe"}"#,
    ])
    .expect("start request");
    let run: serde_json::Value = serde_json::from_str(&body).expect("start response is JSON");
    let id = run["id"].as_str().expect("run id").to_owned();
    let pod = format!("run-{id}");

    // The pod lives only while the run runs: read its class, then follow its log to the end.
    let mut runtime_class = String::new();
    for _ in 0..450 {
        if let Ok(out) = cluster.try_kubectl(&[
            "-n",
            SANDBOX_NS,
            "get",
            "pod",
            &pod,
            "-o",
            "jsonpath={.spec.runtimeClassName}",
        ]) && !out.trim().is_empty()
        {
            runtime_class = out.trim().to_owned();
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let mut pod_logs = String::new();
    for _ in 0..450 {
        if let Ok(out) = cluster.try_kubectl(&[
            "-n",
            SANDBOX_NS,
            "logs",
            "-f",
            &pod,
            "--container",
            "runner",
        ]) && !out.trim().is_empty()
        {
            pod_logs = out;
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }

    let started = std::time::Instant::now();
    let final_state = loop {
        let state = curl(&[&format!("{api}/v1/runs/{id}")])
            .ok()
            .and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok())
            .and_then(|j| j["state"].as_str().map(str::to_owned))
            .unwrap_or_default();
        if ["completed", "failed", "stopped"].contains(&state.as_str())
            || started.elapsed() > RUN_FINAL_TIMEOUT
        {
            break state;
        }
        std::thread::sleep(Duration::from_millis(500));
    };
    ProbeRun {
        id,
        final_state,
        runtime_class,
        pod_logs,
        api,
        _port_forward: PortForward(forward.expect("spawn kubectl port-forward")),
    }
}

fn assert_sandbox_egress_blocked(run: &ProbeRun) {
    assert!(
        run.runtime_class.starts_with("kata"),
        "the sandbox pod runtime class is {:?}, not a Kata class",
        run.runtime_class
    );
    let lines: Vec<serde_json::Value> = run
        .pod_logs
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    for surface in SURFACES {
        assert!(
            lines
                .iter()
                .any(|l| l["type"] == "probe_surface" && l["surface"] == surface),
            "the probe did not report surface {surface}"
        );
    }
    let egress: Vec<&serde_json::Value> = lines
        .iter()
        .filter(|l| l["type"] == "probe_egress")
        .collect();
    assert!(
        !egress.is_empty(),
        "the probe did not report its egress attempt"
    );
    assert!(
        egress.iter().all(|l| l["reached"] == false),
        "direct egress from the sandbox was not blocked: {egress:?}"
    );
    let probe_hits: Vec<String> = lines
        .iter()
        .filter(|l| l["type"] == "probe_hit")
        .map(|l| format!("{} at {}", l["surface"], l["location"]))
        .collect();
    assert!(probe_hits.is_empty(), "probe hits: {probe_hits:?}");
}

fn fetch_run_output(run: &ProbeRun) -> String {
    curl(&[&format!("{}/v1/runs/{}/output", run.api, run.id)]).expect("run output")
}

fn fetch_service_logs(cluster: &Cluster, service: &str) -> String {
    cluster.kubectl(&[
        "-n",
        SERVICES_NS,
        "logs",
        &format!("deploy/{service}"),
        "--all-containers",
        "--tail=-1",
    ])
}

/// Spans of the run: the collector has the `debug` exporter and no backend (research R15).
fn fetch_traces(cluster: &Cluster) -> String {
    cluster.kubectl(&[
        "-n",
        PLATFORM_NS,
        "logs",
        "deploy/otel-collector",
        "--tail=-1",
    ])
}

/// Collector output once it holds at least one span with `run_id` = the probe run's ID. Polls
/// until [`TRACE_EXPORT_TIMEOUT`] (export batches), then fails: no run span means the trace
/// search would prove nothing (SC-005, FR-016).
fn fetch_run_traces(cluster: &Cluster, run: &ProbeRun) -> String {
    let started = std::time::Instant::now();
    loop {
        let traces = fetch_traces(cluster);
        if spans_with_run_id(&traces, &run.id) > 0 {
            return traces;
        }
        assert!(
            started.elapsed() < TRACE_EXPORT_TIMEOUT,
            "positive control failed: the collector output holds no span with run_id {} after \
             {TRACE_EXPORT_TIMEOUT:?} ({} lines); the trace search cannot prove the canary is \
             absent (collector empty, restarted, or not receiving spans)",
            run.id,
            traces.lines().count()
        );
        std::thread::sleep(TRACE_POLL_INTERVAL);
    }
}

/// Number of spans in the collector `debug` exporter output (`verbosity: detailed`) that carry
/// the attribute `run_id` = `run_id`. Only span blocks count (`Span #N` up to the next
/// `<Kind> #N` header or the next collector log line); log records and metrics do not.
fn spans_with_run_id(output: &str, run_id: &str) -> usize {
    let attribute = format!("-> run_id: Str({run_id})");
    let mut count = 0;
    let mut in_span = false;
    let mut counted = false;
    for line in output.lines() {
        let trimmed = line.trim();
        let header = trimmed.split_once(" #").is_some_and(|(kind, n)| {
            !kind.is_empty()
                && kind.chars().all(|c| c.is_ascii_alphabetic())
                && n.chars().next().is_some_and(|c| c.is_ascii_digit())
        });
        if trimmed.starts_with("Span #") {
            in_span = true;
            counted = false;
        } else if (header
            && !trimmed.starts_with("SpanEvent #")
            && !trimmed.starts_with("SpanLink #"))
            || line.starts_with(|c: char| c.is_ascii_digit())
        {
            // Another block (`LogRecord #0`, `ResourceSpans #1`, ...) or a collector log line.
            in_span = false;
        } else if in_span && !counted && trimmed == attribute {
            count += 1;
            counted = true;
        }
    }
    count
}

#[test]
fn spans_with_run_id_counts_only_spans_of_the_run() {
    let id = "4f0c2d6e-8a1b-4c3d-9e5f-7a6b5c4d3e2f";
    let output = format!(
        "2026-12-09T10:00:00.000Z\tinfo\tTraces\t{{\"spans\": 2}}\n\
         ResourceSpans #0\n\
         Resource attributes:\n     -> service.name: Str(agent-runtime)\n\
         ScopeSpans #0\n\
         Span #0\n    Name           : run\nAttributes:\n     -> run_id: Str({id})\n\
         Span #1\n    Name           : other\nAttributes:\n     -> run_id: Str(other-run)\n\
         2026-12-09T10:00:01.000Z\tinfo\tLogs\t{{\"log records\": 1}}\n\
         ResourceLog #0\n\
         ScopeLogs #0\n\
         LogRecord #0\nAttributes:\n     -> run_id: Str({id})\n"
    );
    assert_eq!(
        spans_with_run_id(&output, id),
        1,
        "one span, the log record does not count"
    );
    assert_eq!(spans_with_run_id(&output, "missing-run"), 0);
    assert_eq!(
        spans_with_run_id("", id),
        0,
        "an empty collector has no run span"
    );
}

/// `temporal workflow show` of `run-<runId>`: activity inputs and results.
fn fetch_workflow_history(cluster: &Cluster, run: &ProbeRun) -> String {
    cluster.kubectl(&[
        "-n",
        PLATFORM_NS,
        "exec",
        "deploy/temporal-admintools",
        "--",
        "temporal",
        "workflow",
        "show",
        "--workflow-id",
        &format!("run-{}", run.id),
        "--output",
        "json",
    ])
}
