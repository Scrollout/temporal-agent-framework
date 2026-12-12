// -*- mode: Bluespec; -*-
// # Run workflow model (agent-runtime)
//
// Scope: `RunWorkflow` and the effects of its activities on the world of one run (broker token,
// sandbox pod, runner output, control-api ingest). Owner: agent-runtime.
// Spec: specs/002-formal-verification (User Story 1, T021).
// The model describes these files. A change to one of them needs a change here:
// - internal/workflows/run.rs (flow, stop signal, patches, retry policies, outcome)
// - internal/activities/mod.rs (ExecuteProgress: lastSeq and the sandbox error budget)
// - internal/activities/sandbox.rs (create or reattach, forward after lastSeq, 409 → RunEnded,
//   cancel keeps the pod, deleteSandboxPod, reportState)
// - internal/activities/token.rs (issue revokes the old token at the broker; revoke is idempotent)
//
// ## Flow (run.rs)
// issueRunToken → (stop: skip the sandbox) → executeInSandbox → deleteSandboxPod (patch
// `delete-sandbox-pod`) → revokeRunToken → reportState. Any failure ends the run `failed`.
// A stop during executeInSandbox cancels it and waits for the cancellation (WaitCancellationCompleted).
// A stop that is set when executeInSandbox ends wins over its result (T124).
//
// ## Platform assumptions (FR-009)
// - Activities run at least once (https://docs.temporal.io/activities#activity-execution): an
//   attempt can do its effect and lose its result; the retry does the effect again. The model has
//   a `...Lost` step for each activity with an effect.
// - Signals to one workflow are delivered in order and are seen at the next workflow task
//   (https://docs.temporal.io/sending-messages#sending-signals).
// - The server ends a retry series after `maximum_attempts` attempts, or after schedule-to-close
//   (https://docs.temporal.io/encyclopedia/retry-policies).
// - A cancel of a running activity with WaitCancellationCompleted completes when the attempt ends
//   (https://docs.temporal.io/activities#cancellation).
// - An attempt that the server ended (heartbeat timeout, start-to-close, schedule-to-close)
//   forwards no chunk and mints no token after its retry starts or after the workflow moves on.
//   Temporal does not guarantee this: the SDK cancels the attempt at its next heartbeat
//   (HEARTBEAT_THROTTLE_INTERVAL 1 s, local heartbeat timeout). It is a timing assumption. Its
//   residual risk: a late chunk is a replay (same pod, dedup by seq) or gets 409 after the final
//   state; a late token mint ends by expiry (BROKER_TOKEN_TTL_SECONDS).
// - The runner output is the same on each reattach to one pod (one pod per run, `run-<runId>`).
// - Backstops: the kubelet ends a pod after activeDeadlineSeconds (pod.rs, T181); the broker
//   rejects a token after expires_at. The model uses them only after deleteSandboxPod or
//   revokeRunToken gave up (their failures are dropped after SHORT_ACTIVITY_MAX_ATTEMPTS).
//
// ## Fairness (liveness: tools/verification/protocol/run_lifecycle.qnt)
// - A worker eventually runs each workflow task and each activity attempt.
// - control-api is eventually reachable: reportState retries without an attempt limit (T120), so
//   it ends only under this assumption (research.md R2). It is an assumption, not a proof.
// - The runner eventually ends (done or error), or the time bound ends executeInSandbox.
//
// ## Scaled constants (FR-009)
// - SHORT_ACTIVITY_MAX_ATTEMPTS 5 → MAX_ATTEMPTS (retries_per_step + 1; pr 3).
// - EXECUTE_MAX_ATTEMPTS 3 (sandbox errors) → MAX_ATTEMPTS (pr 3, the real value).
// - MAX_WORKER_LOSSES 20 → MAX_WORKER_LOSSES (worker_restarts; pr 2). The budget logic is the
//   same for any value: the model reaches "budget used up" with 2.
// - Output: MAX_SEQ 2 chunks. Two show a replay after a reattach and a gap.
// - Time: no clock. The time bound (EXECUTE_SCHEDULE_TO_CLOSE) can end executeInSandbox at any
//   step; token expiry and the pod deadline can happen at any step after the give-up.
// - One run (RUNS 1): runs share no workflow state. A worker restart is a worker loss of each run
//   with a live attempt; per run it is one loss. The protocol model has 3 runs.
//
// ## Legacy variants (data-model.md "Legacy variants"; patch markers of run.rs)
// - DELETE_POD_PATCH (`delete-sandbox-pod`): false → no deleteSandboxPod; P_WF_01 has no pod clause.
// - WORKER_LOSS_PATCH (`worker-loss-budget`): false → worker losses use the MAX_ATTEMPTS budget.
// - TIME_BOUND_PATCH (`execute-time-bound`): false → no schedule-to-close time bound.
//
// ## Properties (tools/verification/properties.yaml)
// - P_WF_01 (bounded-response form, research.md R2), P_WF_02, P_WF_03 (vals at the end).
module run_workflow {
  const RUNS: Set[str]
  const MAX_ATTEMPTS: int
  const MAX_WORKER_LOSSES: int
  const MAX_SEQ: int
  const DELETE_POD_PATCH: bool
  const WORKER_LOSS_PATCH: bool
  const TIME_BOUND_PATCH: bool

  // Workflow state. pc: none → issue → execute (→ cancelling) → delete → revoke → report → done.
  type Wf = {
    pc: str,
    stop: bool,       // stop_requested (signal `stop`)
    outcome: str,     // "" | completed | stopped | failed
    attempts: int,    // failed attempts of the current short activity (issue, delete, revoke)
    sbErrors: int,    // ExecuteProgress.sandbox_errors
    losses: int,      // worker losses of executeInSandbox
    live: bool,       // an executeInSandbox attempt runs
    deleteGaveUp: bool,
    revokeGaveUp: bool,
  }

  // The world of the run, as the activities see it.
  type World = {
    tokens: int,      // active run tokens at the broker
    pod: str,         // none | running | deleted | ended (activeDeadlineSeconds)
    podCreates: int,  // pods created (create, not reattach)
    produced: int,    // chunks the runner wrote
    runner: str,      // "" | done | error
    forwarded: int,   // lastSeq of the heartbeat: the highest forwarded seq
    stored: int,      // last_seq in control-api
    final: str,       // the final state in control-api, "" while running
  }

  pure val NO_WF: Wf = { pc: "none", stop: false, outcome: "", attempts: 0, sbErrors: 0, losses: 0,
                         live: false, deleteGaveUp: false, revokeGaveUp: false }
  pure val NO_WORLD: World = { tokens: 0, pod: "none", podCreates: 0, produced: 0, runner: "",
                               forwarded: 0, stored: 0, final: "" }
  pure val AFTER_EXECUTE: Set[str] = Set("delete", "revoke", "report", "done")

  var wf: str -> Wf
  var world: str -> World
  // ---- ghosts
  var lastAction: str
  // stored chunks when reportState started (-1: not started), for P_WF_02
  var storedAtReport: str -> int
  // the first final state seen in control-api, for P_WF_03 (a replayed report changes nothing)
  var seenFinal: str -> str

  // ---- helpers
  action setWf(r: str, w: Wf): bool = all { wf' = wf.set(r, w), world' = world }
  action setBoth(r: str, w: Wf, x: World): bool = all { wf' = wf.set(r, w), world' = world.set(r, x) }

  // The step after executeInSandbox: deleteSandboxPod with the patch, else revokeRunToken.
  pure val AFTER_SANDBOX: str = if (DELETE_POD_PATCH) "delete" else "revoke"

  // executeInSandbox ended with `outcome` (T124: a set stop wins).
  pure def executed(w: Wf, outcome: str): Wf =
    w.with("pc", AFTER_SANDBOX).with("live", false).with("attempts", 0)
     .with("outcome", if (w.stop) "stopped" else outcome)

  // Total attempts that the retry policy allows (worker-loss-budget patch, T158).
  pure val EXECUTE_ATTEMPT_LIMIT: int =
    if (WORKER_LOSS_PATCH) MAX_ATTEMPTS + MAX_WORKER_LOSSES else MAX_ATTEMPTS

  // ---- start (control-api starts `run-<runId>`)
  action wfStart(r: str): bool = all {
    wf.get(r).pc == "none",
    setWf(r, wf.get(r).with("pc", "issue")),
  }

  // ---- signal `stop` (stop.rs sends it before it stores `stopped`)
  action signalStop(r: str): bool = all {
    wf.get(r).pc != "none", wf.get(r).pc != "done", not(wf.get(r).stop),
    setWf(r, wf.get(r).with("stop", true)),
  }

  // ---- issueRunToken (token.rs: the broker revokes the active token when it mints a new one)
  pure def mint(x: World): World = x.with("tokens", 1)

  action issueOk(r: str): bool = {
    val w = wf.get(r)
    all {
      w.pc == "issue",
      setBoth(r, if (w.stop) w.with("pc", "revoke").with("outcome", "stopped").with("attempts", 0)
                 else w.with("pc", "execute").with("attempts", 0),
              mint(world.get(r))),
    }
  }

  // An attempt fails (broker down, timeout, worker loss); with `minted` it minted before.
  action issueFails(r: str, minted: bool): bool = {
    val w = wf.get(r)
    val x = if (minted) mint(world.get(r)) else world.get(r)
    all {
      w.pc == "issue",
      setBoth(r, if (w.attempts + 1 >= MAX_ATTEMPTS)
                   w.with("pc", "revoke").with("outcome", "failed").with("attempts", 0)
                 else w.with("attempts", w.attempts + 1),
              x),
    }
  }

  // ---- executeInSandbox
  // An attempt starts: create the pod (lastSeq 0) or reattach (409); with lastSeq > 0 and no pod,
  // a new pod would print other output: non-retryable failure.
  action execStart(r: str): bool = {
    val w = wf.get(r)
    val x = world.get(r)
    all {
      w.pc == "execute", not(w.live), not(w.stop),
      if (x.forwarded > 0 and x.pod != "running")
        setWf(r, executed(w, "failed"))
      else
        setBoth(r, w.with("live", true),
                if (x.pod == "running") x
                else x.with("pod", "running").with("podCreates", x.podCreates + 1)),
    }
  }

  // The runner writes a chunk, or ends.
  action runnerWrite(r: str): bool = {
    val x = world.get(r)
    all {
      x.pod == "running", x.runner == "", x.produced < MAX_SEQ,
      setBoth(r, wf.get(r), x.with("produced", x.produced + 1)),
    }
  }

  action runnerEnd(r: str, how: str): bool = {
    val x = world.get(r)
    all {
      x.pod == "running", x.runner == "",
      setBoth(r, wf.get(r), x.with("runner", how)),
    }
  }

  // The live attempt forwards the next chunk (seq > lastSeq). control-api stores it if the run is
  // running (append.sql ignores a stored seq); after a final state it answers 409 → RunEnded:
  // the attempt ends Ok (T124).
  action forward(r: str): bool = {
    val w = wf.get(r)
    val x = world.get(r)
    all {
      w.live, x.forwarded < x.produced,
      if (x.final == "")
        setBoth(r, w, x.with("forwarded", x.forwarded + 1)
                       .with("stored", if (x.forwarded + 1 > x.stored) x.forwarded + 1 else x.stored))
      else
        setWf(r, if (w.pc == "cancelling") executed(w, "stopped") else executed(w, "completed")),
    }
  }

  // The attempt reaches the runner's end: done → Ok; error → non-retryable failure.
  action attemptEnds(r: str): bool = {
    val w = wf.get(r)
    val x = world.get(r)
    all {
      w.live, x.runner != "", x.forwarded == x.produced,
      setWf(r, executed(w, if (x.runner == "done") "completed" else "failed")),
    }
  }

  // A retryable sandbox error (e.g. Kubernetes 5xx): the budget of EXECUTE_MAX_ATTEMPTS errors.
  action sandboxError(r: str): bool = {
    val w = wf.get(r)
    val used = if (WORKER_LOSS_PATCH) w.sbErrors + 1 else w.sbErrors + w.losses + 1
    all {
      w.live,
      setWf(r, if (w.pc == "cancelling") executed(w, "stopped")
               else if (used >= MAX_ATTEMPTS) executed(w, "failed")
               else w.with("live", false).with("sbErrors", w.sbErrors + 1)),
    }
  }

  // A worker loss (crash, SIGTERM, heartbeat timeout). The server retries until the attempt limit.
  pure def afterLoss(w: Wf): Wf =
    if (w.pc == "cancelling") executed(w, "stopped")
    else if (w.sbErrors + w.losses + 1 >= EXECUTE_ATTEMPT_LIMIT)
      executed(w, "failed").with("losses", w.losses + 1)
    else w.with("live", false).with("losses", w.losses + 1)

  action workerLoss(r: str): bool = {
    val w = wf.get(r)
    all {
      w.live, w.losses < MAX_WORKER_LOSSES + 1,
      setWf(r, afterLoss(w)),
    }
  }

  // A worker restart: each live executeInSandbox attempt of each run is lost at once. The
  // protocol model bounds the restarts (worker_restarts).
  action workerRestart: bool = all {
    RUNS.exists(r => wf.get(r).live),
    wf' = RUNS.mapBy(r => if (wf.get(r).live) afterLoss(wf.get(r)) else wf.get(r)),
    world' = world,
  }

  // Schedule-to-close (T167): executeInSandbox ends failed at any time.
  action timeBound(r: str): bool = {
    val w = wf.get(r)
    all {
      TIME_BOUND_PATCH, w.pc == "execute",
      setWf(r, executed(w, "failed")),
    }
  }

  // The workflow sees `stop` during executeInSandbox: a live attempt gets a cancel and the workflow
  // waits; with no live attempt (before the first or between two attempts) it ends at once.
  action stopSeen(r: str): bool = {
    val w = wf.get(r)
    all {
      w.pc == "execute", w.stop,
      setWf(r, if (w.live) w.with("pc", "cancelling") else executed(w, "stopped")),
    }
  }

  // The attempt handles the cancel: it stops forwarding and keeps the pod (T063, T153).
  action cancelAck(r: str): bool = {
    val w = wf.get(r)
    all {
      w.pc == "cancelling", w.live,
      setWf(r, executed(w, "stopped")),
    }
  }

  // ---- deleteSandboxPod (patch delete-sandbox-pod): idempotent (404 is success).
  pure def deletePod(x: World): World = if (x.pod == "running") x.with("pod", "deleted") else x

  action deleteOk(r: str): bool = all {
    wf.get(r).pc == "delete",
    setBoth(r, wf.get(r).with("pc", "revoke").with("attempts", 0), deletePod(world.get(r))),
  }

  // An attempt fails; with `done` its delete happened. After MAX_ATTEMPTS the failure is dropped.
  action deleteFails(r: str, done: bool): bool = {
    val w = wf.get(r)
    all {
      w.pc == "delete",
      setBoth(r, if (w.attempts + 1 >= MAX_ATTEMPTS)
                   w.with("pc", "revoke").with("attempts", 0).with("deleteGaveUp", true)
                 else w.with("attempts", w.attempts + 1),
              if (done) deletePod(world.get(r)) else world.get(r)),
    }
  }

  // ---- revokeRunToken: idempotent (broker 204 also without an active token).
  pure def revokeToken(x: World): World = x.with("tokens", 0)

  action revokeOk(r: str): bool = all {
    wf.get(r).pc == "revoke",
    setBoth(r, wf.get(r).with("pc", "report").with("attempts", 0), revokeToken(world.get(r))),
  }

  action revokeFails(r: str, done: bool): bool = {
    val w = wf.get(r)
    all {
      w.pc == "revoke",
      setBoth(r, if (w.attempts + 1 >= MAX_ATTEMPTS)
                   w.with("pc", "report").with("attempts", 0).with("revokeGaveUp", true)
                 else w.with("attempts", w.attempts + 1),
              if (done) revokeToken(world.get(r)) else world.get(r)),
    }
  }

  // ---- reportState: retries without a limit (T120). control-api stores the final state once.
  pure def storeFinal(x: World, outcome: str): World =
    if (x.final == "") x.with("final", outcome) else x

  action reportOk(r: str): bool = {
    val w = wf.get(r)
    val x = world.get(r)
    all {
      w.pc == "report",
      // T125: the answer is the state that control-api holds; it becomes the outcome.
      setBoth(r, w.with("pc", "done").with("outcome", if (x.final == "") w.outcome else x.final),
              storeFinal(x, w.outcome)),
    }
  }

  // An attempt stored the state but lost the answer: the retry gets the stored state (Unchanged).
  action reportLost(r: str): bool = all {
    wf.get(r).pc == "report",
    setBoth(r, wf.get(r), storeFinal(world.get(r), wf.get(r).outcome)),
  }

  // A non-retryable answer (e.g. 404): the retries end; the reconciler ends the run (T183).
  action reportRejected(r: str): bool = all {
    wf.get(r).pc == "report",
    setWf(r, wf.get(r).with("pc", "done")),
  }

  // ---- control-api stores `stopped` after the stop signal (stop.rs step 4).
  action userStopStored(r: str): bool = all {
    wf.get(r).stop, world.get(r).final == "",
    setBoth(r, wf.get(r), world.get(r).with("final", "stopped")),
  }

  // ---- backstops, only after a give-up (see the header)
  action podDeadline(r: str): bool = all {
    world.get(r).pod == "running", wf.get(r).pc == "done",
    wf.get(r).deleteGaveUp or not(DELETE_POD_PATCH),
    setBoth(r, wf.get(r), world.get(r).with("pod", "ended")),
  }

  action tokenExpires(r: str): bool = all {
    world.get(r).tokens > 0, wf.get(r).pc == "done", wf.get(r).revokeGaveUp,
    setBoth(r, wf.get(r), world.get(r).with("tokens", 0)),
  }

  // ---- ghosts
  action ghost = all {
    storedAtReport' = RUNS.mapBy(r =>
      if (storedAtReport.get(r) < 0 and Set("report", "done").contains(wf.get(r).pc)) world.get(r).stored
      else storedAtReport.get(r)),
    seenFinal' = RUNS.mapBy(r =>
      if (seenFinal.get(r) == "") world.get(r).final else seenFinal.get(r)),
  }

  // ---- steps with their nondeterministic choices (the conformance driver uses these names)
  action wfStartStep = nondet r = RUNS.oneOf() all { wfStart(r), lastAction' = "wfStart" }
  action signalStopStep = nondet r = RUNS.oneOf() all { signalStop(r), lastAction' = "signalStop" }
  action issueOkStep = nondet r = RUNS.oneOf() all { issueOk(r), lastAction' = "issueOk" }
  action issueFailsStep = nondet r = RUNS.oneOf() nondet m = Set(true, false).oneOf()
    all { issueFails(r, m), lastAction' = "issueFails" }
  action execStartStep = nondet r = RUNS.oneOf() all { execStart(r), lastAction' = "execStart" }
  action runnerWriteStep = nondet r = RUNS.oneOf() all { runnerWrite(r), lastAction' = "runnerWrite" }
  action runnerEndStep = nondet r = RUNS.oneOf() nondet how = Set("done", "error").oneOf()
    all { runnerEnd(r, how), lastAction' = "runnerEnd" }
  action forwardStep = nondet r = RUNS.oneOf() all { forward(r), lastAction' = "forward" }
  action attemptEndsStep = nondet r = RUNS.oneOf() all { attemptEnds(r), lastAction' = "attemptEnds" }
  action sandboxErrorStep = nondet r = RUNS.oneOf() all { sandboxError(r), lastAction' = "sandboxError" }
  action workerLossStep = nondet r = RUNS.oneOf() all { workerLoss(r), lastAction' = "workerLoss" }
  action timeBoundStep = nondet r = RUNS.oneOf() all { timeBound(r), lastAction' = "timeBound" }
  action stopSeenStep = nondet r = RUNS.oneOf() all { stopSeen(r), lastAction' = "stopSeen" }
  action cancelAckStep = nondet r = RUNS.oneOf() all { cancelAck(r), lastAction' = "cancelAck" }
  action deleteOkStep = nondet r = RUNS.oneOf() all { deleteOk(r), lastAction' = "deleteOk" }
  action deleteFailsStep = nondet r = RUNS.oneOf() nondet d = Set(true, false).oneOf()
    all { deleteFails(r, d), lastAction' = "deleteFails" }
  action revokeOkStep = nondet r = RUNS.oneOf() all { revokeOk(r), lastAction' = "revokeOk" }
  action revokeFailsStep = nondet r = RUNS.oneOf() nondet d = Set(true, false).oneOf()
    all { revokeFails(r, d), lastAction' = "revokeFails" }
  action reportOkStep = nondet r = RUNS.oneOf() all { reportOk(r), lastAction' = "reportOk" }
  action reportLostStep = nondet r = RUNS.oneOf() all { reportLost(r), lastAction' = "reportLost" }
  action reportRejectedStep = nondet r = RUNS.oneOf() all { reportRejected(r), lastAction' = "reportRejected" }
  action userStopStoredStep = nondet r = RUNS.oneOf() all { userStopStored(r), lastAction' = "userStopStored" }
  action podDeadlineStep = nondet r = RUNS.oneOf() all { podDeadline(r), lastAction' = "podDeadline" }
  action tokenExpiresStep = nondet r = RUNS.oneOf() all { tokenExpires(r), lastAction' = "tokenExpires" }

  // Ghosts unchanged (the protocol model checks no property that reads them).
  action keepGhosts = all {
    lastAction' = lastAction, storedAtReport' = storedAtReport, seenFinal' = seenFinal,
  }

  // No change (the protocol model uses it in steps of other components).
  action stutter = all {
    wf' = wf, world' = world, lastAction' = lastAction, storedAtReport' = storedAtReport,
    seenFinal' = seenFinal,
  }

  action init = all {
    wf' = RUNS.mapBy(_ => NO_WF),
    world' = RUNS.mapBy(_ => NO_WORLD),
    lastAction' = "init",
    storedAtReport' = RUNS.mapBy(_ => -1),
    seenFinal' = RUNS.mapBy(_ => ""),
  }

  action step = all {
    any {
      wfStartStep, signalStopStep, issueOkStep, issueFailsStep, execStartStep, runnerWriteStep,
      runnerEndStep, forwardStep, attemptEndsStep, sandboxErrorStep, workerLossStep, timeBoundStep,
      stopSeenStep, cancelAckStep, deleteOkStep, deleteFailsStep, revokeOkStep, revokeFailsStep,
      reportOkStep, reportLostStep, reportRejectedStep, userStopStoredStep, podDeadlineStep,
      tokenExpiresStep,
    },
    ghost,
  }

  // ---- properties (tools/verification/properties.yaml)
  // P-WF-01, bounded-response form (research.md R2): when the workflow is done, the pod is
  // deleted (or never created) and the token revoked, unless the activity gave up after its
  // attempts (then the backstop ends them: see P_WF_01_LIVE in the protocol model). Without the
  // delete-sandbox-pod patch: no pod clause.
  // Source: specs/001-tracer-bullet/spec.md (FR-010, FR-011, FR-012)
  val P_WF_01 = RUNS.forall(r => wf.get(r).pc == "done" implies and {
    not(DELETE_POD_PATCH) or wf.get(r).deleteGaveUp or world.get(r).pod != "running",
    wf.get(r).revokeGaveUp or world.get(r).tokens == 0,
  })

  // P-WF-02: no chunk reaches control-api after reportState: no attempt runs once the workflow is
  // past executeInSandbox, and the stored chunks do not change after reportState started.
  // Source: specs/001-tracer-bullet/spec.md (FR-005)
  val P_WF_02 = RUNS.forall(r => and {
    AFTER_EXECUTE.contains(wf.get(r).pc) implies not(wf.get(r).live),
    storedAtReport.get(r) >= 0 implies world.get(r).stored == storedAtReport.get(r),
  })

  // P-WF-03: a replayed step changes nothing: a re-issue leaves one active token, a retry
  // reattaches to the one pod, a replayed chunk keeps last_seq, a replayed report keeps the
  // stored final state, a replayed delete or revoke is a no-op.
  // Source: .specify/memory/constitution.md (Principle II); specs/001-tracer-bullet/spec.md (FR-010)
  val P_WF_03 = RUNS.forall(r => and {
    world.get(r).tokens <= 1,
    world.get(r).podCreates <= 1,
    world.get(r).stored <= world.get(r).produced,
    seenFinal.get(r) != "" implies world.get(r).final == seenFinal.get(r),
  })

  val inv = and { P_WF_01, P_WF_02, P_WF_03 }
}
