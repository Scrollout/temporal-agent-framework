// -*- mode: Bluespec; -*-
// # Run lifecycle protocol model
//
// Scope: the protocol of one run across control-api (run store, start, stop, reconciler), the
// run workflow (agent-runtime), and the credential broker (run tokens). Owner: maintainers.
// Spec: specs/002-formal-verification (User Story 1, T022; FR-001, FR-017; research.md R6).
//
// The model imports the component models of the slices read-only:
// - S: services/control-api/verification/run_store.qnt
// - T: services/credential-broker/verification/run_tokens.qnt
// - W: services/agent-runtime/verification/run_workflow.qnt
// It connects them only through the actions of their published contracts:
// - POST /v1/runs (api/v1/main.tsp): store with the limit, then start `run-<runId>` (runs.rs)
// - POST /v1/runs/{id}/stop: read, signal `stop`, store `stopped` (stop.rs)
// - ingest API (api/v1/internal.md §2): chunks (forward → appendChunk), state (reportState → setFinal)
// - run token API (internal-contracts.md §3): issue (issueRunToken), revoke (revokeRunToken)
// - model proxy (internal-contracts.md, broker proxy): the sandbox sends a request with a run token;
//   the broker checks the token (consume_run_token) and goes on or rejects it (T109, FR-001)
// - the reconciler (reconcile.rs): start again (idempotent workflow id), or end a run whose
//   workflow is closed, or whose start was rejected
// The protocol adds: the unknown start outcome (T203), a control-api restart between store and
// start, and worker restarts.
//
// ## Platform assumptions (FR-009), in addition to those of the component models
// - A workflow id has at most one execution: control-api starts with
//   WorkflowIdReusePolicy::RejectDuplicate (temporal.rs), so the reconciler start is idempotent
//   (https://docs.temporal.io/workflow-execution/workflowid-runid#workflow-id-reuse-policy).
//   This holds while the namespace retention keeps the closed execution.
// - The reconciler's minimum age is longer than the start timeout of POST /v1/runs, so it never
//   races a start in progress (reconcile.rs). The model lets it act only after the start handler
//   ended.
// - The reconciler acts on a running run only if its workflow never started, its start was
//   rejected, or the workflow is closed. So the workflow's view of the stored final state (W) and
//   the run store (S) differ only after the workflow closed.
//
// ## Fairness (liveness properties)
// - Weak fairness on `systemStep` (not on the user's start and stop, nor on worker restarts): if
//   a system step that changes the state stays enabled, one happens. This covers "a worker
//   eventually runs each workflow task", "control-api is eventually reachable" (reportState), "the reconciler eventually runs", and "a start outcome is
//   eventually definite". Each failure (attempts, worker restarts, sandbox errors, unknown starts
//   at the API) is bounded, so the steps that remain are progress steps.
// - The model has no cycle other than self-loops (no step returns a run to an earlier state).
//
// ## Scaled constants (FR-009): see the component models; here:
// - MAX_RESTARTS: worker restarts in the whole system (worker_restarts; pr 2).
// - MAX_ATTEMPTS: attempts of each short activity (retries_per_step + 1; pr 3). The broker allows
//   MAX_ATTEMPTS issues per run (each attempt of issueRunToken may mint).
// - One owner (one fixed owner until sign-in exists; spec 001, FR-007b).
// - Proxy requests (T109): REQUESTS 1, REQUEST_LIMIT 1. A sandbox whose pod runs sends one request with
//   any token of its run, at any point of the protocol (between issue, re-issue, revoke, and expiry). The
//   protocol models the token check only (proxy steps 1 and 2); the audit steps after it (begin_use,
//   upstream call, complete_use) are local to the broker and checked in run_tokens.qnt with REQUESTS 3.
//   One request shows each answer (ok, rejected_limit is unreachable at one request, rejected_token);
//   more requests multiply the states without a new interaction with the run lifecycle.
//
// ## Checks and bound profiles (tools/verification/model_check.py)
// - quint-safety-run-lifecycle: P_REC_01, P_WF_01, P_TOKEN_01.
//   1. Proof: TLC searches all states with RUNS 1, MAX_SEQ 1, and the profile constants
//      MAX_ATTEMPTS (pr 3) and MAX_RESTARTS (pr 2).
//   2. Search at the profile bounds: `quint run` simulates RUNS 3 (pr; full 6) with RUN_LIMIT
//      2 (full 4), and also checks P_LIMIT_01; pr 2,000 traces of up to 60 steps, seeded by
//      QUINT_SEED. This is a random search, not a proof.
//   Reason: 3 runs do not fit an exhaustive search. Measured 2026-12-11: one run has 753 states
//   even with a reduced step, two runs more than 3.2 million with the full step, three did not
//   end in 280 s. Measured again 2026-12-12 (T076, FR-012a), TLC 8 workers, 3 GiB heap: 1 run 485,395
//   distinct states, depth 34, 13 s; 2 runs 6.8 million distinct states after 240 s at depth 20 of
//   about 68, the queue still growing (about 2.1 million new states per minute). The state space
//   grows about as the power of the run count (485,395^2 for 2 runs), so 3 runs (pr) and 6 runs
//   (full) do not fit any budget; symmetry over the run ids divides it by 2!, 3!, or 6! only.
//   The result of the check records the constants of each part (applied_bounds, below_profile).
//   The proof with one run is sound for these properties: each one is per run, and
//   runs interact only through the run limit (a refused run is never stored and has no
//   workflow) and worker restarts (a restart is one worker loss for each run with a live
//   attempt). P_LIMIT_01 is proved on the run store with 3 runs (quint-safety-run-limit), where
//   every final-state write may happen at any time, so each protocol caller is covered.
// - quint-liveness-run-lifecycle: P_WF_01_LIVE, P_REC_01_LIVE with TLC, RUNS 1, MAX_SEQ 0 (the
//   same reason). MAX_SEQ 0: the chunks do not change whether a run ends (the 409 path ends an
//   attempt like `done`); with MAX_SEQ 1 the check took 134 s.

module run_lifecycle {
  const RUNS: Set[str]
  const RUN_LIMIT: int
  const MAX_ATTEMPTS: int
  const MAX_RESTARTS: int
  const MAX_SEQ: int

  import run_store(RUNS = RUNS, OWNERS = Set("o1"), RUN_LIMIT = RUN_LIMIT, MAX_SEQ = MAX_SEQ) as S
    from "../../../services/control-api/verification/run_store"
  import run_tokens(RUNS = RUNS, MAX_ISSUES = MAX_ATTEMPTS, REQUEST_LIMIT = 1, REQUESTS = 1) as T
    from "../../../services/credential-broker/verification/run_tokens"
  import run_workflow(RUNS = RUNS, MAX_ATTEMPTS = MAX_ATTEMPTS, MAX_WORKER_LOSSES = MAX_RESTARTS,
                      MAX_SEQ = MAX_SEQ, DELETE_POD_PATCH = true, WORKER_LOSS_PATCH = true,
                      TIME_BOUND_PATCH = true) as W
    from "../../../services/agent-runtime/verification/run_workflow"

  // The POST /v1/runs handler of each run id: idle → storing → stored (start in flight) → done;
  // refused (429). "done" also after a control-api restart or an unknown start outcome.
  var api: str -> str
  // Workflow executions started per run (ghost of P_REC_01).
  var execs: str -> int
  // Worker restarts so far.
  var restarts: int
  // The last protocol event (counterexample column "action").
  var event: { name: str, detail: str }

  // ---- component helpers: one component action. The ghosts of the components stay unchanged:
  // the protocol checks no property that reads them, and they would multiply the states.
  // `event` names the step instead.
  action sDo(a: bool, name: str, r: str): bool = all { a, S::keepGhosts }
  action tDo(a: bool, name: str, r: str): bool = all { a, T::keepGhosts }
  action wDo(a: bool, name: str): bool = all { a, W::keepGhosts }
  action keep = all { api' = api, execs' = execs, restarts' = restarts }

  // Helpers for the seeded defects (a mutant cannot name the components of this model).
  action keepComponents = all { S::stutter, T::stutter, W::stutter }
  def wfPc(r: str): str = W::wf.get(r).pc
  // A run that the reconciler lists: running, and its start handler ended.
  def staleRunning(r: str): bool =
    S::runs.get(r).state == "running" and Set("done", "refused").contains(api.get(r))

  def stored(r: str): bool = S::runs.get(r).state != S::NONE
  def final(r: str): bool = S::isFinal(S::runs.get(r).state)

  // ---- POST /v1/runs: RunStore::start (lock, count, insert) ...
  action apiLock(r: str): bool = all {
    api.get(r) == "idle",
    sDo(S::startLock(r, "o1"), "startLock", r), T::stutter, W::stutter,
    api' = api.set(r, "storing"), execs' = execs, restarts' = restarts, event' = { name: "apiLock", detail: "" },
  }
  action apiCount(r: str): bool = all {
    sDo(S::startCount(r), "startCount", r), T::stutter, W::stutter, keep, event' = { name: "apiCount", detail: "" },
  }
  action apiInsert(r: str): bool = all {
    S::startTx.get(r).phase == "counted",
    sDo(S::startInsert(r), "startInsert", r), T::stutter, W::stutter,
    api' = api.set(r, if (S::startTx.get(r).count < RUN_LIMIT) "stored" else "refused"),
    execs' = execs, restarts' = restarts, event' = { name: "apiInsert", detail: "" },
  }

  // ... then start `run-<runId>`: started; unknown outcome with or without a started workflow
  // (T203: the run stays running); rejected (the run ends failed); or control-api restarts first.
  action apiStartWorkflow(r: str, how: str): bool = all {
    api.get(r) == "stored",
    if (how == "started" or how == "unknownStarted")
      all { wDo(W::wfStart(r), "wfStart"), S::stutter, execs' = execs.set(r, execs.get(r) + 1) }
    else if (how == "rejected")
      all { sDo(S::setFinal(r, "failed", true), "setFinal", r), W::stutter, execs' = execs }
    else all { S::stutter, W::stutter, execs' = execs },
    T::stutter,
    api' = api.set(r, "done"), restarts' = restarts, event' = { name: "apiStart", detail: how },
  }

  // ---- POST /v1/runs/{id}/stop: read the run (final: 200, nothing), signal `stop` if the
  // workflow runs, ...
  action apiStopRead(r: str): bool = {
    val w = W::wf.get(r)
    all {
      sDo(S::stopRead(r), "stopRead", r),
      if (S::runs.get(r).state == "running" and w.pc != "none" and w.pc != "done" and not(w.stop))
        wDo(W::signalStop(r), "signalStop")
      else W::stutter,
      T::stutter, keep, event' = { name: "apiStopRead", detail: "" },
    }
  }
  // ... then store `stopped` (conditional). The workflow sees it as a 409 to its next chunk.
  action apiStopWrite(r: str): bool = all {
    sDo(S::stopWrite(r), "stopWrite", r),
    if (W::wf.get(r).stop and W::world.get(r).final == "") wDo(W::userStopStored(r), "userStopStored")
    else W::stutter,
    T::stutter, keep, event' = { name: "apiStopWrite", detail: "" },
  }

  // ---- reconciler pass on one stale running run (reconcile.rs)
  // No workflow: start it (new), or the start is rejected (run ends failed), or unknown (no change).
  // A closed workflow: store its final state. A running workflow: nothing.
  action reconcile(r: str, how: str): bool = {
    val w = W::wf.get(r)
    all {
      staleRunning(r),
      if (w.pc == "none" and how == "started")
        all { wDo(W::wfStart(r), "wfStart"), S::stutter, execs' = execs.set(r, execs.get(r) + 1) }
      else if (w.pc == "none" and how == "rejected")
        all { sDo(S::setFinal(r, "failed", true), "setFinal", r), W::stutter, execs' = execs }
      else if (w.pc == "done" and how == "started")
        all { sDo(S::setFinal(r, w.outcome, w.outcome == "failed"), "setFinal", r), W::stutter, execs' = execs }
      else all { S::stutter, W::stutter, execs' = execs },
      T::stutter, api' = api, restarts' = restarts, event' = { name: "reconcile", detail: how },
    }
  }

  // ---- workflow steps with their contract calls
  // issueRunToken → POST /internal/v1/run-tokens (re-issue revokes the active token)
  action wfIssueOk(r: str): bool = all {
    wDo(W::issueOk(r), "issueOk"), tDo(T::issue(r), "issue", r), S::stutter, keep, event' = { name: "issueRunToken", detail: "" },
  }
  action wfIssueFails(r: str, minted: bool): bool = all {
    wDo(W::issueFails(r, minted), "issueFails"),
    if (minted) tDo(T::issue(r), "issue", r) else T::stutter,
    S::stutter, keep, event' = { name: "issueRunToken", detail: "fails" },
  }
  // revokeRunToken → DELETE /internal/v1/run-tokens/{runId}
  action wfRevokeOk(r: str): bool = all {
    wDo(W::revokeOk(r), "revokeOk"), tDo(T::revoke(r), "revoke", r), S::stutter, keep, event' = { name: "revokeRunToken", detail: "" },
  }
  action wfRevokeFails(r: str, done: bool): bool = all {
    wDo(W::revokeFails(r, done), "revokeFails"),
    if (done) tDo(T::revoke(r), "revoke", r) else T::stutter,
    S::stutter, keep, event' = { name: "revokeRunToken", detail: "fails" },
  }
  // forward → POST /internal/v1/runs/{id}/chunks
  action wfForward(r: str): bool = {
    val x = W::world.get(r)
    all {
      wDo(W::forward(r), "forward"),
      if (x.final == "" and x.forwarded < x.produced)
        sDo(S::appendChunk(r, x.forwarded + 1, "a"), "appendChunk", r)
      else S::stutter,
      T::stutter, keep, event' = { name: "ingestChunks", detail: "" },
    }
  }
  // reportState → POST /internal/v1/runs/{id}/state
  action wfReportOk(r: str): bool = all {
    wDo(W::reportOk(r), "reportOk"),
    sDo(S::setFinal(r, W::wf.get(r).outcome, W::wf.get(r).outcome == "failed"), "setFinal", r),
    T::stutter, keep, event' = { name: "reportState", detail: "" },
  }
  action wfReportLost(r: str): bool = all {
    wDo(W::reportLost(r), "reportLost"),
    sDo(S::setFinal(r, W::wf.get(r).outcome, W::wf.get(r).outcome == "failed"), "setFinal", r),
    T::stutter, keep, event' = { name: "reportState", detail: "lost" },
  }
  // The broker token expires (backstop after revokeRunToken gave up).
  action wfTokenExpires(r: str): bool = all {
    wDo(W::tokenExpires(r), "tokenExpires"),
    tDo(T::expire(r, T::tokens.get(r).length()), "expire", r),
    S::stutter, keep, event' = { name: "tokenExpires", detail: "" },
  }
  // ---- model proxy (T109): the sandbox of run r (its pod runs) sends request 1 with token n of the run.
  action sandboxRequest(r: str, n: int): bool = all {
    W::world.get(r).pod == "running",
    tDo(T::checkRequest(r, n, 1), "checkRequest", r),
    S::stutter, W::stutter, keep, event' = { name: "proxyRequest", detail: "" },
  }

  // A workflow step with no contract call.
  action wfLocal(r: str, name: str): bool = all {
    if (name == "execStart") wDo(W::execStart(r), name)
    else if (name == "runnerWrite") wDo(W::runnerWrite(r), name)
    else if (name == "runnerDone") wDo(W::runnerEnd(r, "done"), name)
    else if (name == "runnerError") wDo(W::runnerEnd(r, "error"), name)
    else if (name == "attemptEnds") wDo(W::attemptEnds(r), name)
    else if (name == "sandboxError") wDo(W::sandboxError(r), name)
    else if (name == "timeBound") wDo(W::timeBound(r), name)
    else if (name == "stopSeen") wDo(W::stopSeen(r), name)
    else if (name == "cancelAck") wDo(W::cancelAck(r), name)
    else if (name == "deleteOk") wDo(W::deleteOk(r), name)
    else if (name == "deleteFails") wDo(W::deleteFails(r, false), name)
    else if (name == "reportRejected") wDo(W::reportRejected(r), name)
    else wDo(W::podDeadline(r), "podDeadline"),
    S::stutter, T::stutter, keep, event' = { name: name, detail: "" },
  }
  pure val LOCAL: Set[str] = Set("execStart", "runnerWrite", "runnerDone", "runnerError", "attemptEnds",
    "sandboxError", "timeBound", "stopSeen", "cancelAck", "deleteOk", "deleteFails", "reportRejected",
    "podDeadline")
  // A worker restart: each live executeInSandbox attempt is lost.
  action workerRestart: bool = all {
    restarts < MAX_RESTARTS,
    wDo(W::workerRestart, "workerRestart"), S::stutter, T::stutter,
    api' = api, execs' = execs, restarts' = restarts + 1, event' = { name: "workerRestart", detail: "" },
  }

  // ---- steps (the conformance and history checkers use these names)
  action apiLockStep = nondet r = RUNS.oneOf() apiLock(r)
  action apiCountStep = nondet r = RUNS.oneOf() apiCount(r)
  action apiInsertStep = nondet r = RUNS.oneOf() apiInsert(r)
  action apiStartWorkflowStep = nondet r = RUNS.oneOf()
    // lost: the outcome is unknown and no workflow started, or control-api restarted first.
    nondet how = Set("started", "unknownStarted", "lost", "rejected").oneOf()
    apiStartWorkflow(r, how)
  action apiStopReadStep = nondet r = RUNS.oneOf() apiStopRead(r)
  action apiStopWriteStep = nondet r = RUNS.oneOf() apiStopWrite(r)
  action reconcileStep = nondet r = RUNS.oneOf() nondet how = Set("started", "rejected", "unknown").oneOf()
    reconcile(r, how)
  action wfIssueOkStep = nondet r = RUNS.oneOf() wfIssueOk(r)
  action wfIssueFailsStep = nondet r = RUNS.oneOf() nondet m = Set(true, false).oneOf() wfIssueFails(r, m)
  action wfRevokeOkStep = nondet r = RUNS.oneOf() wfRevokeOk(r)
  action wfRevokeFailsStep = nondet r = RUNS.oneOf() nondet d = Set(true, false).oneOf() wfRevokeFails(r, d)
  action wfForwardStep = nondet r = RUNS.oneOf() wfForward(r)
  action wfReportOkStep = nondet r = RUNS.oneOf() wfReportOk(r)
  action wfReportLostStep = nondet r = RUNS.oneOf() wfReportLost(r)
  action wfTokenExpiresStep = nondet r = RUNS.oneOf() wfTokenExpires(r)
  action wfLocalStep = nondet r = RUNS.oneOf() nondet name = LOCAL.oneOf() wfLocal(r, name)
  action sandboxRequestStep = nondet r = RUNS.oneOf() nondet n = 1.to(MAX_ATTEMPTS).oneOf() sandboxRequest(r, n)

  action init = all {
    S::init, T::init, W::init,
    api' = RUNS.mapBy(_ => "idle"),
    execs' = RUNS.mapBy(_ => 0),
    restarts' = 0,
    event' = { name: "init", detail: "" },
  }

  // The steps of the system: the API handlers after their request arrived, the reconciler, the
  // workflow and its activities. The fairness of the liveness properties is on these steps only.
  action systemStep = any {
    apiCountStep, apiInsertStep, apiStartWorkflowStep, apiStopWriteStep, reconcileStep,
    wfIssueOkStep, wfIssueFailsStep, wfRevokeOkStep, wfRevokeFailsStep, wfForwardStep,
    wfReportOkStep, wfReportLostStep, wfTokenExpiresStep, wfLocalStep,
  }

  // The steps of the environment: a user starts or stops a run, a worker restarts, a sandbox sends a
  // proxy request (no fairness: the sandbox may never send one).
  action step = any { systemStep, apiLockStep, apiStopReadStep, workerRestart, sandboxRequestStep }

  // The step of the liveness check (quint-liveness-run-lifecycle): `step` without proxy requests (T109).
  // Sound for P_WF_01_LIVE and P_REC_01_LIVE: a proxy request changes only the token count, `consumed`, and the
  // request record. No property, no `cleaned` or `final`, and no guard of a system step reads them (issue reads
  // only `revoked`; `valid` reads `revoked` and `expired`). So removing these steps from a behaviour keeps every
  // other state and the fairness of each system step. Reason: with them, the check took 120 s (budget 2 min);
  // without, 43 s (2026-12-12).
  action stepNoProxy = any { systemStep, apiLockStep, apiStopReadStep, workerRestart }

  // ---- properties (tools/verification/properties.yaml)
  // P-REC-01, safety part: never two workflows of one run.
  // Source: specs/001-tracer-bullet/spec.md (FR-010)
  val P_REC_01 = RUNS.forall(r => execs.get(r) <= 1)
  // P-WF-01, bounded-response form across the components (W's view and the broker agree).
  // Source: specs/001-tracer-bullet/spec.md (FR-010, FR-011, FR-012)
  val P_WF_01 = and {
    W::P_WF_01,
    RUNS.forall(r => W::wf.get(r).pc == "done" and not(W::wf.get(r).revokeGaveUp)
      implies T::activeIn(T::tokens.get(r)) == 0),
  }
  // Source: specs/001-tracer-bullet/spec.md (FR-007b)
  val P_LIMIT_01 = S::P_LIMIT_01
  // Source: specs/001-tracer-bullet/data-model.md#runtoken-owner-credential-broker
  val P_TOKEN_01 = T::P_TOKEN_01

  // The variables of the code (no ghost), for the fairness of the liveness properties. A step
  // that changes only ghosts (e.g. a reconciler pass that changes nothing) is a stutter step.
  val codeVars = (S::runs, S::chunks, S::startTx, S::lockHolder, S::stopPending, S::scanPending,
    T::tokens, T::consumed, T::requests, T::audit, W::wf, W::world, api, restarts)

  // The broker accepts no token of the run (each one is revoked or expired).
  def noValidToken(r: str): bool = T::tokens.get(r).foldl(true, (acc, t) => acc and not(T::valid(t)))

  // P-WF-01: each run whose workflow started is eventually cleaned up: the workflow is done, its
  // pod does not run (deleted, or ended by its deadline), and the broker accepts no token of the
  // run (revoked, or expired).
  def cleaned(r: str): bool = and {
    W::wf.get(r).pc == "done",
    W::world.get(r).pod != "running",
    noValidToken(r),
  }
  temporal wfProgress = RUNS.forall(r => always(W::wf.get(r).pc != "none" implies eventually(cleaned(r))))
  // Source: specs/001-tracer-bullet/spec.md (FR-010, FR-011, FR-012)
  temporal P_WF_01_LIVE = weakFair(systemStep, codeVars).implies(wfProgress)

  // P-REC-01: each stored run eventually has a final state (through its workflow, or the
  // reconciler), so it never holds a slot of the run limit for good.
  temporal recProgress = RUNS.forall(r => always(stored(r) implies eventually(final(r))))
  // Source: specs/001-tracer-bullet/spec.md (FR-010)
  temporal P_REC_01_LIVE = weakFair(systemStep, codeVars).implies(recProgress)
}
