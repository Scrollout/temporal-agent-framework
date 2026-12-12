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
//!   Wake-up (weekly code mutants, `append_chunks` line `inserted > 0`): the driver listens on the
//!   channel of the run (`run_channel`, as the event streams do) on its own connection. A stored
//!   chunk must wake the listeners of the run; an append that stores nothing (a known seq, a
//!   final or unknown run) must not. After the append, the driver sends a marker notification
//!   and reads up to it: PostgreSQL delivers notifications in commit order.
//!   Malformed id (weekly code mutants, `is_uuid`): each append step also appends to the run id
//!   with its last digit replaced by `g` (36 characters, not a UUID). The store must treat it as
//!   unknown (`NotFound`), as for a path id of a client, without a database error.
//! - `stopRead`, `stopWrite`: the two store calls of `internal/http/stop.rs` (read, then
//!   `set_final_state(stopped)`).
//! - `reconcileScan`, `reconcileEnd` (T079): one pass of the real reconciler
//!   (`reconcile::reconcile_once`, age 0) per scan, with a fake Temporal side ([`PassStarter`]).
//!   `reconcileScan` starts the pass. It lists the stale running runs and calls `start_run` of
//!   the scanned run; there the fake waits. A pass that ends without that call fails the step (the
//!   scan did not list the run). `reconcileEnd` answers it: the workflow exists and is closed with
//!   the state of the step. For `failed` on an even trace, the start is rejected instead (the
//!   other path to `failed`). The pass then stores the final state. Other runs of the pass get
//!   one answer per trace (trace number mod 3): "workflow running", "no workflow: started now", or
//!   "describe failed". None of them writes to the store, so the pass leaves them alone. A second
//!   scan of a run, and the end of a trace, cancel the open pass: the fake answers "outcome
//!   unknown", and the pass writes nothing.
//! - Counts of a pass (T101 follow-up): the driver checks the whole `ReconcileReport` of each pass.
//!   The scanned run counts as `ended` if `reconcileEnd` changes it in the model (it was running
//!   before the step), else as `already_started`; a cancelled pass counts it as `failed`. Each
//!   other listed run counts by the answer of the fake: `already_started`, `recovered`, or
//!   `failed`. Store fault: on a rejected start of a run that is final already (no change in the
//!   model), every fourth trace closes the own database pool of the pass first. The final state
//!   write then fails, and the run counts as `failed`; the store stays as the model says.
//! - `endedWrites`: 0 without `ended_at`; 1 with the first `ended_at` seen; 2 if it changes.
//!
//! Names (T080; spec US2 scenario 3): each code state and event that the driver sees maps to a model
//! name in [`CODE_TO_MODEL`]: the run states, the outcomes of the store calls, and the counts of a
//! reconciler pass. A name that the table does not have fails the step and names it, e.g. a new
//! `RunState` variant or a new `AppendOutcome`.
//!
//! Determinism (T030; contracts/check-cli.md "Reproducibility"): one database connection, calls
//! in trace order, no retries. Each trace uses its own owner and new run ids, so traces share no
//! row. The model has no clock; `ended_at` is compared with its first value only. A differing
//! step is run again with the same seed on a new database before it is reported.
//! Report: the seed, the batch and its seed, the trace, the failing step, the trace length so far,
//! the action sequence, the model state, and the observed state.
//!
//! Batches (weekly run 48971489454): `quint run` holds all its traces in its JavaScript heap, about
//! 1 MiB per trace of this model (1,000 traces: 1.2 GiB resident). At 10,000 traces (`full`) it
//! hit the heap limit of Node (about 4 GiB) before trace 0. So the test asks Quint for at most
//! `CONFORMANCE_QUINT_BATCH` traces per call and replays each batch with the same driver and
//! database. Batch 0 uses the seed itself, so a run of up to one batch replays the same traces as
//! one call; batch k uses a seed derived from it ([`batch_seed`]). `QUINT_SEED` repeats all batches.
//!
//! Setup: `CONTROL_API_TEST_DATABASE_URL` (superuser URL; `task conformance` starts a throwaway
//! PostgreSQL), and `quint` on `PATH` (`task verify:setup`). Environment: `CONFORMANCE_TRACES`
//! (default 1000, SC-003), `CONFORMANCE_STEPS` (default 25), `CONFORMANCE_QUINT_BATCH` (default
//! 1000), `QUINT_SEED` (default: random).
//! The test is `#[ignore]`: `task conformance` runs it, `cargo test` does not need Quint.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use control_api::reconcile::{ReconcileReport, reconcile_once};
use control_api::store::{
    AppendOutcome, FinalOutcome, FinalState, RunState, RunStore, StartOutcome, StoreError,
    run_channel,
};
use control_api::{
    DescribeFuture, RunWorkflowInput, StartError, StartFuture, Started, StopFuture,
    WorkflowStarter, WorkflowStatus,
};
use quint_connect::runner::{self, RunConfig};
use quint_connect::{Driver, Result, State, Step, switch};
use serde::Deserialize;
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgListener, PgPool, PgPoolOptions};
use sqlx::{Connection, PgConnection};

const CREATE_DATABASE: &str = include_str!("../integration/sql/create_database.sql");
/// The notification of the store (`notify` in internal/store): the marker of the wake-up check.
const NOTIFY: &str = include_str!("../../queries/runs/notify.sql");
/// The channel of the marker notification: no run channel has this name.
const MARKER: &str = "conformance_marker";
/// The longest wait for the marker notification.
const MARKER_WAIT: Duration = Duration::from_secs(10);
const SPEC: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/verification/run_store_mbt.qnt"
);
const RUN_LIMIT: u32 = 2;
const REASON: &str = "The run failed in its sandbox: conformance";
/// The model of the conformance test: the names of [`CODE_TO_MODEL`] must occur in it.
const MODEL: &str = include_str!("../../verification/run_store.qnt");

/// Each code state and event that the driver sees, and its name in `run_store.qnt` (T080).
/// Code names: `<type>::<variant>` (the variant of the `Debug` text), or `<type>::<field>` for the
/// counts of a [`ReconcileReport`].
const CODE_TO_MODEL: &[(&str, &str)] = &[
    // Run states (`Run.state`).
    ("RunState::Running", "running"),
    ("RunState::Completed", "completed"),
    ("RunState::Stopped", "stopped"),
    ("RunState::Failed", "failed"),
    // `RunStore::start` (startCount, startInsert): stored running, or refused at the limit (none).
    ("StartOutcome::Started", "startInsert"),
    ("StartOutcome::LimitReached", "startInsert"),
    // `RunStore::append_chunks` (appendChunk): stored, or nothing on a final or unknown run.
    ("AppendOutcome::Appended", "appendChunk"),
    ("AppendOutcome::Ended", "appendChunk"),
    ("AppendOutcome::NotFound", "appendChunk"),
    // `RunStore::set_final_state` (setFinal, stopWrite, reconcileEnd): only a running run changes.
    ("FinalOutcome::Changed", "finalWrite"),
    ("FinalOutcome::Unchanged", "finalWrite"),
    ("FinalOutcome::NotFound", "finalWrite"),
    // A reconciler pass (reconcileEnd): the run ended, or it had ended already.
    ("ReconcileReport::ended", "reconcileEnd"),
    ("ReconcileReport::already_started", "reconcileEnd"),
    // A listed run that the pass leaves running (reconcileScan): its workflow is started now, or
    // its check failed (or the pass was cancelled); the next pass tries again.
    ("ReconcileReport::recovered", "reconcileScan"),
    ("ReconcileReport::failed", "reconcileScan"),
];

/// The variant name of a value: the first word of its `Debug` text.
fn variant(value: &impl std::fmt::Debug) -> String {
    format!("{value:?}")
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The model name of a code state or event; an error that names it if the model has none.
fn model_name(code: &str) -> Result<&'static str> {
    CODE_TO_MODEL
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, m)| *m)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "unknown code state or event `{code}`: run_store.qnt has no name for it (T080)"
            )
        })
}

/// The model name of an enum value of the code, e.g. `model_of("RunState", &state)`.
fn model_of(kind: &str, value: &impl std::fmt::Debug) -> Result<&'static str> {
    model_name(&format!("{kind}::{}", variant(value)))
}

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

/// The driver of one batch: the same driver for all batches of a replay (see "Batches").
impl State<&mut StoreDriver> for StoreState {
    fn from_driver(driver: &&mut StoreDriver) -> Result<Self> {
        <Self as State<StoreDriver>>::from_driver(driver)
    }

    fn from_spec(value: itf::Value) -> Result<Self> {
        <Self as State<StoreDriver>>::from_spec(value)
    }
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

/// What the fake Temporal side answers at the start call of the scanned run (`reconcileEnd`).
#[derive(Debug)]
enum Decision {
    /// The workflow exists and is closed with this result.
    Closed(FinalState),
    /// Temporal rejects the start: the workflow does not exist.
    Rejected,
}

/// What the fake Temporal side answers for each listed run other than the scanned one. No answer
/// writes to the store, so the pass leaves these runs running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Others {
    /// The workflow exists and runs (`already_started`).
    Running,
    /// The run had no workflow; it is started now (`recovered`).
    New,
    /// The workflow exists, but the describe call fails (`failed`).
    DescribeFails,
}

impl Others {
    fn of_trace(trace: usize) -> Self {
        match trace % 3 {
            0 => Self::Running,
            1 => Self::New,
            _ => Self::DescribeFails,
        }
    }
}

/// The Temporal side of one reconciler pass (T079). The pass targets the run of one
/// `reconcileScan`: at its start call, the fake tells the driver and waits for `reconcileEnd`.
/// Every other run gets the answer `others`; the pass leaves it alone.
struct PassStarter {
    target: String,
    others: Others,
    /// Start calls of other runs: the runs of the pass besides the target.
    listed: AtomicU32,
    /// The own pool of the pass, if this pass may inject a store fault (closed before the answer).
    fault: Option<PgPool>,
    inject: std::sync::atomic::AtomicBool,
    reached: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    decision: Mutex<Option<tokio::sync::oneshot::Receiver<Decision>>>,
    closed: Mutex<Option<FinalState>>,
}

impl WorkflowStarter for PassStarter {
    fn start_run(&self, input: RunWorkflowInput) -> StartFuture<'_> {
        Box::pin(async move {
            if input.run_id != self.target {
                self.listed.fetch_add(1, Ordering::SeqCst);
                return match self.others {
                    Others::New => Ok(Started::New),
                    Others::Running | Others::DescribeFails => Ok(Started::Existing),
                };
            }
            if let Some(reached) = self.reached.lock().expect("lock").take() {
                let _ = reached.send(());
            }
            let decision = self.decision.lock().expect("lock").take();
            let Some(decision) = decision else {
                return Err(StartError::Unknown("conformance: a second start".into()));
            };
            match decision.await {
                Ok(Decision::Closed(state)) => {
                    *self.closed.lock().expect("lock") = Some(state);
                    Ok(Started::Existing)
                }
                Ok(Decision::Rejected) => {
                    if self.inject.load(Ordering::SeqCst)
                        && let Some(pool) = &self.fault
                    {
                        pool.close().await;
                    }
                    Err(StartError::Rejected("conformance: start rejected".into()))
                }
                Err(_) => Err(StartError::Unknown("conformance: pass cancelled".into())),
            }
        })
    }

    fn stop_run(&self, _run_id: String) -> StopFuture<'_> {
        Box::pin(async { Err("conformance: the reconciler sends no stop".to_owned()) })
    }

    fn describe_run(&self, run_id: String) -> DescribeFuture<'_> {
        Box::pin(async move {
            if run_id == self.target
                && let Some(state) = self.closed.lock().expect("lock").take()
            {
                return Ok(WorkflowStatus::Closed(state));
            }
            if run_id != self.target && self.others == Others::DescribeFails {
                return Err("conformance: describe failed".to_owned());
            }
            Ok(WorkflowStatus::Running)
        })
    }
}

/// An open reconciler pass: it waits at the start call of its run.
struct Pass {
    decide: tokio::sync::oneshot::Sender<Decision>,
    handle: tokio::task::JoinHandle<std::result::Result<ReconcileReport, StoreError>>,
    starter: Arc<PassStarter>,
}

impl Pass {
    /// The report the pass must return: the other listed runs by the answer of the fake, plus
    /// the scanned run in `target` (`ended`, `already_started`, or `failed`).
    fn expected(
        starter: &PassStarter,
        target: fn(&mut ReconcileReport) -> &mut u32,
    ) -> ReconcileReport {
        let mut report = ReconcileReport::default();
        let others = starter.listed.load(Ordering::SeqCst);
        match starter.others {
            Others::Running => report.already_started += others,
            Others::New => report.recovered += others,
            Others::DescribeFails => report.failed += others,
        }
        *target(&mut report) += 1;
        report
    }

    /// Answers the waiting start call (`None`: outcome unknown), then waits for the pass. Its
    /// report must equal the expected one (T101 follow-up).
    fn finish(
        self,
        rt: &tokio::runtime::Runtime,
        decision: Option<Decision>,
        target: fn(&mut ReconcileReport) -> &mut u32,
    ) -> Result {
        let Pass {
            decide,
            handle,
            starter,
        } = self;
        match decision {
            Some(decision) => {
                let _ = decide.send(decision);
            }
            None => drop(decide),
        }
        let report = rt.block_on(handle)??;
        let expected = Self::expected(&starter, target);
        for (field, count) in [
            ("recovered", report.recovered),
            ("already_started", report.already_started),
            ("ended", report.ended),
            ("failed", report.failed),
        ] {
            if count > 0 {
                model_name(&format!("ReconcileReport::{field}"))?;
            }
        }
        anyhow::ensure!(
            report == expected,
            "reconciler pass counts {report:?}, expected {expected:?} (others answered {:?})",
            starter.others
        );
        Ok(())
    }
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
    /// The open reconciler pass of each scanned run (`scanPending` of the model).
    passes: BTreeMap<String, Pass>,
    /// The connection of the runtime role: the own pool of a pass with a store fault.
    db: PgConnectOptions,
    /// Own connection of the runtime role that listens on [`MARKER`] and, during an append, on
    /// the channel of the run (wake-up check).
    listener: Option<PgListener>,
}

impl Drop for StoreDriver {
    /// The listener and the open passes end their connections in the runtime.
    fn drop(&mut self) {
        let _runtime = self.rt.enter();
        self.passes.clear();
        drop(self.listener.take());
    }
}

impl Driver for &mut StoreDriver {
    type State = StoreState;

    fn step(&mut self, step: &Step) -> Result {
        (**self).step(step)
    }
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
            init => self.init()?,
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
    fn init(&mut self) -> Result {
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
        drop(log);
        for r in self.passes.keys().cloned().collect::<Vec<_>>() {
            self.cancel_pass(&r)?;
        }
        Ok(())
    }

    /// Ends the open pass of the run, if any: its start call answers "outcome unknown", so the
    /// pass writes nothing for the run and counts it as `failed`.
    fn cancel_pass(&mut self, r: &str) -> Result {
        if let Some(pass) = self.passes.remove(r) {
            pass.finish(&self.rt, None, |p| &mut p.failed)?;
        }
        Ok(())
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
        let outcome = self.block(self.store.start(&self.owner, &id, "conformance", RUN_LIMIT))?;
        model_of("StartOutcome", &outcome)?;
        match outcome {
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
        let chunk = [(s, format!("text-{t}"))];
        let channel = run_channel(&id);
        let rt = self.rt.clone();
        let listener = self.listener.as_mut().expect("the listener of the driver");
        rt.block_on(listener.listen(&channel))?;
        let outcome = rt.block_on(self.store.append_chunks(&self.owner, &id, &chunk))?;
        let woke = rt.block_on(woken(listener, &channel))?;
        rt.block_on(listener.unlisten(&channel))?;
        model_of("AppendOutcome", &outcome)?;
        let stored = match outcome {
            AppendOutcome::Appended { inserted } => {
                anyhow::ensure!(
                    (0..=1).contains(&inserted),
                    "append stored {inserted} chunks"
                );
                inserted > 0
            }
            AppendOutcome::Ended | AppendOutcome::NotFound => false,
        };
        anyhow::ensure!(
            woke == stored,
            "append_chunks: a stored chunk must wake the listeners of the run, and only then \
             (stored: {stored}, woken: {woke})"
        );
        // A malformed id is an unknown run (`is_uuid`), never a database error.
        let malformed = format!("{}g", &id[..id.len() - 1]);
        let outcome = self.block(self.store.append_chunks(&self.owner, &malformed, &chunk));
        anyhow::ensure!(
            matches!(outcome, Ok(AppendOutcome::NotFound)),
            "append_chunks with the malformed id {malformed:?}: {outcome:?}, expected NotFound"
        );
        Ok(())
    }

    fn write_final(&mut self, r: &str, state: FinalState) -> Result {
        if self.in_flight(r) {
            return Ok(());
        }
        let id = self.id(r);
        let outcome = self.block(self.store.set_final_state(&self.owner, &id, &state))?;
        model_of("FinalOutcome", &outcome)?;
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
        if let Some(run) = &run {
            model_of("RunState", &run.state)?;
        }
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

    /// Starts a pass of the real reconciler; it must reach the start call of the run (T079).
    fn reconcile_scan(&mut self, r: String) -> Result {
        self.cancel_pass(&r)?;
        let id = self.id(&r);
        let trace = self.log.borrow().trace;
        let (reached, reached_rx) = tokio::sync::oneshot::channel();
        let (decide, decision) = tokio::sync::oneshot::channel();
        // Every fourth trace: the pass gets its own pool, so it can inject a store fault.
        let fault = trace.is_multiple_of(4).then(|| {
            let _runtime = self.rt.enter();
            PgPoolOptions::new()
                .max_connections(1)
                .connect_lazy_with(self.db.clone())
        });
        let store = match &fault {
            Some(pool) => RunStore::new(pool.clone()),
            None => self.store.clone(),
        };
        let starter = Arc::new(PassStarter {
            target: id,
            others: Others::of_trace(trace),
            listed: AtomicU32::new(0),
            fault,
            inject: std::sync::atomic::AtomicBool::new(false),
            reached: Mutex::new(Some(reached)),
            decision: Mutex::new(Some(decision)),
            closed: Mutex::new(None),
        });
        let owner = self.owner.clone();
        let pass_starter = starter.clone();
        let mut handle = self.rt.spawn(async move {
            reconcile_once(&store, pass_starter.as_ref(), &owner, Duration::ZERO).await
        });
        let listed = self.block(async {
            tokio::select! {
                reached = reached_rx => reached.is_ok(),
                _ = &mut handle => false,
            }
        });
        anyhow::ensure!(
            listed,
            "the reconciler scan does not list the running run {r}"
        );
        self.passes.insert(
            r,
            Pass {
                decide,
                handle,
                starter,
            },
        );
        Ok(())
    }

    /// Answers the waiting pass of the run: its workflow is closed with `st`, or (`failed` on an
    /// even trace) its start is rejected. The pass then stores the final state.
    fn reconcile_end(&mut self, r: String, st: &str) -> Result {
        let pass = self
            .passes
            .remove(&r)
            .ok_or_else(|| anyhow::anyhow!("reconcileEnd of {r} without reconcileScan"))?;
        let rejected = st == "failed" && self.log.borrow().trace.is_multiple_of(2);
        let decision = if rejected {
            Decision::Rejected
        } else {
            Decision::Closed(final_state(st, st == "failed")?)
        };
        // The model step changes the run only if it is running (finalWrite). The comparison
        // after the previous step makes the stored state equal to the model state before this one.
        let id = self.id(&r);
        let running = self
            .block(self.store.get(&self.owner, &id))?
            .is_some_and(|run| run.state == RunState::Running);
        let inject = rejected && !running && pass.starter.fault.is_some();
        pass.starter.inject.store(inject, Ordering::SeqCst);
        let target: fn(&mut ReconcileReport) -> &mut u32 = if running {
            |p| &mut p.ended
        } else if inject {
            |p| &mut p.failed
        } else {
            |p| &mut p.already_started
        };
        pass.finish(&self.rt, Some(decision), target)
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
                        state: model_of("RunState", &run.state)?.to_owned(),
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

/// True if the run channel got a notification since the last call: sends the marker
/// notification, then reads each notification up to it (commit order).
async fn woken(listener: &mut PgListener, channel: &str) -> Result<bool> {
    sqlx::query(NOTIFY) // sql-check: allow runs the notify query of the store (queries/runs/notify.sql) via include_str!
        .bind(MARKER)
        .fetch_one(&mut *listener)
        .await?;
    let mut woke = false;
    loop {
        let notification = tokio::time::timeout(MARKER_WAIT, listener.recv())
            .await
            .map_err(|_| anyhow::anyhow!("no marker notification within {MARKER_WAIT:?}"))??;
        match notification.channel() {
            MARKER => return Ok(woke),
            c if c == channel => woke = true,
            _ => {}
        }
    }
}

/// A new database with the migrations, and a store that connects as `control_api_runtime`; also
/// the connection options of that role.
async fn new_store() -> (RunStore, PgConnectOptions) {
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
    let runtime = options.options([("role", "control_api_runtime")]);
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(runtime.clone())
        .await
        .expect("connect as control_api_runtime");
    (RunStore::new(pool), runtime)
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
    let (store, db) = rt.block_on(new_store());
    let listener = rt.block_on(async {
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(db.clone())
            .await?;
        let mut listener = PgListener::connect_with(&pool).await?;
        listener.listen(MARKER).await?;
        anyhow::Ok(listener)
    });
    let listener = listener.expect("listen as control_api_runtime");
    let log = Rc::new(RefCell::new(Log::default()));
    let mut driver = StoreDriver {
        rt,
        store,
        log: log.clone(),
        owner: String::new(),
        ids: BTreeMap::new(),
        starts: BTreeMap::new(),
        published: BTreeSet::new(),
        ended: RefCell::new(BTreeMap::new()),
        stop_pending: BTreeSet::new(),
        passes: BTreeMap::new(),
        db,
        listener: Some(listener),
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
            test_name: format!("run_store conformance, batch {batch}"),
            gen_config: RunConfig {
                spec: SPEC.to_owned(),
                main: Some("run_store_mbt".to_owned()),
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
        "conformance run_store: FAIL seed={seed} batch={batch} batch_seed={failed_seed} trace={} step={} length={}\n{error:#}\n",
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

/// Batches (weekly run 48971489454): batch 0 keeps the seed; the other batches get other seeds,
/// the same ones for the same seed, in the range of a Quint seed.
#[test]
fn each_batch_has_its_own_repeatable_seed() {
    assert_eq!(batch_seed("1849585665", 0), "1849585665");
    assert_eq!(batch_seed("0x1f", 0), "0x1f");
    let seeds: BTreeSet<String> = (0..10).map(|b| batch_seed("1849585665", b)).collect();
    assert_eq!(seeds.len(), 10, "{seeds:?}");
    assert_eq!(batch_seed("1849585665", 3), batch_seed("1849585665", 3));
    assert_eq!(batch_seed("0x1f", 2), batch_seed("31", 2));
    assert_ne!(batch_seed("1", 1), batch_seed("2", 1));
    assert_ne!(batch_seed("seed-a", 1), batch_seed("seed-b", 1));
    for b in 1..10 {
        let n: u64 = batch_seed("7", b).parse().expect("a decimal seed");
        assert!(n < 1 << 31);
    }
}

/// T080 (spec US2 scenario 3): each code state and event of the driver has a model name, and the
/// model has that name.
#[test]
fn each_code_state_and_event_has_a_name_in_the_model() {
    let run = control_api::store::StoredRun {
        id: String::new(),
        owner_id: String::new(),
        prompt: String::new(),
        state: RunState::Running,
        failure_reason: None,
        created_at: String::new(),
        ended_at: None,
        last_seq: 0,
    };
    let seen = [
        model_of("RunState", &RunState::Running),
        model_of("RunState", &RunState::Completed),
        model_of("RunState", &RunState::Stopped),
        model_of("RunState", &RunState::Failed),
        model_of("StartOutcome", &StartOutcome::Started(run.clone())),
        model_of("StartOutcome", &StartOutcome::LimitReached),
        model_of("AppendOutcome", &AppendOutcome::Appended { inserted: 1 }),
        model_of("AppendOutcome", &AppendOutcome::Ended),
        model_of("AppendOutcome", &AppendOutcome::NotFound),
        model_of("FinalOutcome", &FinalOutcome::Changed(run.clone())),
        model_of("FinalOutcome", &FinalOutcome::Unchanged(run)),
        model_of("FinalOutcome", &FinalOutcome::NotFound),
        model_name("ReconcileReport::ended"),
        model_name("ReconcileReport::already_started"),
        model_name("ReconcileReport::recovered"),
        model_name("ReconcileReport::failed"),
    ];
    for name in seen {
        let name = name.expect("a model name");
        assert!(
            MODEL.contains(&format!("\"{name}\"")) || MODEL.contains(&format!(" {name}(")),
            "run_store.qnt has no state or action {name:?}"
        );
    }
    for (_, name) in CODE_TO_MODEL {
        assert!(
            MODEL.contains(&format!("\"{name}\"")) || MODEL.contains(&format!(" {name}(")),
            "run_store.qnt has no state or action {name:?}"
        );
    }
}

/// T080 (spec US2 scenario 3): a code state or event that the model does not have fails, and the
/// failure names it.
#[test]
fn an_unknown_code_state_or_event_fails_with_its_name() {
    #[derive(Debug)]
    #[allow(dead_code)]
    enum RunState {
        Paused,
    }
    #[derive(Debug)]
    #[allow(dead_code)]
    enum AppendOutcome {
        Throttled { retry_after: u32 },
    }
    let err = model_of("RunState", &RunState::Paused).expect_err("unknown state");
    assert!(err.to_string().contains("`RunState::Paused`"), "{err}");
    let err = model_of(
        "AppendOutcome",
        &AppendOutcome::Throttled { retry_after: 1 },
    )
    .expect_err("unknown event");
    assert!(
        err.to_string().contains("`AppendOutcome::Throttled`"),
        "{err}"
    );
    let err = model_name("ReconcileReport::skipped").expect_err("a new count of a pass");
    assert!(
        err.to_string().contains("ReconcileReport::skipped"),
        "{err}"
    );
}
