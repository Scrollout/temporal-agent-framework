//! Conformance test of the run store (spec 002, User Story 2, T027, T030; research.md R3).
//!
//! Quint generates traces of the run store model (`verification/run_store_mbt.qnt`, which imports
//! `verification/run_store.qnt`) with `quint run --mbt`. `quint-connect` replays each trace step
//! against the real `RunStore` (`internal/store`) on PostgreSQL, with the production migrations
//! and the runtime role. After each step it compares the observed state with the model state:
//! per run the state, the owner, the `ended_at` writes, the failure reason flag, `last_seq`, and
//! the stored chunks.
//!
//! Mapping of the model actions (run_store.qnt, "steps with their nondeterministic choices"):
//! - `startLock`, `startCount`, `startInsert`: one start transaction. `RunStore::start` runs it at
//!   `startCount` (lock, count, insert or refuse, commit). The run becomes visible at
//!   `startInsert`, where the test checks the decision against the model. Between the two, the
//!   run id is not yet returned to any caller, so no call can name it: the test sends no call for
//!   it (the model steps on it change nothing).
//! - `appendChunk`: `append_chunks` with one chunk. `setFinal`: `set_final_state`.
//! - `stopRead`, `stopWrite`: the two store calls of `internal/http/stop.rs` (read, then
//!   `set_final_state(stopped)`).
//! - `reconcileScan`, `reconcileEnd`: `stale_running` (age 0), then `set_final_state`.
//! - `endedWrites`: 0 without `ended_at`; 1 with the first `ended_at` seen; 2 if it changes.
//!
//! Determinism (T030; contracts/check-cli.md "Reproducibility"): one database connection, calls
//! in trace order, no retries. Each trace uses its own owner and new run ids, so traces share no
//! row. The model has no clock; `ended_at` is compared with its first value only. A differing
//! step is run again with the same seed on a new database before it is reported.
//! Report: the seed, the trace, the failing step, the trace length so far, the action sequence,
//! the model state, and the observed state.
//!
//! Setup: `CONTROL_API_TEST_DATABASE_URL` (superuser URL; `task conformance` starts a throwaway
//! PostgreSQL), and `quint` on `PATH` (`task verify:setup`). Environment: `CONFORMANCE_TRACES`
//! (default 1000, SC-003), `CONFORMANCE_STEPS` (default 25), `QUINT_SEED` (default: random).
//! The test is `#[ignore]`: `task conformance` runs it, `cargo test` does not need Quint.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::str::FromStr;

use control_api::store::{
    AppendOutcome, FinalOutcome, FinalState, RunState, RunStore, StartOutcome,
};
use quint_connect::runner::{self, RunConfig};
use quint_connect::{Driver, Result, State, Step, switch};
use serde::Deserialize;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, PgConnection};

const CREATE_DATABASE: &str = include_str!("../integration/sql/create_database.sql");
const SPEC: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/verification/run_store_mbt.qnt"
);
const RUN_LIMIT: u32 = 2;
const REASON: &str = "The run failed in its sandbox: conformance";

thread_local! {
    /// The last model state that quint-connect compared (for the report).
    static MODEL_STATE: RefCell<String> = const { RefCell::new(String::new()) };
}

/// One run as the model holds it (`run_store.qnt`, type `Run`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunView {
    state: String,
    owner: String,
    ended_writes: i64,
    reason: bool,
    last_seq: i64,
}

impl RunView {
    fn none() -> Self {
        Self {
            state: "none".into(),
            owner: String::new(),
            ended_writes: 0,
            reason: false,
            last_seq: 0,
        }
    }
}

/// The compared part of the model state.
#[derive(Debug, PartialEq, Eq, Deserialize)]
struct StoreState {
    #[serde(rename = "run_store_mbt::run_store::runs")]
    runs: BTreeMap<String, RunView>,
    #[serde(rename = "run_store_mbt::run_store::chunks")]
    chunks: BTreeMap<String, BTreeMap<i64, String>>,
}

impl State<StoreDriver> for StoreState {
    fn from_driver(driver: &StoreDriver) -> Result<Self> {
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

/// What the report needs: the current trace and its steps.
#[derive(Default)]
struct Log {
    trace: usize,
    steps: Vec<String>,
    observed: String,
}

/// A start transaction in flight (`startTx` of the model).
#[derive(Clone)]
enum Start {
    Locked,
    /// `RunStore::start` ran (it stored the run, or refused it at the limit).
    Counted,
}

struct StoreDriver {
    rt: Rc<tokio::runtime::Runtime>,
    store: RunStore,
    log: Rc<RefCell<Log>>,
    owner: String,
    ids: BTreeMap<String, String>,
    starts: BTreeMap<String, Start>,
    /// Runs whose start the model has committed (`startInsert`): their rows are observed.
    published: BTreeSet<String>,
    /// First `ended_at` seen per run, and whether it changed since.
    ended: RefCell<BTreeMap<String, (String, bool)>>,
    stop_pending: BTreeSet<String>,
    scan_pending: BTreeSet<String>,
}

impl Driver for StoreDriver {
    type State = StoreState;

    fn step(&mut self, step: &Step) -> Result {
        let line = format!(
            "{} {}",
            step.action_taken,
            step.nondet_picks.to_string().replace('\n', " ")
        );
        self.log.borrow_mut().steps.push(line);
        switch!(step {
            init => self.init(),
            startLockStep(r: String, o: String) => self.start_lock(r, o)?,
            startCountStep(r: String) => self.start_count(r)?,
            startInsertStep(r: String) => self.start_insert(r)?,
            appendChunkStep(r: String, s: i64, t: String) => self.append(r, s, t)?,
            setFinalStep(r: String, st: String, w: bool) => self.set_final(r, &st, w)?,
            stopReadStep(r: String) => self.stop_read(r)?,
            stopWriteStep(r: String) => self.stop_write(r)?,
            reconcileScanStep(r: String) => self.reconcile_scan(r)?,
            reconcileEndStep(r: String, st: String) => self.reconcile_end(r, &st)?,
        })
    }
}

fn final_state(st: &str, with_reason: bool) -> Result<FinalState> {
    Ok(match st {
        "completed" => FinalState::Completed,
        "stopped" => FinalState::Stopped,
        "failed" => FinalState::Failed {
            reason: with_reason.then(|| REASON.to_owned()),
        },
        other => anyhow::bail!("unknown final state {other:?} in the model"),
    })
}

impl StoreDriver {
    fn init(&mut self) {
        let mut log = self.log.borrow_mut();
        log.trace += 1;
        log.steps.clear();
        log.steps.push("init".into());
        self.owner = format!("conformance-{}", uuid::Uuid::now_v7().simple());
        self.ids.clear();
        self.starts.clear();
        self.published.clear();
        self.ended.borrow_mut().clear();
        self.stop_pending.clear();
        self.scan_pending.clear();
    }

    fn id(&mut self, r: &str) -> String {
        self.ids
            .entry(r.to_owned())
            .or_insert_with(|| uuid::Uuid::now_v7().to_string())
            .clone()
    }

    /// True if the run's start transaction is in flight: no caller knows its id yet.
    fn in_flight(&self, r: &str) -> bool {
        self.starts.contains_key(r) && !self.published.contains(r)
    }

    fn block<T>(&self, f: impl std::future::Future<Output = T>) -> T {
        self.rt.block_on(f)
    }

    fn start_lock(&mut self, r: String, o: String) -> Result {
        anyhow::ensure!(o == "o1", "unknown owner {o:?} in the model");
        anyhow::ensure!(!self.starts.contains_key(&r), "start of {r} twice");
        self.starts.insert(r, Start::Locked);
        Ok(())
    }

    fn start_count(&mut self, r: String) -> Result {
        anyhow::ensure!(
            matches!(self.starts.get(&r), Some(Start::Locked)),
            "startCount of {r} without startLock"
        );
        let id = self.id(&r);
        // The decision shows at startInsert: the run is stored (running) or not (none).
        match self.block(self.store.start(&self.owner, &id, "conformance", RUN_LIMIT))? {
            StartOutcome::Started(_) | StartOutcome::LimitReached => {}
        }
        self.starts.insert(r, Start::Counted);
        Ok(())
    }

    fn start_insert(&mut self, r: String) -> Result {
        anyhow::ensure!(
            matches!(self.starts.get(&r), Some(Start::Counted)),
            "startInsert of {r} without startCount"
        );
        // The observed state shows the run from now on; the comparison checks the decision.
        self.published.insert(r);
        Ok(())
    }

    fn append(&mut self, r: String, s: i64, t: String) -> Result {
        if self.in_flight(&r) {
            return Ok(());
        }
        let id = self.id(&r);
        let outcome = self.block(self.store.append_chunks(
            &self.owner,
            &id,
            &[(s, format!("text-{t}"))],
        ))?;
        if let AppendOutcome::Appended { inserted } = outcome {
            anyhow::ensure!(
                (0..=1).contains(&inserted),
                "append stored {inserted} chunks"
            );
        }
        Ok(())
    }

    fn write_final(&mut self, r: &str, state: FinalState) -> Result {
        if self.in_flight(r) {
            return Ok(());
        }
        let id = self.id(r);
        let outcome = self.block(self.store.set_final_state(&self.owner, &id, &state))?;
        if let FinalOutcome::Changed(run) | FinalOutcome::Unchanged(run) = outcome {
            anyhow::ensure!(run.state.is_final(), "set_final_state left the run running");
        }
        Ok(())
    }

    fn set_final(&mut self, r: String, st: &str, w: bool) -> Result {
        self.write_final(&r, final_state(st, w)?)
    }

    fn stop_read(&mut self, r: String) -> Result {
        if self.in_flight(&r) {
            return Ok(());
        }
        let id = self.id(&r);
        let run = self.block(self.store.get(&self.owner, &id))?;
        if run.is_some_and(|run| run.state == RunState::Running) {
            self.stop_pending.insert(r);
        }
        Ok(())
    }

    fn stop_write(&mut self, r: String) -> Result {
        anyhow::ensure!(
            self.stop_pending.remove(&r),
            "stopWrite of {r} without stopRead"
        );
        self.write_final(&r, FinalState::Stopped)
    }

    fn reconcile_scan(&mut self, r: String) -> Result {
        let id = self.id(&r);
        let stale = self.block(
            self.store
                .stale_running(&self.owner, std::time::Duration::ZERO),
        )?;
        anyhow::ensure!(
            stale.iter().any(|s| s.id == id),
            "the reconciler scan does not list the running run {r}"
        );
        self.scan_pending.insert(r);
        Ok(())
    }

    fn reconcile_end(&mut self, r: String, st: &str) -> Result {
        anyhow::ensure!(
            self.scan_pending.remove(&r),
            "reconcileEnd of {r} without reconcileScan"
        );
        self.write_final(&r, final_state(st, st == "failed")?)
    }

    /// The observed state of each model run: rows of the store, read through `RunStore`.
    fn observe(&self) -> Result<StoreState> {
        let mut runs = BTreeMap::new();
        let mut chunks = BTreeMap::new();
        for r in ["r1", "r2", "r3"] {
            let mut view = RunView::none();
            let mut stored = BTreeMap::new();
            if let (true, Some(id)) = (self.published.contains(r), self.ids.get(r)) {
                if let Some(run) = self.block(self.store.get(&self.owner, id))? {
                    let writes = match &run.ended_at {
                        None => 0,
                        Some(at) => {
                            let mut ended = self.ended.borrow_mut();
                            let entry = ended
                                .entry(r.to_owned())
                                .or_insert_with(|| (at.clone(), false));
                            if entry.0 != *at {
                                entry.1 = true;
                            }
                            if entry.1 { 2 } else { 1 }
                        }
                    };
                    view = RunView {
                        state: run.state.as_str().to_owned(),
                        owner: if run.owner_id == self.owner {
                            "o1".into()
                        } else {
                            run.owner_id.clone()
                        },
                        ended_writes: writes,
                        reason: run.failure_reason.is_some(),
                        last_seq: i64::from(run.last_seq),
                    };
                }
                for c in self.block(self.store.chunks_after(&self.owner, id, 0))? {
                    let text = c.text.strip_prefix("text-").unwrap_or(&c.text).to_owned();
                    stored.insert(i64::from(c.seq), text);
                }
            }
            runs.insert(r.to_owned(), view);
            chunks.insert(r.to_owned(), stored);
        }
        Ok(StoreState { runs, chunks })
    }
}

/// A new database with the migrations, and a store that connects as `control_api_runtime`.
async fn new_store() -> RunStore {
    let url = std::env::var("CONTROL_API_TEST_DATABASE_URL")
        .expect("CONTROL_API_TEST_DATABASE_URL is not set (task conformance starts PostgreSQL)");
    let admin =
        PgConnectOptions::from_str(&url).expect("CONTROL_API_TEST_DATABASE_URL is not valid");
    let name = format!("control_api_mbt_{}", uuid::Uuid::now_v7().simple());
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
    migrated.close().await.expect("close");
    // One connection: the calls run one after the other (T030).
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options.options([("role", "control_api_runtime")]))
        .await
        .expect("connect as control_api_runtime");
    RunStore::new(pool)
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
    let store = rt.block_on(new_store());
    let log = Rc::new(RefCell::new(Log::default()));
    let driver = StoreDriver {
        rt,
        store,
        log: log.clone(),
        owner: String::new(),
        ids: BTreeMap::new(),
        starts: BTreeMap::new(),
        published: BTreeSet::new(),
        ended: RefCell::new(BTreeMap::new()),
        stop_pending: BTreeSet::new(),
        scan_pending: BTreeSet::new(),
    };
    let config = runner::Config {
        test_name: "run_store conformance".to_owned(),
        gen_config: RunConfig {
            spec: SPEC.to_owned(),
            main: Some("run_store_mbt".to_owned()),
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
        "conformance run_store: FAIL seed={seed} trace={} step={} length={}\n{error:#}\n",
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
fn run_store_conforms_to_the_model() {
    let traces = env_number("CONFORMANCE_TRACES", 1000);
    let steps = env_number("CONFORMANCE_STEPS", 25);
    let seed = seed();
    println!("conformance run_store: {traces} traces of up to {steps} steps, seed={seed}");
    let Some(report) = replay(&seed, traces, steps) else {
        println!("conformance run_store: pass, {traces} traces, seed={seed}");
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
