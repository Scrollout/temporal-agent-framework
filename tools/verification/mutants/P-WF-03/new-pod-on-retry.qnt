// Seeded defect of P-WF-03 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-WF-03
// check: quint-safety-run-workflow
// model: services/agent-runtime/verification/run_workflow.qnt
// overrides: execStart
// step: step
// Defect: executeInSandbox creates a new pod on each attempt (no reattach on 409): a retried step
// starts a second sandbox.
module new_pod_on_retry {
  const RUNS: Set[str]
  const MAX_ATTEMPTS: int
  const MAX_WORKER_LOSSES: int
  const MAX_SEQ: int
  const DELETE_POD_PATCH: bool
  const WORKER_LOSS_PATCH: bool
  const TIME_BOUND_PATCH: bool
  import run_workflow(RUNS = RUNS, MAX_ATTEMPTS = MAX_ATTEMPTS, MAX_WORKER_LOSSES = MAX_WORKER_LOSSES, MAX_SEQ = MAX_SEQ, DELETE_POD_PATCH = DELETE_POD_PATCH, WORKER_LOSS_PATCH = WORKER_LOSS_PATCH, TIME_BOUND_PATCH = TIME_BOUND_PATCH) as S from "../../../../services/agent-runtime/verification/run_workflow"

  // execStart that always creates a pod.
  action mutant(r: str): bool = {
    val w = S::wf.get(r)
    val x = S::world.get(r)
    all {
      w.pc == "execute", not(w.live), not(w.stop),
      S::setBoth(r, w.with("live", true), x.with("pod", "running").with("podCreates", x.podCreates + 1)),
    }
  }

  action init = S::init
  action step = all {
    any {
      S::wfStartStep,
      S::signalStopStep,
      S::issueOkStep,
      S::issueFailsStep,
      nondet r = RUNS.oneOf() all { mutant(r), S::lastAction' = "execStart" },
      S::runnerWriteStep,
      S::runnerEndStep,
      S::forwardStep,
      S::attemptEndsStep,
      S::sandboxErrorStep,
      S::workerLossStep,
      S::timeBoundStep,
      S::stopSeenStep,
      S::cancelAckStep,
      S::deleteOkStep,
      S::deleteFailsStep,
      S::revokeOkStep,
      S::revokeFailsStep,
      S::reportOkStep,
      S::reportLostStep,
      S::reportRejectedStep,
      S::userStopStoredStep,
      S::podDeadlineStep,
      S::tokenExpiresStep,
    },
    S::ghost,
  }
  val P_WF_03 = S::P_WF_03
}
