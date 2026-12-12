//! Conformance test of `RunWorkflow` (spec 002, User Story 2, T029, T030; research.md R3; spec
//! FR-006).
//!
//! Quint generates traces of the run workflow model (`verification/run_workflow_mbt.qnt`, which
//! imports `verification/run_workflow.qnt`) with `quint run --mbt`; `quint-connect` decodes each
//! step (action, nondeterministic choices, model state). The test turns each trace into a script
//! of activity attempts and runs the real `RunWorkflow` once per trace on a local Temporal server
//! (`temporalio_sdk::testing`, no cluster). Fake activities with the contract names follow the
//! script: each attempt succeeds, fails (retryable or not), loses its worker, or waits for the
//! cancel of a `stop` signal, which the fake sends at the point of the trace. The test compares:
//! - the activity attempts that the workflow made, in order, with the attempts of the trace;
//! - the run state that `reportState` carries, with the outcome of the model at that step;
//! - the workflow result, with the model outcome, if the trace reaches `done`.
//!
//! Mapping of the model actions (run_workflow.qnt, "steps with their nondeterministic choices"):
//! - `issueOk`, `issueFails`, `deleteOk`, `deleteFails`, `revokeOk`, `revokeFails`: one attempt
//!   each. The model gives up after MAX_ATTEMPTS (3); the code after SHORT_ACTIVITY_MAX_ATTEMPTS
//!   (5). Scaled: the attempt where the model gives up fails non-retryably.
//! - `execStart` begins an `executeInSandbox` attempt; it ends with `attemptEnds` (runner done →
//!   Ok, error → non-retryable), `sandboxError` (retryable; the fake uses the real budget rule
//!   `ExecuteProgress::after_sandbox_error`), `workerLoss` and `workerRestart` (the attempt fails
//!   without a sandbox error, as a lost worker does; the loss where the model gives up fails
//!   non-retryably: MAX_WORKER_LOSSES 2 scaled from 20), `forward` after a final state (409 →
//!   Ok), `timeBound` (non-retryable: the time bound is scaled away), or the cancel of a stop
//!   (`stopSeen` then `cancelAck`, or any end while cancelling: the fake waits for the cancel).
//!   `stopSeen` between attempts is an optional attempt that only waits for the cancel (the server
//!   may start it before the cancel arrives).
//! - `reportOk` answers the final state that control-api holds (`userStopStored`, `reportLost`);
//!   `reportLost` stores it and loses the answer (retryable); `reportRejected` is non-retryable.
//!   Repeated `reportLost` steps change no model state: they map to one lost attempt.
//! - `signalStop`: the next attempt sends the `stop` signal before it acts.
//! - `runnerWrite`, `forward` (before a final state), `userStopStored`, `podDeadline`,
//!   `tokenExpires`: effects of the world that the workflow does not see; no attempt.
//!
//! After the end of a trace, the fakes succeed, so the run ends; the test then compares the trace
//! part only.
//!
//! Weekly code mutants (run 48971489454) added two checks of each run:
//! - The `state` query (what control-api and the CLI read) answers the workflow result after
//!   the end.
//! - Retry budget: each `executeInSandbox` that the history schedules allows
//!   `EXECUTE_MAX_ATTEMPTS + MAX_WORKER_LOSSES` attempts. The fakes scale the worker-loss budget
//!   (the loss where the model gives up fails non-retryably), so no trace reaches the server cap;
//!   the check ties the scaled model to the unscaled cap: the server must not end the retries
//!   before both budgets of the model are used up.
//!
//! Worker restart (FR-006): in each batch, a second worker starts when half of the runs have
//! ended, and the first worker shuts down gracefully. The open runs go on on the second worker:
//! their workflow tasks replay the history there.
//!
//! Determinism (T030): the runs of a batch are independent (one workflow id per trace); each run
//! follows its script only. A trace that differs runs again alone with the same script before it
//! is reported. No retries. Report: the seed, the trace, the step sequence and its length, the
//! expected and the observed attempts, and both outcomes.
//!
//! Time (T103; spec edge case "Flaky conformance step"): the test runs in real time, not on a
//! time-skipping server. Reasons:
//! - The pinned `temporalio-sdk` 1.4.0 has no time-skipping environment: `testing` offers only
//!   `WorkflowEnvironment::start_local` (the Temporal CLI dev server). The time-skipping server is
//!   only in the internal crate `temporalio-sdk-core` (`ephemeral_server::TestServerConfig`): a
//!   separate `temporal-test-server` download with no pin, and the Rust client does not lock and
//!   unlock time skipping around its calls, as the other SDKs do.
//! - Time decides no compared value. `RunWorkflow` starts no timer. The waits are the activity
//!   retry intervals (200 ms and 500 ms, doubled per retry), the heartbeats, and the worker
//!   restart. The test compares the order of the attempts, the reported state, and the result,
//!   never a time. Each fake attempt ends on its script, not on a timeout; the test limits
//!   (`RESULT_TIMEOUT` 180 s, `CANCEL_WAIT` 60 s) only stop a hung run.
//! - Evidence (2026-12-12): three runs with three seeds, 3,000 traces, no difference (any
//!   difference fails the test): seed 1039895234 111 s, 1242903141 101 s, 1211187190 129 s.
//!
//! Names (T080; spec US2 scenario 3): each code state and event of a run maps to a model name in
//! [`CODE_TO_MODEL`]: each activity that the workflow schedules and each signal in its history
//! (read after each batch), and the run states that `reportState` carries and the workflow
//! returns. A name that the table does not have fails the trace and names it, e.g. a new activity.
//!
//! Setup: `AGENT_RUNTIME_TEST_TEMPORAL` (path of the Temporal CLI, or `download`), `quint` on
//! `PATH` (`task verify:setup`). Environment: `CONFORMANCE_TRACES` (default 1000, SC-003),
//! `CONFORMANCE_STEPS` (default 40), `CONFORMANCE_BATCH` (default 250), `QUINT_SEED`.
//! The test is `#[ignore]`: `task conformance` runs it.

// The `#[activities]` macro makes one associated constant per activity; the worker uses the
// activities by name only.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_runtime::activities::{
    ExecuteInSandboxInput, ExecuteProgress, HEARTBEAT_THROTTLE_INTERVAL, IssuedToken,
    ReportStateInput,
};
use agent_runtime::workflows::run::{
    EXECUTE_MAX_ATTEMPTS, MAX_WORKER_LOSSES, RunInput, RunOutcome, RunState, RunWorkflow,
};
use quint_connect::runner::{self, RunConfig};
use quint_connect::{Driver, Result as QResult, State, Step, switch};
use serde::Deserialize;
use temporalio_client::{
    Client, ClientOptions, ConnectionOptions, Url, WorkflowGetResultOptions, WorkflowQueryOptions,
    WorkflowSignalOptions, WorkflowStartOptions,
};
use temporalio_macros::activities;
use temporalio_sdk::{
    ApplicationFailure, Runtime, Worker, WorkerOptions,
    activities::{ActivityContext, ActivityError},
    testing::{
        EphemeralExe, EphemeralExeVersion, LocalWorkflowEnvironmentOptions, WorkflowEnvironment,
    },
};

const SPEC: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/verification/run_workflow_mbt.qnt"
);
const ENV_VAR: &str = "AGENT_RUNTIME_TEST_TEMPORAL";
const RESULT_TIMEOUT: Duration = Duration::from_secs(180);
/// The model of the conformance test: the names of [`CODE_TO_MODEL`] must occur in it.
const MODEL: &str = include_str!("../../verification/run_workflow.qnt");

/// Each code state and event of a run, and its name in `run_workflow.qnt` (T080).
const CODE_TO_MODEL: &[(&str, &str)] = &[
    // Activities that the workflow schedules (history `ActivityTaskScheduled`): the step `pc`.
    ("activity::issueRunToken", "issue"),
    ("activity::executeInSandbox", "execute"),
    ("activity::deleteSandboxPod", "delete"),
    ("activity::revokeRunToken", "revoke"),
    ("activity::reportState", "report"),
    // Signals (history `WorkflowExecutionSignaled`).
    ("signal::stop", "signalStop"),
    // Final run states (`outcome`): the `reportState` input and the workflow result.
    ("RunState::Completed", "completed"),
    ("RunState::Stopped", "stopped"),
    ("RunState::Failed", "failed"),
];

/// The model name of a code state or event; an error that names it if the model has none.
fn model_name(code: &str) -> Result<&'static str, String> {
    CODE_TO_MODEL
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, m)| *m)
        .ok_or_else(|| {
            format!(
                "unknown code state or event `{code}`: run_workflow.qnt has no name for it (T080)"
            )
        })
}

/// The model name of a run state of the code.
fn state_name(state: &RunState) -> Result<&'static str, String> {
    let text = format!("{state:?}");
    let variant = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default();
    model_name(&format!("RunState::{variant}"))
}

/// The code events of a history (`fetch_history().to_json()`): each scheduled activity and each
/// signal, in order, as `activity::<type>` and `signal::<name>`.
fn code_events(history: &serde_json::Value) -> Vec<String> {
    let mut events = Vec::new();
    for event in history["events"].as_array().into_iter().flatten() {
        let attributes = &event["attributes"];
        if let Some(name) =
            attributes["ActivityTaskScheduledEventAttributes"]["activity_type"]["name"].as_str()
        {
            events.push(format!("activity::{name}"));
        }
        if let Some(name) =
            attributes["WorkflowExecutionSignaledEventAttributes"]["signal_name"].as_str()
        {
            events.push(format!("signal::{name}"));
        }
    }
    events
}

/// The retry budget of `executeInSandbox` (see the header, "Retry budget"): an error for each
/// schedule of it with another `maximum_attempts`.
fn retry_budget_error(history: &serde_json::Value) -> Option<String> {
    let budget = i64::from(EXECUTE_MAX_ATTEMPTS + MAX_WORKER_LOSSES);
    history["events"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|event| &event["attributes"]["ActivityTaskScheduledEventAttributes"])
        .filter(|a| a["activity_type"]["name"].as_str() == Some("executeInSandbox"))
        .find_map(|a| {
            let attempts = a["retry_policy"]["maximumAttempts"].as_i64();
            (attempts != Some(budget)).then(|| {
                format!(
                    "executeInSandbox allows {attempts:?} attempts, expected {budget} \
                     (EXECUTE_MAX_ATTEMPTS + MAX_WORKER_LOSSES)"
                )
            })
        })
}

/// The first code event of a history that the model has no name for.
fn unknown_event(history: &serde_json::Value) -> Option<String> {
    code_events(history)
        .iter()
        .find_map(|e| model_name(e).err())
}
const CANCEL_WAIT: Duration = Duration::from_secs(60);

// ---------- model state ----------

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wf {
    pc: String,
    stop: bool,
    outcome: String,
    live: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct World {
    runner: String,
    #[serde(rename = "final")]
    final_state: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
struct Snap {
    #[serde(rename = "run_workflow_mbt::run_workflow::wf")]
    wf: BTreeMap<String, Wf>,
    #[serde(rename = "run_workflow_mbt::run_workflow::world")]
    world: BTreeMap<String, World>,
}

impl Snap {
    fn wf(&self) -> Wf {
        self.wf.get("r1").cloned().unwrap_or_default()
    }

    fn world(&self) -> World {
        self.world.get("r1").cloned().unwrap_or_default()
    }
}

/// One step of a trace: the action and the model state after it.
#[derive(Clone, Debug)]
struct Rec {
    action: String,
    after: Snap,
}

thread_local! {
    /// The traces that the recorder has seen.
    static TRACES: RefCell<Vec<Vec<Rec>>> = const { RefCell::new(Vec::new()) };
    static LAST: RefCell<Snap> = RefCell::new(Snap::default());
}

impl State<Recorder> for Snap {
    /// The recorder runs no code: the comparison follows after the trace runs on Temporal.
    fn from_driver(_driver: &Recorder) -> QResult<Self> {
        Ok(LAST.with(|l| l.borrow().clone()))
    }

    fn from_spec(value: itf::Value) -> QResult<Self> {
        let snap = Self::deserialize(value)?;
        TRACES.with(|t| {
            if let Some(rec) = t.borrow_mut().last_mut().and_then(|tr| tr.last_mut()) {
                rec.after = snap.clone();
            }
        });
        LAST.with(|l| *l.borrow_mut() = snap.clone());
        Ok(snap)
    }
}

/// Records each step of each trace. Each model action must be known here (spec US2 scenario 3).
struct Recorder;

impl Recorder {
    fn record(&mut self, action: &str) {
        TRACES.with(|t| {
            let mut t = t.borrow_mut();
            if action == "init" {
                t.push(Vec::new());
            }
            if let Some(tr) = t.last_mut() {
                tr.push(Rec {
                    action: action.to_owned(),
                    after: Snap::default(),
                });
            }
        });
    }
}

impl Driver for Recorder {
    type State = Snap;

    fn step(&mut self, step: &Step) -> QResult {
        let action = step.action_taken.clone();
        let action = action.strip_suffix("Step").unwrap_or(&action).to_owned();
        switch!(step {
            init => self.record("init"),
            wfStartStep => self.record(&action),
            signalStopStep => self.record(&action),
            issueOkStep => self.record(&action),
            issueFailsStep => self.record(&action),
            execStartStep => self.record(&action),
            runnerWriteStep => self.record(&action),
            runnerEndStep => self.record(&action),
            forwardStep => self.record(&action),
            attemptEndsStep => self.record(&action),
            sandboxErrorStep => self.record(&action),
            workerLossStep => self.record(&action),
            timeBoundStep => self.record(&action),
            stopSeenStep => self.record(&action),
            cancelAckStep => self.record(&action),
            deleteOkStep => self.record(&action),
            deleteFailsStep => self.record(&action),
            revokeOkStep => self.record(&action),
            revokeFailsStep => self.record(&action),
            reportOkStep => self.record(&action),
            reportLostStep => self.record(&action),
            reportRejectedStep => self.record(&action),
            userStopStoredStep => self.record(&action),
            podDeadlineStep => self.record(&action),
            tokenExpiresStep => self.record(&action),
        })
    }
}

// ---------- scripts ----------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Issue,
    Execute,
    Delete,
    Revoke,
    Report,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Ok,
    /// A short activity fails; `last`: non-retryable (the model gives up).
    Fail {
        last: bool,
    },
    RunnerError,
    SandboxError,
    Loss {
        last: bool,
    },
    Fatal,
    Cancel,
    /// Optional: an attempt that only handles the cancel of a stop.
    CancelAtStart,
    Lost,
    Answer(Option<RunState>),
    Rejected,
}

#[derive(Clone, Debug)]
struct Entry {
    act: Act,
    kind: Kind,
    /// Send `stop` before the attempt acts.
    signal: bool,
    /// `reportState`: the state that the model reports.
    report: Option<RunState>,
}

impl Entry {
    fn label(&self) -> String {
        format!("{:?}:{:?}", self.act, self.kind)
    }

    fn optional(&self) -> bool {
        self.kind == Kind::CancelAtStart
    }
}

fn run_state(s: &str) -> QResult<Option<RunState>> {
    Ok(match s {
        "" => None,
        "completed" => Some(RunState::Completed),
        "stopped" => Some(RunState::Stopped),
        "failed" => Some(RunState::Failed),
        other => anyhow::bail!("unknown run state {other:?} in the model"),
    })
}

/// The script of a trace, and the model outcome if the trace reaches `done`.
struct Script {
    entries: Vec<Entry>,
    /// `stop` after the last attempt of the trace.
    trailing_signal: bool,
    outcome: Option<RunState>,
}

fn derive(trace: &[Rec]) -> QResult<Script> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut signal = false;
    let mut before = Snap::default();
    for rec in trace {
        let (b, a) = (before.wf(), rec.after.wf());
        let executing = |w: &Wf| w.pc == "execute" || w.pc == "cancelling";
        let left = executing(&b) && !executing(&a);
        let cancelling = b.pc == "cancelling";
        let last_lost = entries
            .last()
            .is_some_and(|e| e.act == Act::Report && e.kind == Kind::Lost);
        let mut push = |act: Act, kind: Kind, report: Option<RunState>| {
            entries.push(Entry {
                act,
                kind,
                signal: std::mem::take(&mut signal),
                report,
            });
        };
        match rec.action.as_str() {
            "init" | "wfStart" | "runnerWrite" | "runnerEnd" | "userStopStored" | "podDeadline"
            | "tokenExpires" => {}
            "signalStop" => signal = true,
            "issueOk" => push(Act::Issue, Kind::Ok, None),
            "issueFails" => push(
                Act::Issue,
                Kind::Fail {
                    last: a.pc != "issue",
                },
                None,
            ),
            "execStart" if !a.live => push(Act::Execute, Kind::Fatal, None),
            "execStart" => {}
            "forward" if left => push(
                Act::Execute,
                if cancelling { Kind::Cancel } else { Kind::Ok },
                None,
            ),
            "forward" => {}
            "attemptEnds" => {
                let kind = if cancelling {
                    Kind::Cancel
                } else if before.world().runner == "done" {
                    Kind::Ok
                } else {
                    Kind::RunnerError
                };
                push(Act::Execute, kind, None);
            }
            "sandboxError" => push(
                Act::Execute,
                if cancelling {
                    Kind::Cancel
                } else {
                    Kind::SandboxError
                },
                None,
            ),
            "workerLoss" | "workerRestart" if b.live => push(
                Act::Execute,
                if cancelling {
                    Kind::Cancel
                } else {
                    Kind::Loss { last: left }
                },
                None,
            ),
            "workerLoss" | "workerRestart" => {}
            // Between attempts with a stop sent: the workflow sees the stop first and cancels, so
            // the next attempt may never start (both end `stopped`).
            "timeBound" if b.stop && !b.live => push(Act::Execute, Kind::CancelAtStart, None),
            "timeBound" => push(Act::Execute, Kind::Fatal, None),
            "stopSeen" if !b.live => push(Act::Execute, Kind::CancelAtStart, None),
            "stopSeen" => {}
            "cancelAck" => push(Act::Execute, Kind::Cancel, None),
            "deleteOk" => push(Act::Delete, Kind::Ok, None),
            "deleteFails" => push(
                Act::Delete,
                Kind::Fail {
                    last: a.pc != "delete",
                },
                None,
            ),
            "revokeOk" => push(Act::Revoke, Kind::Ok, None),
            "revokeFails" => push(
                Act::Revoke,
                Kind::Fail {
                    last: a.pc != "revoke",
                },
                None,
            ),
            "reportOk" => push(
                Act::Report,
                Kind::Answer(run_state(&before.world().final_state)?),
                run_state(&b.outcome)?,
            ),
            "reportLost" => {
                if !last_lost {
                    push(Act::Report, Kind::Lost, run_state(&b.outcome)?);
                }
            }
            "reportRejected" => push(Act::Report, Kind::Rejected, run_state(&b.outcome)?),
            other => anyhow::bail!("unknown model action {other:?}"),
        }
        before = rec.after.clone();
    }
    let last = before.wf();
    Ok(Script {
        entries,
        trailing_signal: signal,
        outcome: if last.pc == "done" {
            run_state(&last.outcome)?
        } else {
            None
        },
    })
}

// ---------- fakes ----------

#[derive(Default)]
struct RunScript {
    queue: VecDeque<Entry>,
    trailing_signal: bool,
    stop_sent: bool,
    /// Labels of the attempts made, in order.
    log: Vec<String>,
    done: bool,
}

#[derive(Default)]
struct Scripts {
    runs: Mutex<HashMap<String, RunScript>>,
}

/// What one attempt does.
struct Plan {
    kind: Kind,
    signal: bool,
    report: Option<RunState>,
}

impl Scripts {
    /// The next attempt of `act` for the run; logs it.
    fn next(&self, run_id: &str, act: Act) -> Plan {
        let mut runs = self.runs.lock().unwrap();
        let run = runs.entry(run_id.to_owned()).or_default();
        loop {
            match run.queue.front() {
                Some(e) if e.act == act => {
                    let e = run.queue.pop_front().unwrap();
                    run.log.push(e.label());
                    return Plan {
                        kind: e.kind,
                        signal: e.signal,
                        report: e.report,
                    };
                }
                Some(e) if e.optional() => {
                    let signal = e.signal;
                    run.queue.pop_front();
                    // A skipped optional attempt passes its signal on.
                    if signal {
                        if let Some(next) = run.queue.front_mut() {
                            next.signal = true;
                        } else {
                            run.trailing_signal = true;
                        }
                    }
                }
                // An attempt that the server started before the cancel of a sent stop arrived.
                Some(_) if act == Act::Execute && run.stop_sent => {
                    run.log.push(format!("{act:?}:CancelAtStart"));
                    return Plan {
                        kind: Kind::CancelAtStart,
                        signal: false,
                        report: None,
                    };
                }
                Some(e) => {
                    run.log
                        .push(format!("unexpected {act:?} (model: {})", e.label()));
                    return default_plan(act, false);
                }
                None => {
                    let signal = std::mem::take(&mut run.trailing_signal);
                    run.log.push(format!("default {act:?}"));
                    return default_plan(act, signal);
                }
            }
        }
    }

    fn note(&self, run_id: &str, text: String) {
        let mut runs = self.runs.lock().unwrap();
        runs.entry(run_id.to_owned()).or_default().log.push(text);
    }

    fn mark_stop_sent(&self, run_id: &str) {
        let mut runs = self.runs.lock().unwrap();
        runs.entry(run_id.to_owned()).or_default().stop_sent = true;
    }
}

fn default_plan(act: Act, signal: bool) -> Plan {
    Plan {
        kind: if act == Act::Report {
            Kind::Answer(None)
        } else {
            Kind::Ok
        },
        signal,
        report: None,
    }
}

fn retryable(message: &str) -> ActivityError {
    ActivityError::application(ApplicationFailure::new(message))
}

fn final_error(message: &str) -> ActivityError {
    ActivityError::application(ApplicationFailure::non_retryable(message))
}

struct Fakes {
    scripts: Arc<Scripts>,
}

impl Fakes {
    async fn begin(&self, ctx: &ActivityContext, run_id: &str, act: Act) -> Plan {
        let plan = self.scripts.next(run_id, act);
        if plan.signal {
            let handle = ctx
                .workflow_handle::<RunWorkflow>()
                .expect("workflow of the activity");
            handle
                .signal(RunWorkflow::stop, (), WorkflowSignalOptions::default())
                .await
                .expect("send stop");
            self.scripts.mark_stop_sent(run_id);
        }
        plan
    }

    fn short(plan: &Plan, what: &str) -> Result<(), ActivityError> {
        match plan.kind {
            Kind::Ok => Ok(()),
            Kind::Fail { last: false } => Err(retryable(what)),
            Kind::Fail { last: true } => Err(final_error(what)),
            _ => Err(final_error("conformance: no plan for this activity")),
        }
    }

    /// Heartbeats until the workflow cancels the attempt (the stop), then reports the cancel.
    async fn wait_cancel(&self, ctx: &ActivityContext, run_id: &str) -> Result<(), ActivityError> {
        let progress = ExecuteProgress::from_details(ctx.heartbeat_details());
        let deadline = tokio::time::Instant::now() + CANCEL_WAIT;
        loop {
            let _ = ctx.record_heartbeat(progress).await;
            tokio::select! {
                _ = ctx.cancelled() => return Err(ActivityError::cancelled()),
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
            if tokio::time::Instant::now() > deadline {
                self.scripts.note(run_id, "no cancel arrived".into());
                return Err(final_error("conformance: no cancel arrived"));
            }
        }
    }
}

#[activities]
impl Fakes {
    #[activity(name = "issueRunToken")]
    async fn issue_run_token(
        self: Arc<Self>,
        ctx: ActivityContext,
        run_id: String,
    ) -> Result<IssuedToken, ActivityError> {
        let plan = self.begin(&ctx, &run_id, Act::Issue).await;
        Self::short(&plan, "broker unavailable")?;
        Ok(IssuedToken {
            secret_name: format!("run-token-{run_id}"),
        })
    }

    #[activity(name = "executeInSandbox")]
    async fn execute_in_sandbox(
        self: Arc<Self>,
        ctx: ActivityContext,
        input: ExecuteInSandboxInput,
    ) -> Result<(), ActivityError> {
        let plan = self.begin(&ctx, &input.run_id, Act::Execute).await;
        let progress = ExecuteProgress::from_details(ctx.heartbeat_details());
        match plan.kind {
            Kind::Ok => Ok(()),
            Kind::RunnerError => Err(final_error("provider error: upstream rejected the request")),
            // The real budget rule of the activity (T158).
            Kind::SandboxError => match progress.after_sandbox_error() {
                Some(next) => {
                    let _ = ctx.record_heartbeat(next).await;
                    Err(retryable("sandbox API unavailable"))
                }
                None => Err(final_error("sandbox API unavailable")),
            },
            // A lost worker: the attempt ends without a sandbox error; the count stays.
            Kind::Loss { last: false } => {
                let _ = ctx.record_heartbeat(progress).await;
                Err(retryable("worker lost"))
            }
            Kind::Loss { last: true } => Err(final_error("worker lost: attempts used up")),
            Kind::Fatal => Err(final_error("the run reached its time limit")),
            Kind::Cancel | Kind::CancelAtStart => self.wait_cancel(&ctx, &input.run_id).await,
            _ => Err(final_error("conformance: no plan for this activity")),
        }
    }

    #[activity(name = "deleteSandboxPod")]
    async fn delete_sandbox_pod(
        self: Arc<Self>,
        ctx: ActivityContext,
        run_id: String,
    ) -> Result<(), ActivityError> {
        let plan = self.begin(&ctx, &run_id, Act::Delete).await;
        Self::short(&plan, "kubernetes unavailable")
    }

    #[activity(name = "revokeRunToken")]
    async fn revoke_run_token(
        self: Arc<Self>,
        ctx: ActivityContext,
        run_id: String,
    ) -> Result<(), ActivityError> {
        let plan = self.begin(&ctx, &run_id, Act::Revoke).await;
        Self::short(&plan, "broker unavailable")
    }

    #[activity(name = "reportState")]
    async fn report_state(
        self: Arc<Self>,
        ctx: ActivityContext,
        input: ReportStateInput,
    ) -> Result<Option<RunOutcome>, ActivityError> {
        let plan = self.begin(&ctx, &input.run_id, Act::Report).await;
        if let Err(unknown) = state_name(&input.state) {
            self.scripts.note(&input.run_id, unknown);
        }
        if let Some(model) = plan.report
            && model != input.state
        {
            self.scripts.note(
                &input.run_id,
                format!("reportState {:?}, model {:?}", input.state, model),
            );
        }
        match plan.kind {
            Kind::Answer(stored) => {
                let mut runs = self.scripts.runs.lock().unwrap();
                runs.entry(input.run_id.clone()).or_default().done = true;
                Ok(stored.map(|state| RunOutcome {
                    state,
                    failure_reason: None,
                }))
            }
            Kind::Lost => Err(retryable("control-api answer lost")),
            Kind::Rejected => Err(final_error("control-api: run not found")),
            _ => Err(final_error("conformance: no plan for this activity")),
        }
    }
}

// ---------- Temporal ----------

fn server_executable() -> EphemeralExe {
    let value = std::env::var(ENV_VAR).unwrap_or_else(|_| {
        panic!("{ENV_VAR} is not set: set it to the path of the Temporal CLI, or to `download`")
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

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A worker with its own connection, as a separate worker process has.
async fn worker(runtime: &Runtime, server: &Url, queue: &str, scripts: &Arc<Scripts>) -> Worker {
    let connection = ConnectionOptions::new(server.clone())
        .identity(format!("conformance-{}", free_port()))
        .build();
    let client = Client::connect(connection, ClientOptions::new("default").build())
        .await
        .expect("worker connects");
    let options = WorkerOptions::new(queue)
        .register_workflow::<RunWorkflow>()
        .expect("register RunWorkflow")
        .register_activities(Fakes {
            scripts: scripts.clone(),
        })
        .max_heartbeat_throttle_interval(HEARTBEAT_THROTTLE_INTERVAL)
        .build();
    Worker::new(runtime, client, options).expect("worker")
}

/// The observed result of one run: the attempts and the workflow result.
struct Observed {
    log: Vec<String>,
    result: Result<RunState, String>,
    /// The whole workflow result, if any.
    outcome: Option<RunOutcome>,
    /// The answer of the `state` query after the end.
    queried: Result<RunOutcome, String>,
    /// The first code event of the history without a model name (T080), or a wrong retry budget.
    unknown: Option<String>,
}

/// Runs each script as one workflow, in parallel, with one worker restart in the middle.
async fn run_batch(
    runtime: &Runtime,
    server: &Url,
    client: &Client,
    queue: &str,
    batch: &[(String, &Script)],
) -> Vec<Observed> {
    let scripts = Arc::new(Scripts::default());
    for (id, script) in batch {
        scripts.runs.lock().unwrap().insert(
            id.clone(),
            RunScript {
                queue: script.entries.iter().cloned().collect(),
                trailing_signal: script.trailing_signal,
                ..Default::default()
            },
        );
    }
    let mut first = worker(runtime, server, queue, &scripts).await;
    let stop_first = first.shutdown_handle();
    let second_slot: RefCell<Option<Box<dyn Fn()>>> = RefCell::new(None);
    let (restart_tx, restart_rx) = tokio::sync::oneshot::channel::<()>();
    let ended = AtomicUsize::new(0);
    let half = batch.len().div_ceil(2);

    let body = async {
        let mut handles = Vec::new();
        for (id, _) in batch {
            let handle = client
                .start_workflow(
                    RunWorkflow::run,
                    RunInput {
                        run_id: id.clone(),
                        owner_id: "owner-conformance".to_owned(),
                        prompt: "conformance".to_owned(),
                    },
                    WorkflowStartOptions::new(queue, format!("run-{id}")).build(),
                )
                .await
                .expect("start RunWorkflow");
            handles.push(handle);
        }
        let mut restart_tx = Some(restart_tx);
        let waits = handles.iter().map(|h| async {
            let r = tokio::time::timeout(
                RESULT_TIMEOUT,
                h.get_result(WorkflowGetResultOptions::default()),
            )
            .await;
            let n = ended.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = n;
            match r {
                Ok(Ok(outcome)) => Ok(outcome),
                Ok(Err(e)) => Err(format!("workflow failed: {e}")),
                Err(_) => Err("no result in time".to_owned()),
            }
        });
        let all = futures::future::join_all(waits);
        tokio::pin!(all);
        // The worker restart, when half of the runs ended.
        let results = loop {
            tokio::select! {
                results = &mut all => break results,
                _ = tokio::time::sleep(Duration::from_millis(20)) => {
                    if ended.load(Ordering::SeqCst) >= half
                        && let Some(tx) = restart_tx.take()
                    {
                        let _ = tx.send(());
                    }
                }
            }
        };
        if let Some(tx) = restart_tx.take() {
            let _ = tx.send(());
        }
        // T080: the code events of each history must have model names.
        let mut unknown = Vec::new();
        for h in &handles {
            let history = h
                .fetch_history(Default::default())
                .to_json()
                .await
                .ok()
                .and_then(|json| serde_json::from_slice::<serde_json::Value>(&json).ok());
            unknown.push(match history {
                Some(history) => unknown_event(&history).or_else(|| retry_budget_error(&history)),
                None => Some("the history could not be read".to_owned()),
            });
        }
        // The `state` query after the end (the second worker answers it).
        let mut queried = Vec::new();
        for h in &handles {
            let answer = tokio::time::timeout(
                RESULT_TIMEOUT,
                h.query(RunWorkflow::state, (), WorkflowQueryOptions::default()),
            )
            .await;
            queried.push(match answer {
                Ok(Ok(outcome)) => Ok(outcome),
                Ok(Err(e)) => Err(format!("state query failed: {e}")),
                Err(_) => Err("no state query answer in time".to_owned()),
            });
        }
        // Wait for the second worker, then stop it.
        loop {
            if let Some(stop) = second_slot.borrow().as_ref() {
                stop();
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        (results, unknown, queried)
    };
    let restart = async {
        let _ = restart_rx.await;
        let mut second = worker(runtime, server, queue, &scripts).await;
        let stop_second = second.shutdown_handle();
        *second_slot.borrow_mut() = Some(Box::new(stop_second));
        // The second worker polls first; then the first one shuts down gracefully.
        stop_first();
        second.run().await
    };
    let ((results, unknown, queried), first_done, second_done) =
        tokio::join!(body, first.run(), restart);
    first_done.expect("first worker stops cleanly");
    second_done.expect("second worker stops cleanly");

    let runs = scripts.runs.lock().unwrap();
    batch
        .iter()
        .zip(results.into_iter().zip(unknown).zip(queried))
        .map(|((id, _), ((result, unknown), queried))| Observed {
            log: runs.get(id).map(|r| r.log.clone()).unwrap_or_default(),
            outcome: result.as_ref().ok().cloned(),
            result: result.map(|o| o.state),
            queried,
            unknown,
        })
        .collect()
}

/// The difference between the trace and the run, if any.
fn compare(script: &Script, observed: &Observed) -> Option<String> {
    let expected: Vec<String> = script
        .entries
        .iter()
        .filter(|e| !e.optional())
        .map(Entry::label)
        .collect();
    let real: Vec<String> = observed
        .log
        .iter()
        .filter(|l| !l.ends_with(":CancelAtStart"))
        .cloned()
        .collect();
    if let Some(unknown) = &observed.unknown {
        return Some(unknown.clone());
    }
    if let Some(bad) = real.iter().find(|l| {
        l.starts_with("unexpected")
            || l.starts_with("reportState")
            || l.starts_with("no cancel")
            || l.starts_with("unknown")
    }) {
        return Some(bad.clone());
    }
    if real.len() < expected.len() || real[..expected.len()] != expected[..] {
        return Some("the attempts differ from the trace".into());
    }
    if let Some(outcome) = &observed.outcome {
        match &observed.queried {
            Ok(q) if q == outcome => {}
            Ok(q) => {
                return Some(format!(
                    "the state query answers {q:?}, the result is {outcome:?}"
                ));
            }
            Err(e) => return Some(e.clone()),
        }
    }
    if let Some(model) = script.outcome {
        if real.len() != expected.len() {
            return Some("attempts after the model run ended".into());
        }
        if let Ok(state) = &observed.result
            && let Err(unknown) = state_name(state)
        {
            return Some(unknown);
        }
        match &observed.result {
            Ok(state) if *state == model => {}
            Ok(state) => return Some(format!("outcome {state:?}, model {model:?}")),
            Err(e) => return Some(e.clone()),
        }
    } else if let Err(e) = &observed.result {
        return Some(e.clone());
    }
    None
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

fn record(seed: &str, traces: usize, steps: usize) -> Vec<Vec<Rec>> {
    TRACES.with(|t| t.borrow_mut().clear());
    let config = runner::Config {
        test_name: "run_workflow conformance (trace generation)".to_owned(),
        gen_config: RunConfig {
            spec: SPEC.to_owned(),
            main: Some("run_workflow_mbt".to_owned()),
            init: None,
            step: None,
            max_samples: Some(traces),
            max_steps: Some(steps),
            seed: seed.to_owned(),
        },
    };
    runner::run_test(Recorder, config).expect("generate and decode the model traces");
    TRACES.with(|t| t.borrow().clone())
}

fn report(
    seed: &str,
    index: usize,
    trace: &[Rec],
    script: &Script,
    observed: &Observed,
    why: &str,
) -> String {
    let mut text = format!(
        "conformance run_workflow: FAIL seed={seed} trace={} length={} {why}\n",
        index + 1,
        trace.len()
    );
    for (i, rec) in trace.iter().enumerate() {
        let wf = rec.after.wf();
        text += &format!(
            "  {i:>3} {:<15} pc={} stop={} outcome={:?} live={}\n",
            rec.action, wf.pc, wf.stop, wf.outcome, wf.live
        );
    }
    let expected: Vec<String> = script.entries.iter().map(Entry::label).collect();
    text += &format!(
        "model attempts:    {expected:?}\nobserved attempts: {:?}\n",
        observed.log
    );
    text += &format!(
        "model outcome: {:?}; workflow result: {:?}\n",
        script.outcome, observed.result
    );
    text
}

#[test]
#[ignore = "needs quint and the Temporal CLI: task conformance"]
fn run_workflow_conforms_to_the_model() {
    let traces = env_number("CONFORMANCE_TRACES", 1000);
    let steps = env_number("CONFORMANCE_STEPS", 40);
    let batch_size = env_number("CONFORMANCE_BATCH", 250).max(1);
    let seed = seed();
    println!("conformance run_workflow: {traces} traces of up to {steps} steps, seed={seed}");
    let recorded = record(&seed, traces, steps);
    assert!(!recorded.is_empty(), "no trace");
    let scripts: Vec<Script> = recorded
        .iter()
        .map(|t| derive(t).expect("map the trace to a script"))
        .collect();
    let done = scripts.iter().filter(|s| s.outcome.is_some()).count();
    println!(
        "conformance run_workflow: {} traces, {done} reach the end of the run",
        recorded.len()
    );

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let failures = rt.block_on(async {
        let port = free_port();
        let server: Url = format!("http://127.0.0.1:{port}").parse().unwrap();
        let env = WorkflowEnvironment::start_local(
            LocalWorkflowEnvironmentOptions::builder()
                .server_executable(server_executable())
                .port(port)
                .startup_timeout(Duration::from_secs(60))
                .build(),
        )
        .await
        .expect("start the Temporal dev server");
        let client = env.client().clone();
        let runtime = Runtime::from_current_tokio(Default::default()).expect("runtime");
        let tag = seed.trim_start_matches("0x");
        let mut failures = Vec::new();
        for (b, chunk) in scripts.chunks(batch_size).enumerate() {
            let start = b * batch_size;
            let batch: Vec<(String, &Script)> = chunk
                .iter()
                .enumerate()
                .map(|(i, s)| (format!("conformance-{tag}-{}", start + i + 1), s))
                .collect();
            let queue = format!("conformance-{tag}-{b}");
            let observed = run_batch(&runtime, &server, &client, &queue, &batch).await;
            for (i, obs) in observed.iter().enumerate() {
                if let Some(why) = compare(&scripts[start + i], obs) {
                    failures.push((
                        start + i,
                        why,
                        report(
                            &seed,
                            start + i,
                            &recorded[start + i],
                            &scripts[start + i],
                            obs,
                            "",
                        ),
                    ));
                }
            }
            println!(
                "conformance run_workflow: batch {} of {} done",
                b + 1,
                scripts.len().div_ceil(batch_size)
            );
            if !failures.is_empty() {
                break;
            }
        }
        // T030: run the first differing trace again, alone, with the same script.
        let mut out = Vec::new();
        if let Some((index, why, text)) = failures.into_iter().next() {
            let id = format!("conformance-{tag}-again-{}", index + 1);
            let again = run_batch(
                &runtime,
                &server,
                &client,
                &format!("conformance-{tag}-again"),
                &[(id, &scripts[index])],
            )
            .await;
            let reproduced = match compare(&scripts[index], &again[0]) {
                Some(_) => "the same trace failed again when run alone",
                None => "the same trace passed when run alone: the failure is not deterministic",
            };
            out.push(format!(
                "{text}difference: {why}\nreproduced: {reproduced}\n"
            ));
        }
        env.shutdown().await.expect("stop the Temporal dev server");
        out
    });
    if let Some(text) = failures.first() {
        panic!("{text}");
    }
    println!(
        "conformance run_workflow: pass, {} traces, seed={seed}",
        recorded.len()
    );
}

/// T080 (spec US2 scenario 3): each code state and event has a model name, the model has that
/// name, and each activity and signal of the committed histories has one.
#[test]
fn each_code_state_and_event_has_a_name_in_the_model() {
    use agent_runtime::activities::{
        DELETE_SANDBOX_POD, EXECUTE_IN_SANDBOX, ISSUE_RUN_TOKEN, REPORT_STATE, REVOKE_RUN_TOKEN,
    };
    for activity in [
        ISSUE_RUN_TOKEN,
        EXECUTE_IN_SANDBOX,
        DELETE_SANDBOX_POD,
        REVOKE_RUN_TOKEN,
        REPORT_STATE,
    ] {
        model_name(&format!("activity::{activity}")).expect("activity");
    }
    for state in [RunState::Completed, RunState::Stopped, RunState::Failed] {
        state_name(&state).expect("final state");
    }
    for (code, name) in CODE_TO_MODEL {
        assert!(
            MODEL.contains(&format!("\"{name}\"")) || MODEL.contains(&format!(" {name}(")),
            "run_workflow.qnt has no state or action {name:?} (code {code})"
        );
    }
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/replay/histories");
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).expect("histories") {
        let path = entry.expect("entry").path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let history: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
        seen += code_events(&history).len();
        assert_eq!(unknown_event(&history), None, "{}", path.display());
    }
    assert!(seen > 0, "no code event in the committed histories");
}

/// T080 (spec US2 scenario 3): a code state or event that the model does not have fails, and the
/// failure names it.
#[test]
fn an_unknown_code_state_or_event_fails_with_its_name() {
    let history = serde_json::json!({"events": [
        {"attributes": {"ActivityTaskScheduledEventAttributes": {"activity_type": {"name": "issueRunToken"}}}},
        {"attributes": {"ActivityTaskScheduledEventAttributes": {"activity_type": {"name": "notifyOwner"}}}},
        {"attributes": {"WorkflowExecutionSignaledEventAttributes": {"signal_name": "pause"}}},
    ]});
    let unknown = unknown_event(&history).expect("an unknown event");
    assert!(unknown.contains("`activity::notifyOwner`"), "{unknown}");
    let signal = serde_json::json!({"events": [
        {"attributes": {"WorkflowExecutionSignaledEventAttributes": {"signal_name": "pause"}}},
    ]});
    assert!(
        unknown_event(&signal)
            .expect("unknown signal")
            .contains("`signal::pause`")
    );
    let err = state_name(&RunState::Running).expect_err("running is no final state");
    assert!(err.contains("`RunState::Running`"), "{err}");
}
