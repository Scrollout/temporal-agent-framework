//! Conformance test of the run tokens and the audit records (spec 002, User Story 2, T028, T030;
//! research.md R3; spec FR-016).
//!
//! Quint generates traces of the run token model (`verification/run_tokens_mbt.qnt`, which
//! imports `verification/run_tokens.qnt`) with `quint run --mbt`. `quint-connect` replays each
//! trace step against the code on PostgreSQL, with the production migrations and the runtime role.
//! The token steps run the token SQL: `queries/tokens/*.sql` and `consume_run_token`
//! (`queries/proxy/consume.sql`). The proxy steps run the real model proxy (T079): the router of
//! `credential_broker::app`, called in process, with a fake upstream on a local port. After each
//! step the test compares the observed state with the model state: per token revoked, expired,
//! and its request count; the answer of the last consume; the outcome of each audit record.
//!
//! Mapping of the model actions (run_tokens.qnt, "steps with their nondeterministic choices"):
//! - `issue`: `revoke_active.sql`, then `insert.sql`, in one transaction (as `tokens::store`).
//! - `revoke`: `revoke_active.sql`. `expire`: the test sets `expires_at` to the past
//!   (`tests/conformance/sql/expire_token.sql`, as the admin; the model has no clock).
//! - `consume`: `consume.sql` with the hash of token n.
//! - Proxy requests: each request q of a trace has its own run (`<run id>-q<q>`) and token, so
//!   the token steps and the requests share no row; the model's token check of a request has any
//!   outcome too. The proxy runs the token check and the pending record in one call, so:
//! - `requestCheck(q, ok)`: no call; the request goes to the proxy at `beginUse` or
//!   `beginUseFails`. A rejection sends the request: `rejected_limit` with a token at its limit
//!   (limit 1, counted once), `rejected_token` with a token that was never issued. The proxy must
//!   answer `403` and write the final record.
//! - `beginUse(q)`: the request goes to the proxy with a valid token and a streamed body. The
//!   fake upstream gets it and waits. At that moment the record of the request must be
//!   `pending` (P-AUDIT-01: audit before the forward), and the upstream must see the canary
//!   credential, not the run token.
//! - `beginUseFails(q)`: the admin revokes `begin_credential_use` from the runtime role for one
//!   request (`tests/conformance/sql/revoke_begin_use.sql`). The proxy must answer `503`, write
//!   no record, and send nothing upstream.
//! - `forward(q)`: no call; the upstream has the request since `beginUse`. The step checks the
//!   record seen at that time (P-AUDIT-01).
//! - `complete(q, o)` of a forwarded request: the upstream answers `200` (`forwarded`) or `502`
//!   (`upstream_error`), or the client body breaks (`client_error`). The proxy must answer `200`,
//!   `502`, or `400` and complete the record. Any other `complete` is another caller: the test
//!   runs `complete_use.sql` on the record of the request (an unknown id if it has none), as the
//!   model allows.
//! - `tick` (T095): each pending record of the trace gets [`TICK_SECONDS`] older
//!   (`tests/conformance/sql/age_pending.sql`, as the admin; the model has ticks, not a clock).
//! - `sweep` (T095): the real sweep of the service (`credential_broker::sweep::end_stale`, the
//!   function `end_stale_credential_uses`) with the sweep age `SWEEP_AGE` ticks plus half a tick,
//!   so a record of `SWEEP_AGE` ticks stays and one of `SWEEP_AGE + 1` ticks ends
//!   (`unknown_result`). A late completion of a swept record changes nothing.
//! - At the end of a trace, the upstream answers each waiting request.
//!
//! Names (T080; spec US2 scenario 3): each code state and event that the test sees maps to a model
//! name in [`CODE_TO_MODEL`]: the answers of `consume_run_token`, the audit outcomes, and the HTTP
//! statuses of the proxy. A name that the table does not have fails the step and names it.
//!
//! Canary values only (FR-016): each token is the text `canary-token-<run id>-<n>`, the credential
//! is `canary-credential`; only the SHA-256 hash of a token reaches the database. No output shows a
//! token or a hash.
//!
//! Determinism (T030; contracts/check-cli.md "Reproducibility"): one runtime connection for the
//! token steps, calls in trace order, one request moving at a time, no retries. Each trace uses its own run id. A differing step is run again with the
//! same seed on a new database before it is reported. Report: the seed, the batch and its seed,
//! the trace, the failing step, the trace length so far, the action sequence, the model state, and
//! the observed state.
//!
//! Batches (weekly run 48971489454): `quint run` holds all its traces in its JavaScript heap, about
//! 0.7 MiB per trace of this model (1,000 traces: 0.8 GiB resident). At 10,000 traces (`full`) it
//! hit the heap limit of Node (about 4 GiB) before trace 0. So the test asks Quint for at most
//! `CONFORMANCE_QUINT_BATCH` traces per call and replays each batch with the same driver and
//! database. Batch 0 uses the seed itself, so a run of up to one batch replays the same traces as
//! one call; batch k uses a seed derived from it ([`batch_seed`]). `QUINT_SEED` repeats all batches.
//!
//! Setup: `CREDENTIAL_BROKER_TEST_DATABASE_URL` (superuser URL; `task conformance` starts a
//! throwaway PostgreSQL), and `quint` on `PATH` (`task verify:setup`). Environment:
//! `CONFORMANCE_TRACES` (default 1000, SC-003), `CONFORMANCE_STEPS` (default 25),
//! `CONFORMANCE_QUINT_BATCH` (default 1000), `QUINT_SEED`.
//! The test is `#[ignore]`: `task conformance` runs it, `cargo test` does not need Quint.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::str::FromStr;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{Request, State as AxumState};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use credential_broker::{BrokerConfig, CredentialKind};
use tokio::sync::{mpsc, oneshot};
use tower::ServiceExt;

use quint_connect::runner::{self, RunConfig};
use quint_connect::{Driver, Result, State, Step, switch};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgRow};
use sqlx::{Connection, PgConnection, PgPool, Row};

const CREATE_DATABASE: &str = include_str!("../integration/sql/create_database.sql");
const REVOKE_ACTIVE: &str = include_str!("../../queries/tokens/revoke_active.sql");
const INSERT_TOKEN: &str = include_str!("../../queries/tokens/insert.sql");
const CONSUME: &str = include_str!("../../queries/proxy/consume.sql");
const COMPLETE_USE: &str = include_str!("../../queries/proxy/complete_use.sql");
const EXPIRE_TOKEN: &str = include_str!("sql/expire_token.sql");
const LAST_RECORD: &str = include_str!("sql/last_record.sql");
const RECORD_OUTCOME: &str = include_str!("sql/record_outcome.sql");
const REVOKE_BEGIN_USE: &str = include_str!("sql/revoke_begin_use.sql");
const GRANT_BEGIN_USE: &str = include_str!("sql/grant_begin_use.sql");
const TOKEN_STATE: &str = include_str!("sql/token_state.sql");
const AUDIT_RECORDS: &str = include_str!("sql/audit_records.sql");
const AGE_PENDING: &str = include_str!("sql/age_pending.sql");
const SPEC: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/verification/run_tokens_mbt.qnt"
);
const REQUEST_LIMIT: i32 = 2;
const TOKEN_TTL_SECONDS: f64 = 3600.0;
const REQUESTS: i64 = 3;
/// One model tick in seconds (`tick`).
const TICK_SECONDS: f64 = 60.0;
/// `SWEEP_AGE` of run_tokens.qnt in ticks.
const SWEEP_AGE_TICKS: u64 = 2;
/// The canary credential of the proxy (FR-016). The upstream must see it, never a run token.
const CREDENTIAL: &str = "canary-credential";
/// The request id q of the model, in a header that the proxy forwards to the upstream.
const REQUEST_HEADER: &str = "x-conformance-request";
/// `run_id` of the audit record of a request without a known token (`proxy::UNKNOWN_RUN_ID`).
const UNKNOWN_RUN_ID: &str = "unknown";
/// Longest wait for the proxy or the upstream in one step.
const STEP_WAIT: Duration = Duration::from_secs(30);
/// The model of the conformance test: the names of [`CODE_TO_MODEL`] must occur in it.
const MODEL: &str = include_str!("../../verification/run_tokens.qnt");

/// Each code state and event that the test sees, and its name in `run_tokens.qnt` (T080).
const CODE_TO_MODEL: &[(&str, &str)] = &[
    // Answers of consume_run_token (`consumed`).
    ("consume::ok", "ok"),
    ("consume::rejected_limit", "rejected_limit"),
    ("consume::rejected_token", "rejected_token"),
    // Outcomes of credential_use_records (`audit`).
    ("audit::pending", "pending"),
    ("audit::forwarded", "forwarded"),
    ("audit::upstream_error", "upstream_error"),
    ("audit::client_error", "client_error"),
    ("audit::rejected_token", "rejected_token"),
    ("audit::rejected_limit", "rejected_limit"),
    ("audit::unknown_result", "unknown_result"),
    // HTTP statuses of the proxy: the step that ends the request.
    ("proxy::403", "requestCheck"),
    ("proxy::503", "beginUseFails"),
    ("proxy::200", "complete"),
    ("proxy::502", "complete"),
    ("proxy::400", "complete"),
];

/// The model name of a code state or event; an error that names it if the model has none.
fn model_name(code: &str) -> Result<&'static str> {
    CODE_TO_MODEL
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, m)| *m)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "unknown code state or event `{code}`: run_tokens.qnt has no name for it (T080)"
            )
        })
}

thread_local! {
    /// The last model state that quint-connect compared (for the report).
    static MODEL_STATE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// One token as the model holds it (`run_tokens.qnt`, type `Token`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct TokenView {
    revoked: bool,
    expired: bool,
    count: i64,
}

/// The compared part of the model state.
#[derive(Debug, PartialEq, Eq, Deserialize)]
struct TokensState {
    #[serde(rename = "run_tokens_mbt::run_tokens::tokens")]
    tokens: BTreeMap<String, Vec<TokenView>>,
    #[serde(rename = "run_tokens_mbt::run_tokens::consumed")]
    consumed: String,
    #[serde(rename = "run_tokens_mbt::run_tokens::audit")]
    audit: BTreeMap<i64, String>,
}

/// The driver of one batch: the same driver for all batches of a replay (see "Batches").
impl State<&mut TokensDriver> for TokensState {
    fn from_driver(driver: &&mut TokensDriver) -> Result<Self> {
        <Self as State<TokensDriver>>::from_driver(driver)
    }

    fn from_spec(value: itf::Value) -> Result<Self> {
        <Self as State<TokensDriver>>::from_spec(value)
    }
}

impl State<TokensDriver> for TokensState {
    fn from_driver(driver: &TokensDriver) -> Result<Self> {
        let observed = driver.observe()?;
        driver.log.borrow_mut().observed = format!("{observed:#?}");
        Ok(observed)
    }

    fn from_spec(value: itf::Value) -> Result<Self> {
        let state = Self::deserialize(value)?;
        MODEL_STATE.with(|m| *m.borrow_mut() = format!("{state:#?}"));
        Ok(state)
    }
}

#[derive(Default)]
struct Log {
    trace: usize,
    steps: Vec<String>,
    observed: String,
}

struct TokensDriver {
    rt: Rc<tokio::runtime::Runtime>,
    /// Connects as `credential_broker_runtime`, as the service.
    pool: PgPool,
    /// Superuser on the test database: the expiry step and the observation.
    admin: RefCell<PgConnection>,
    log: Rc<RefCell<Log>>,
    run_id: String,
    /// The hash of token n (index n - 1), in issue order.
    hashes: Vec<[u8; 32]>,
    consumed: String,
    /// The record id of each request that has one.
    records: BTreeMap<i64, i32>,
    /// The model proxy (T079).
    proxy: Proxy,
    /// The requests that wait at the upstream.
    in_flight: BTreeMap<i64, InFlight>,
    /// The requests that the model has forwarded (`requests` is `forwarded`).
    forwarded: std::collections::BTreeSet<i64>,
}

/// A request that reached the fake upstream: its id and its credential header.
struct Arrival {
    q: i64,
    credential: Option<String>,
    /// The status the upstream answers with.
    reply: oneshot::Sender<u16>,
}

/// The proxy router, and the requests that reach the fake upstream behind it.
struct Proxy {
    router: axum::Router,
    arrivals: mpsc::UnboundedReceiver<Arrival>,
}

/// The client side of a streamed request body: dropping it ends the body, an error breaks it.
type BodySender = mpsc::Sender<std::result::Result<Bytes, std::io::Error>>;

/// A request that waits at the upstream.
struct InFlight {
    /// The client body; `None` ends it. Sending an error breaks it.
    body: Option<BodySender>,
    reply: oneshot::Sender<u16>,
    response: tokio::task::JoinHandle<Response>,
    /// The audit outcome of the request when the upstream got it ("" for no record).
    at_forward: String,
}

/// The fake upstream: tells the test about each request and answers with the status it gets.
fn upstream(
    AxumState(tx): AxumState<mpsc::UnboundedSender<Arrival>>,
    req: Request,
) -> impl std::future::Future<Output = Response> + Send {
    let header = |name: &str| {
        req.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let (q, credential) = (
        header(REQUEST_HEADER)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        header("x-api-key"),
    );
    // The body stays unread: the request waits in the returned future, as at a slow upstream.
    drop(req);
    let (reply, answer) = oneshot::channel();
    let _ = tx.send(Arrival {
        q,
        credential,
        reply,
    });
    // The request is read before the future starts, so the future holds no body (Send).
    async move {
        match answer.await {
            Ok(status) => (
                StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
                "{}",
            )
                .into_response(),
            Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }
}

impl Driver for &mut TokensDriver {
    type State = TokensState;

    fn step(&mut self, step: &Step) -> Result {
        (**self).step(step)
    }
}

impl Driver for TokensDriver {
    type State = TokensState;

    fn step(&mut self, step: &Step) -> Result {
        let line = format!(
            "{} {}",
            step.action_taken,
            step.nondet_picks.to_string().replace('\n', " ")
        );
        self.log.borrow_mut().steps.push(line);
        switch!(step {
            init => self.init(),
            issueStep(r: String) => self.issue(&r)?,
            revokeStep(r: String) => self.revoke(&r)?,
            expireStep(r: String, n: i64) => self.expire(&r, n)?,
            consumeStep(r: String, n: i64) => self.consume(&r, n)?,
            requestCheckStep(q: i64, o: String) => self.request_check(q, &o)?,
            beginUseStep(q: i64) => self.begin_use(q)?,
            beginUseFailsStep(q: i64) => self.begin_use_fails(q)?,
            forwardStep(q: i64) => self.forward(q)?,
            completeStep(q: i64, o: String) => self.complete(q, &o)?,
            tickStep => self.tick()?,
            sweepStep => self.sweep()?,
        })
    }
}

fn binds<'q>(
    mut query: sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>,
    values: Vec<Bind>,
) -> sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments> {
    for v in values {
        query = match v {
            Bind::Text(s) => query.bind(s),
            Bind::Bytes(b) => query.bind(b),
            Bind::Int(i) => query.bind(i),
            Bind::Float(f) => query.bind(f),
            Bind::NullInt => query.bind(None::<i32>),
        };
    }
    query
}

enum Bind {
    Text(String),
    Bytes(Vec<u8>),
    Int(i32),
    Float(f64),
    NullInt,
}

impl TokensDriver {
    fn init(&mut self) {
        let mut log = self.log.borrow_mut();
        log.trace += 1;
        log.steps.clear();
        log.steps.push("init".into());
        self.run_id = format!("conformance-{}", uuid::Uuid::now_v7().simple());
        self.hashes.clear();
        self.consumed.clear();
        self.records.clear();
        self.forwarded.clear();
        drop(log);
        // The requests of the last trace: the upstream answers each one.
        for (_, f) in std::mem::take(&mut self.in_flight) {
            drop(f.body);
            let _ = f.reply.send(200);
            let _ = self.rt.block_on(f.response);
        }
        while self.proxy.arrivals.try_recv().is_ok() {}
    }

    fn check_run(r: &str) -> Result {
        anyhow::ensure!(r == "r1", "unknown run {r:?} in the model");
        Ok(())
    }

    fn hash(&self, n: i64) -> Result<Vec<u8>> {
        let i = usize::try_from(n - 1)?;
        let hash = self.hashes.get(i);
        anyhow::ensure!(hash.is_some(), "token {n} was not issued");
        Ok(hash.map(|h| h.to_vec()).unwrap_or_default())
    }

    /// Runs one statement of a reviewed `.sql` file as the runtime role.
    fn sql(&self, sql: &'static str, values: Vec<Bind>) -> Result<Vec<PgRow>> {
        let query = binds(sqlx::query(sql), values); // sql-check: allow runs text of a reviewed .sql file via include_str!
        Ok(self.rt.block_on(query.fetch_all(&self.pool))?)
    }

    /// Runs one statement of a reviewed `.sql` file as the admin (test only).
    fn admin_sql(&self, sql: &'static str, values: Vec<Bind>) -> Result<Vec<PgRow>> {
        let query = binds(sqlx::query(sql), values); // sql-check: allow runs text of a reviewed .sql file via include_str!
        let mut conn = self.admin.borrow_mut();
        Ok(self.rt.block_on(query.fetch_all(&mut *conn))?)
    }

    fn issue(&mut self, r: &str) -> Result {
        Self::check_run(r)?;
        let token = format!("canary-token-{}-{}", self.run_id, self.hashes.len() + 1);
        let hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        let run_id = self.run_id.clone();
        let pool = self.pool.clone();
        self.rt.block_on(async move {
            let mut tx = pool.begin().await?;
            binds(sqlx::query(REVOKE_ACTIVE), vec![Bind::Text(run_id.clone())]) // sql-check: allow runs text of a reviewed .sql file via include_str!
                .execute(&mut *tx)
                .await?;
            binds(
                sqlx::query(INSERT_TOKEN), // sql-check: allow runs text of a reviewed .sql file via include_str!
                vec![
                    Bind::Bytes(hash.to_vec()),
                    Bind::Text(run_id),
                    Bind::Float(TOKEN_TTL_SECONDS),
                    Bind::Int(REQUEST_LIMIT),
                ],
            )
            .fetch_one(&mut *tx)
            .await?;
            tx.commit().await?;
            anyhow::Ok(())
        })?;
        self.hashes.push(hash);
        Ok(())
    }

    fn revoke(&mut self, r: &str) -> Result {
        Self::check_run(r)?;
        self.sql(REVOKE_ACTIVE, vec![Bind::Text(self.run_id.clone())])?;
        Ok(())
    }

    fn expire(&mut self, r: &str, n: i64) -> Result {
        Self::check_run(r)?;
        let hash = self.hash(n)?;
        self.admin_sql(EXPIRE_TOKEN, vec![Bind::Bytes(hash)])?;
        Ok(())
    }

    fn consume(&mut self, r: &str, n: i64) -> Result {
        Self::check_run(r)?;
        let hash = self.hash(n)?;
        let rows = self.sql(CONSUME, vec![Bind::Bytes(hash)])?;
        anyhow::ensure!(
            rows.len() == 1,
            "consume_run_token returned {} rows",
            rows.len()
        );
        let outcome: String = rows[0].try_get("outcome!")?;
        let run_id: Option<String> = rows[0].try_get("run_id")?;
        anyhow::ensure!(
            (outcome == "rejected_token") == run_id.is_none(),
            "consume_run_token: outcome {outcome:?} with run_id present = {}",
            run_id.is_some()
        );
        self.consumed = model_name(&format!("consume::{outcome}"))?.to_owned();
        Ok(())
    }

    /// The run of request q: its own run, so the requests share no token row with the token steps.
    fn request_run(&self, q: i64) -> Result<String> {
        anyhow::ensure!(
            (1..=REQUESTS).contains(&q),
            "unknown request {q} in the model"
        );
        Ok(format!("{}-q{q}", self.run_id))
    }

    /// Issues the token of request q (limit 1). Returns the canary token text.
    fn request_token(&self, q: i64) -> Result<String> {
        let run = self.request_run(q)?;
        let token = format!("canary-token-{run}");
        let hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        self.sql(
            INSERT_TOKEN,
            vec![
                Bind::Bytes(hash.to_vec()),
                Bind::Text(run),
                Bind::Float(TOKEN_TTL_SECONDS),
                Bind::Int(1),
            ],
        )?;
        Ok(token)
    }

    /// The newest audit record of a run: its id and outcome.
    fn last_record(&self, run: &str) -> Result<Option<(i32, String)>> {
        let rows = self.admin_sql(LAST_RECORD, vec![Bind::Text(run.to_owned())])?;
        rows.first()
            .map(|row| Ok((row.try_get("id")?, row.try_get("outcome")?)))
            .transpose()
    }

    /// Sends request q to the proxy, with a streamed body that stays open.
    fn send(&self, q: i64, token: &str) -> Result<(BodySender, tokio::task::JoinHandle<Response>)> {
        let (body, chunks) = mpsc::channel(4);
        body.try_send(Ok(Bytes::from_static(b"{}")))?;
        let stream = futures_util::stream::unfold(chunks, |mut rx| async move {
            rx.recv().await.map(|chunk| (chunk, rx))
        });
        let request = Request::builder()
            .method("POST")
            .uri("/v1/messages")
            .header("x-api-key", token)
            .header(REQUEST_HEADER, q.to_string())
            .header("content-type", "application/json")
            .header("transfer-encoding", "chunked")
            .body(Body::from_stream(stream))?;
        let router = self.proxy.router.clone();
        let response = self.rt.spawn(async move {
            router
                .oneshot(request)
                .await
                .unwrap_or_else(|never| match never {})
        });
        Ok((body, response))
    }

    /// Waits for the proxy answer of a request that must not reach the upstream: its status.
    fn answer_without_forward(
        &mut self,
        q: i64,
        response: tokio::task::JoinHandle<Response>,
    ) -> Result<u16> {
        let arrivals = &mut self.proxy.arrivals;
        let outcome = self.rt.block_on(async {
            tokio::time::timeout(STEP_WAIT, async {
                tokio::select! {
                    answer = response => Ok(answer),
                    arrival = arrivals.recv() => Err(arrival),
                }
            })
            .await
        });
        match outcome {
            Ok(Ok(answer)) => Ok(answer?.status().as_u16()),
            Ok(Err(arrival)) => {
                if let Some(a) = arrival {
                    let _ = a.reply.send(200);
                }
                anyhow::bail!(
                    "request {q} reached the upstream (P-AUDIT-01: no forward without a pending record)"
                )
            }
            Err(_) => anyhow::bail!("the proxy did not answer request {q} in {STEP_WAIT:?}"),
        }
    }

    fn request_check(&mut self, q: i64, outcome: &str) -> Result {
        let run = self.request_run(q)?;
        let (token, record_run) = match outcome {
            "ok" => return Ok(()),
            "rejected_limit" => {
                let token = self.request_token(q)?;
                let hash = Sha256::digest(token.as_bytes()).to_vec();
                self.sql(CONSUME, vec![Bind::Bytes(hash)])?;
                (token, run)
            }
            "rejected_token" => (
                format!("canary-token-{run}-never-issued"),
                UNKNOWN_RUN_ID.to_owned(),
            ),
            other => anyhow::bail!("unknown check outcome {other:?} in the model"),
        };
        let (body, response) = self.send(q, &token)?;
        drop(body);
        let status = self.answer_without_forward(q, response)?;
        let step = model_name(&format!("proxy::{status}"))?;
        anyhow::ensure!(
            step == "requestCheck",
            "the proxy answered {status} to a token with check outcome {outcome}"
        );
        let (id, _) = self
            .last_record(&record_run)?
            .ok_or_else(|| anyhow::anyhow!("no audit record of the rejected request {q}"))?;
        self.records.insert(q, id);
        Ok(())
    }

    fn begin_use(&mut self, q: i64) -> Result {
        let run = self.request_run(q)?;
        let token = self.request_token(q)?;
        let (body, mut response) = self.send(q, &token)?;
        let arrivals = &mut self.proxy.arrivals;
        let arrival = self.rt.block_on(async {
            tokio::time::timeout(STEP_WAIT, async {
                tokio::select! {
                    arrival = arrivals.recv() => Ok(arrival),
                    answer = &mut response => Err(answer),
                }
            })
            .await
        });
        let arrival = match arrival {
            Ok(Ok(Some(a))) => a,
            Ok(Ok(None)) => anyhow::bail!("the fake upstream stopped"),
            Ok(Err(answer)) => anyhow::bail!(
                "the proxy answered request {q} with {} before a forward",
                answer?.status()
            ),
            Err(_) => anyhow::bail!("request {q} did not reach the upstream in {STEP_WAIT:?}"),
        };
        anyhow::ensure!(
            arrival.q == q,
            "the upstream got request {}, not {q}",
            arrival.q
        );
        anyhow::ensure!(
            arrival.credential.as_deref() == Some(CREDENTIAL),
            "the upstream did not get the canary credential in place of the run token"
        );
        // The proxy waits for the upstream now: the record is as it was at the forward.
        let at_forward = match self.last_record(&run)? {
            Some((id, outcome)) => {
                self.records.insert(q, id);
                model_name(&format!("audit::{outcome}"))?.to_owned()
            }
            None => String::new(),
        };
        self.in_flight.insert(
            q,
            InFlight {
                body: Some(body),
                reply: arrival.reply,
                response,
                at_forward,
            },
        );
        Ok(())
    }

    fn begin_use_fails(&mut self, q: i64) -> Result {
        let run = self.request_run(q)?;
        let token = self.request_token(q)?;
        self.admin_sql(REVOKE_BEGIN_USE, vec![])?;
        let sent = self.send(q, &token);
        let status = sent.and_then(|(body, response)| {
            drop(body);
            self.answer_without_forward(q, response)
        });
        self.admin_sql(GRANT_BEGIN_USE, vec![])?;
        let status = status?;
        let step = model_name(&format!("proxy::{status}"))?;
        anyhow::ensure!(
            step == "beginUseFails",
            "the proxy answered {status} when the pending record failed"
        );
        anyhow::ensure!(
            self.last_record(&run)?.is_none(),
            "the proxy wrote an audit record for request {q} after the pending record failed"
        );
        Ok(())
    }

    fn forward(&mut self, q: i64) -> Result {
        let f = self
            .in_flight
            .get(&q)
            .ok_or_else(|| anyhow::anyhow!("forward of request {q}: it is not at the upstream"))?;
        anyhow::ensure!(
            f.at_forward == "pending",
            "P-AUDIT-01: request {q} reached the upstream with the audit record {:?}, not pending",
            f.at_forward
        );
        self.forwarded.insert(q);
        Ok(())
    }

    fn complete(&mut self, q: i64, outcome: &str) -> Result {
        let (status, client_break) = match outcome {
            "forwarded" => (200, false),
            "upstream_error" => (502, false),
            "client_error" => (400, true),
            other => anyhow::bail!("unknown complete outcome {other:?} in the model"),
        };
        if self.forwarded.remove(&q) {
            let mut f = self
                .in_flight
                .remove(&q)
                .ok_or_else(|| anyhow::anyhow!("request {q} is not at the upstream"))?;
            if client_break {
                let body = f.body.take().ok_or_else(|| anyhow::anyhow!("no body"))?;
                body.try_send(Err(std::io::Error::other(
                    "conformance: client body breaks",
                )))?;
                drop(body);
            } else {
                drop(f.body.take());
                let _ = f.reply.send(status);
            }
            let answer = self
                .rt
                .block_on(async { tokio::time::timeout(STEP_WAIT, f.response).await })
                .map_err(|_| anyhow::anyhow!("the proxy did not answer request {q}"))??;
            let got = answer.status().as_u16();
            model_name(&format!("proxy::{got}"))?;
            anyhow::ensure!(
                got == status,
                "the proxy answered {got} to the outcome {outcome} (expected {status})"
            );
            // Read the body to its end, as a client does.
            let _ = self
                .rt
                .block_on(axum::body::to_bytes(answer.into_body(), 1 << 16));
            return Ok(());
        }
        // Another caller completes the record (the model allows it at any time).
        let status = if client_break {
            Bind::NullInt
        } else {
            Bind::Int(i32::from(status))
        };
        let id = self.records.get(&q).copied().unwrap_or(-1);
        let rows = self.sql(
            COMPLETE_USE,
            vec![Bind::Int(id), status, Bind::Text(outcome.to_owned())],
        )?;
        anyhow::ensure!(
            rows.len() == 1,
            "complete_credential_use returned {} rows",
            rows.len()
        );
        Ok(())
    }

    /// `tick`: each pending record of the trace's requests gets one tick older.
    fn tick(&mut self) -> Result {
        let pattern = format!("{}-q%", self.run_id);
        self.admin_sql(
            AGE_PENDING,
            vec![Bind::Text(pattern), Bind::Float(TICK_SECONDS)],
        )?;
        Ok(())
    }

    /// `sweep`: the sweep of the service, with the model's sweep age plus half a tick.
    fn sweep(&mut self) -> Result {
        let tick = Duration::from_secs_f64(TICK_SECONDS);
        let min_age = tick * u32::try_from(SWEEP_AGE_TICKS)? + tick / 2;
        let pool = self.pool.clone();
        self.rt
            .block_on(credential_broker::sweep::end_stale(&pool, min_age))?;
        Ok(())
    }

    fn observe(&self) -> Result<TokensState> {
        let mut tokens = Vec::new();
        for hash in &self.hashes {
            let rows = self.admin_sql(TOKEN_STATE, vec![Bind::Bytes(hash.to_vec())])?;
            let row = rows
                .first()
                .ok_or_else(|| anyhow::anyhow!("an issued token is not stored"))?;
            tokens.push(TokenView {
                revoked: row.try_get("revoked")?,
                expired: row.try_get("expired")?,
                count: i64::from(row.try_get::<i32, _>("request_count")?),
            });
        }
        // The token steps write no audit record; each request writes at most one, on its own run.
        let rows = self.admin_sql(AUDIT_RECORDS, vec![Bind::Text(self.run_id.clone())])?;
        anyhow::ensure!(
            rows.is_empty(),
            "{} audit records belong to no request of the model",
            rows.len()
        );
        let mut audit = BTreeMap::new();
        for q in 1..=REQUESTS {
            let rows = self.admin_sql(AUDIT_RECORDS, vec![Bind::Text(self.request_run(q)?)])?;
            anyhow::ensure!(
                rows.len() <= 1,
                "request {q} has {} audit records",
                rows.len()
            );
            let outcome = match self.records.get(&q) {
                None => String::new(),
                Some(id) => {
                    let rows = self.admin_sql(RECORD_OUTCOME, vec![Bind::Int(*id)])?;
                    let outcome: String = rows
                        .first()
                        .ok_or_else(|| anyhow::anyhow!("the record of request {q} is gone"))?
                        .try_get("outcome")?;
                    model_name(&format!("audit::{outcome}"))?.to_owned()
                }
            };
            audit.insert(q, outcome);
        }
        Ok(TokensState {
            tokens: BTreeMap::from([("r1".to_owned(), tokens)]),
            consumed: self.consumed.clone(),
            audit,
        })
    }
}

/// A new database with the migrations: a runtime pool (one connection), an admin connection, and
/// the model proxy with its own runtime pool.
async fn new_database() -> (PgPool, PgConnection, Proxy) {
    let url = std::env::var("CREDENTIAL_BROKER_TEST_DATABASE_URL").expect(
        "CREDENTIAL_BROKER_TEST_DATABASE_URL is not set (task conformance starts PostgreSQL)",
    );
    let admin =
        PgConnectOptions::from_str(&url).expect("CREDENTIAL_BROKER_TEST_DATABASE_URL is not valid");
    let name = format!("credential_broker_mbt_{}", uuid::Uuid::now_v7().simple());
    let mut conn = PgConnection::connect_with(&admin)
        .await
        .expect("connect as admin");
    let sql: &'static str = Box::leak(CREATE_DATABASE.replace("{db}", &name).into_boxed_str());
    sqlx::query(sql) // sql-check: allow runs text of a reviewed .sql file via include_str!
        .execute(&mut conn)
        .await
        .expect("create the test database");
    conn.close().await.expect("close");
    let options = admin.database(&name);
    let mut migrated = PgConnection::connect_with(&options).await.expect("connect");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    Migrator::new(dir.as_path())
        .await
        .expect("read migrations")
        .run(&mut migrated)
        .await
        .expect("migrations");
    let runtime = options.options([("role", "credential_broker_runtime")]);
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(runtime.clone())
        .await
        .expect("connect as credential_broker_runtime");
    let proxy_pool = PgPoolOptions::new()
        .max_connections(2)
        .connect_with(runtime)
        .await
        .expect("connect the proxy as credential_broker_runtime");
    (pool, migrated, start_proxy(proxy_pool).await)
}

/// The fake upstream on a local port, and the proxy router in front of it (canary credential).
async fn start_proxy(pool: PgPool) -> Proxy {
    let (tx, arrivals) = mpsc::unbounded_channel();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind the fake upstream");
    let addr = listener.local_addr().expect("address");
    let app = axum::Router::new().fallback(upstream).with_state(tx);
    tokio::spawn(async move { axum::serve(listener, app).await.expect("fake upstream") });
    let config = BrokerConfig {
        upstream_base_url: format!("http://{addr}"),
        credential: CREDENTIAL.to_owned(),
        credential_kind: CredentialKind::ApiKey,
        token_ttl: Duration::from_secs(3600),
        request_limit: 1,
    };
    Proxy {
        router: credential_broker::app(config, pool).proxy,
        arrivals,
    }
}

fn env_number(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn seed() -> String {
    std::env::var("QUINT_SEED")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(runner::gen_random_seed)
}

/// The Quint seed of batch `batch` of a replay with `seed` (see "Batches"): `seed` itself for
/// batch 0, else a SplitMix64 mix of the seed number plus the batch, as a decimal below 2^31.
/// `seed`: decimal or `0x` hex (quint-connect); other text: its FNV-1a hash.
fn batch_seed(seed: &str, batch: usize) -> String {
    if batch == 0 {
        return seed.to_owned();
    }
    let base = match seed.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => seed.parse().ok(),
    }
    .unwrap_or_else(|| {
        seed.bytes().fold(0xcbf2_9ce4_8422_2325, |h: u64, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
    });
    let mut z = base.wrapping_add((batch as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) & 0x7fff_ffff).to_string()
}

/// Replays `traces` traces of the model with `seed`, in batches of `CONFORMANCE_QUINT_BATCH`. Returns the failure report, if any.
fn replay(seed: &str, traces: usize, steps: usize) -> Option<String> {
    let rt = Rc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime"),
    );
    let (pool, admin, proxy) = rt.block_on(new_database());
    let log = Rc::new(RefCell::new(Log::default()));
    let mut driver = TokensDriver {
        rt,
        pool,
        admin: RefCell::new(admin),
        log: log.clone(),
        run_id: String::new(),
        hashes: Vec::new(),
        consumed: String::new(),
        records: BTreeMap::new(),
        proxy,
        in_flight: BTreeMap::new(),
        forwarded: std::collections::BTreeSet::new(),
    };
    let size = env_number("CONFORMANCE_QUINT_BATCH", 1000).max(1);
    let (mut done, mut batch) = (0, 0);
    let (batch, failed_seed, error) = loop {
        if done >= traces {
            return None;
        }
        let n = size.min(traces - done);
        let seed = batch_seed(seed, batch);
        let config = runner::Config {
            test_name: format!("run_tokens conformance, batch {batch}"),
            gen_config: RunConfig {
                spec: SPEC.to_owned(),
                main: Some("run_tokens_mbt".to_owned()),
                init: None,
                step: None,
                max_samples: Some(n),
                max_steps: Some(steps),
                seed: seed.clone(),
            },
        };
        if let Err(error) = runner::run_test(&mut driver, config) {
            break (batch, seed, error);
        }
        done += n;
        batch += 1;
    };
    let log = log.borrow();
    let mut report = format!(
        "conformance run_tokens: FAIL seed={seed} batch={batch} batch_seed={failed_seed} trace={} step={} length={}\n{error:#}\n",
        log.trace,
        log.steps.len().saturating_sub(1),
        log.steps.len()
    );
    for (i, s) in log.steps.iter().enumerate() {
        report += &format!("  {i:>3} {s}\n");
    }
    report += &format!(
        "model state:\n{}\nobserved state:\n{}\n",
        MODEL_STATE.with(|m| m.borrow().clone()),
        log.observed
    );
    Some(report)
}

#[test]
#[ignore = "needs quint and PostgreSQL: task conformance"]
fn run_tokens_conform_to_the_model() {
    let traces = env_number("CONFORMANCE_TRACES", 1000);
    let steps = env_number("CONFORMANCE_STEPS", 25);
    let seed = seed();
    println!("conformance run_tokens: {traces} traces of up to {steps} steps, seed={seed}");
    let Some(report) = replay(&seed, traces, steps) else {
        println!("conformance run_tokens: pass, {traces} traces, seed={seed}");
        return;
    };
    // T030: run the same seed again on a new database before the report.
    let again = replay(&seed, traces, steps);
    let reproduced = match &again {
        Some(_) => "the same seed failed again on a new database",
        None => "the same seed passed on a new database: the failure is not deterministic",
    };
    panic!("{report}reproduced: {reproduced}");
}

/// T080 (spec US2 scenario 3): each code state and event of the test has a model name, and the
/// model has that name.
/// Batches (weekly run 48971489454): batch 0 keeps the seed; the other batches get other seeds,
/// the same ones for the same seed, in the range of a Quint seed.
#[test]
fn each_batch_has_its_own_repeatable_seed() {
    assert_eq!(batch_seed("45533342", 0), "45533342");
    assert_eq!(batch_seed("0x1f", 0), "0x1f");
    let seeds: std::collections::BTreeSet<String> =
        (0..10).map(|b| batch_seed("45533342", b)).collect();
    assert_eq!(seeds.len(), 10, "{seeds:?}");
    assert_eq!(batch_seed("45533342", 3), batch_seed("45533342", 3));
    assert_eq!(batch_seed("0x1f", 2), batch_seed("31", 2));
    assert_ne!(batch_seed("1", 1), batch_seed("2", 1));
    assert_ne!(batch_seed("seed-a", 1), batch_seed("seed-b", 1));
    for b in 1..10 {
        let n: u64 = batch_seed("7", b).parse().expect("a decimal seed");
        assert!(n < 1 << 31);
    }
}

#[test]
fn each_code_state_and_event_has_a_name_in_the_model() {
    for (code, name) in CODE_TO_MODEL {
        assert_eq!(model_name(code).expect("a model name"), *name);
        assert!(
            MODEL.contains(&format!("\"{name}\"")) || MODEL.contains(&format!(" {name}(")),
            "run_tokens.qnt has no state or action {name:?} (code {code})"
        );
    }
    // Each outcome that the migrations allow has a name.
    for outcome in [
        "pending",
        "forwarded",
        "rejected_token",
        "rejected_limit",
        "upstream_error",
        "client_error",
        "unknown_result",
    ] {
        model_name(&format!("audit::{outcome}")).expect("audit outcome");
    }
}

/// T080 (spec US2 scenario 3): a code state or event that the model does not have fails, and the
/// failure names it.
#[test]
fn an_unknown_code_state_or_event_fails_with_its_name() {
    let err = model_name("audit::retried").expect_err("unknown audit outcome");
    assert!(err.to_string().contains("`audit::retried`"), "{err}");
    let err = model_name("proxy::429").expect_err("unknown proxy status");
    assert!(err.to_string().contains("`proxy::429`"), "{err}");
    let err = model_name("consume::rejected_expired").expect_err("unknown consume answer");
    assert!(
        err.to_string().contains("`consume::rejected_expired`"),
        "{err}"
    );
}
