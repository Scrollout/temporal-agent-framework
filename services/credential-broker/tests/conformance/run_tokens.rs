//! Conformance test of the run tokens and the audit records (spec 002, User Story 2, T028, T030;
//! research.md R3; spec FR-016).
//!
//! Quint generates traces of the run token model (`verification/run_tokens_mbt.qnt`, which
//! imports `verification/run_tokens.qnt`) with `quint run --mbt`. `quint-connect` replays each
//! trace step against the real SQL on PostgreSQL, with the production migrations and the runtime
//! role: `queries/tokens/*.sql`, `consume_run_token` (`queries/proxy/consume.sql`),
//! `begin_credential_use`, `complete_credential_use`, and `queries/proxy/insert_use_record.sql`.
//! After each step it compares the observed state with the model state: per token revoked,
//! expired, and its request count; the answer of the last consume; the outcome of each audit
//! record.
//!
//! Mapping of the model actions (run_tokens.qnt, "steps with their nondeterministic choices"):
//! - `issue`: `revoke_active.sql`, then `insert.sql`, in one transaction (as `tokens::store`).
//! - `revoke`: `revoke_active.sql`. `expire`: the test sets `expires_at` to the past
//!   (`tests/conformance/sql/expire_token.sql`, as the admin; the model has no clock).
//! - `consume`: `consume.sql` with the hash of token n.
//! - `requestCheck`: an `ok` check writes nothing; a rejection writes its final record
//!   (`insert_use_record.sql`). `beginUse`: `begin_use.sql`. `beginUseFails`, `forward`: no
//!   database call. `complete`: `complete_use.sql` on the record of the request (an unknown id if
//!   the request has none).
//!
//! Canary tokens only (FR-016): each token is the text `canary-token-<run id>-<n>`; only its SHA-256 hash
//! reaches the database. No output shows a token or a hash.
//!
//! Determinism (T030; contracts/check-cli.md "Reproducibility"): one runtime connection, calls in
//! trace order, no retries. Each trace uses its own run id. A differing step is run again with the
//! same seed on a new database before it is reported. Report: the seed, the trace, the failing
//! step, the trace length so far, the action sequence, the model state, and the observed state.
//!
//! Setup: `CREDENTIAL_BROKER_TEST_DATABASE_URL` (superuser URL; `task conformance` starts a
//! throwaway PostgreSQL), and `quint` on `PATH` (`task verify:setup`). Environment:
//! `CONFORMANCE_TRACES` (default 1000, SC-003), `CONFORMANCE_STEPS` (default 25), `QUINT_SEED`.
//! The test is `#[ignore]`: `task conformance` runs it, `cargo test` does not need Quint.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::str::FromStr;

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
const BEGIN_USE: &str = include_str!("../../queries/proxy/begin_use.sql");
const COMPLETE_USE: &str = include_str!("../../queries/proxy/complete_use.sql");
const INSERT_USE_RECORD: &str = include_str!("../../queries/proxy/insert_use_record.sql");
const EXPIRE_TOKEN: &str = include_str!("sql/expire_token.sql");
const TOKEN_STATE: &str = include_str!("sql/token_state.sql");
const AUDIT_RECORDS: &str = include_str!("sql/audit_records.sql");
const SPEC: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/verification/run_tokens_mbt.qnt"
);
const REQUEST_LIMIT: i32 = 2;
const TOKEN_TTL_SECONDS: f64 = 3600.0;
const REQUESTS: i64 = 3;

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
            beginUseFailsStep(q: i64) => self.no_call(q)?,
            forwardStep(q: i64) => self.no_call(q)?,
            completeStep(q: i64, o: String) => self.complete(q, &o)?,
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
        self.consumed = outcome;
        Ok(())
    }

    fn last_record(&self) -> Result<i32> {
        let rows = self.admin_sql(AUDIT_RECORDS, vec![Bind::Text(self.run_id.clone())])?;
        let last = rows
            .last()
            .map(|row| row.try_get::<i32, _>("id"))
            .transpose()?;
        last.ok_or_else(|| anyhow::anyhow!("no audit record after a write"))
    }

    fn request_check(&mut self, q: i64, outcome: &str) -> Result {
        if outcome == "ok" {
            return Ok(());
        }
        anyhow::ensure!(
            ["rejected_limit", "rejected_token"].contains(&outcome),
            "unknown check outcome {outcome:?} in the model"
        );
        self.sql(
            INSERT_USE_RECORD,
            vec![
                Bind::Text(self.run_id.clone()),
                Bind::NullInt,
                Bind::Text(outcome.to_owned()),
            ],
        )?;
        let id = self.last_record()?;
        self.records.insert(q, id);
        Ok(())
    }

    fn begin_use(&mut self, q: i64) -> Result {
        let rows = self.sql(BEGIN_USE, vec![Bind::Text(self.run_id.clone())])?;
        let id: i32 = rows
            .first()
            .ok_or_else(|| anyhow::anyhow!("begin_credential_use returned no row"))?
            .try_get("id!")?;
        self.records.insert(q, id);
        Ok(())
    }

    fn no_call(&mut self, q: i64) -> Result {
        anyhow::ensure!(
            (1..=REQUESTS).contains(&q),
            "unknown request {q} in the model"
        );
        Ok(())
    }

    fn complete(&mut self, q: i64, outcome: &str) -> Result {
        let status = match outcome {
            "forwarded" => Bind::Int(200),
            "upstream_error" => Bind::Int(502),
            "client_error" => Bind::NullInt,
            other => anyhow::bail!("unknown complete outcome {other:?} in the model"),
        };
        // A request without a record: an id that no record has.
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
        let rows = self.admin_sql(AUDIT_RECORDS, vec![Bind::Text(self.run_id.clone())])?;
        let mut outcomes = BTreeMap::new();
        for row in &rows {
            outcomes.insert(
                row.try_get::<i32, _>("id")?,
                row.try_get::<String, _>("outcome")?,
            );
        }
        let mut audit = BTreeMap::new();
        for q in 1..=REQUESTS {
            let outcome = self
                .records
                .get(&q)
                .and_then(|id| outcomes.remove(id))
                .unwrap_or_default();
            audit.insert(q, outcome);
        }
        anyhow::ensure!(
            outcomes.is_empty(),
            "{} audit records belong to no request of the model",
            outcomes.len()
        );
        Ok(TokensState {
            tokens: BTreeMap::from([("r1".to_owned(), tokens)]),
            consumed: self.consumed.clone(),
            audit,
        })
    }
}

/// A new database with the migrations: a runtime pool (one connection) and an admin connection.
async fn new_database() -> (PgPool, PgConnection) {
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
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.options([("role", "credential_broker_runtime")]))
        .await
        .expect("connect as credential_broker_runtime");
    (pool, migrated)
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

/// Replays `traces` traces of the model with `seed`. Returns the failure report, if any.
fn replay(seed: &str, traces: usize, steps: usize) -> Option<String> {
    let rt = Rc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime"),
    );
    let (pool, admin) = rt.block_on(new_database());
    let log = Rc::new(RefCell::new(Log::default()));
    let driver = TokensDriver {
        rt,
        pool,
        admin: RefCell::new(admin),
        log: log.clone(),
        run_id: String::new(),
        hashes: Vec::new(),
        consumed: String::new(),
        records: BTreeMap::new(),
    };
    let config = runner::Config {
        test_name: "run_tokens conformance".to_owned(),
        gen_config: RunConfig {
            spec: SPEC.to_owned(),
            main: Some("run_tokens_mbt".to_owned()),
            init: None,
            step: None,
            max_samples: Some(traces),
            max_steps: Some(steps),
            seed: seed.to_owned(),
        },
    };
    let error = runner::run_test(driver, config).err()?;
    let log = log.borrow();
    let mut report = format!(
        "conformance run_tokens: FAIL seed={seed} trace={} step={} length={}\n{error:#}\n",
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
