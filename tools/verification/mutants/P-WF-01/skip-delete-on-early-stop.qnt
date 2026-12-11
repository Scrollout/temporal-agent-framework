// Seeded defect of P-WF-01 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-WF-01
// check: quint-safety-run-workflow
// model: services/agent-runtime/verification/run_workflow.qnt
// overrides: stopSeen
// step: step
// Defect: a stop between two executeInSandbox attempts (no live attempt) ends the run without
// deleteSandboxPod: the pod of the first attempt stays.
module skip_delete_on_early_stop {
  const RUNS: Set[str]
  const MAX_ATTEMPTS: int
  const MAX_WORKER_LOSSES: int
  const MAX_SEQ: int
  const DELETE_POD_PATCH: bool
  const WORKER_LOSS_PATCH: bool
  const TIME_BOUND_PATCH: bool
  import run_workflow(RUNS = RUNS, MAX_ATTEMPTS = MAX_ATTEMPTS, MAX_WORKER_LOSSES = MAX_WORKER_LOSSES, MAX_SEQ = MAX_SEQ, DELETE_POD_PATCH = DELETE_POD_PATCH, WORKER_LOSS_PATCH = WORKER_LOSS_PATCH, TIME_BOUND_PATCH = TIME_BOUND_PATCH) as S from "../../../../services/agent-runtime/verification/run_workflow"

  // stopSeen that skips deleteSandboxPod when no attempt runs.
  action mutant(r: str): bool = {
    val w = S::wf.get(r)
    all {
      w.pc == "execute", w.stop,
      S::setWf(r, if (w.live) w.with("pc", "cancelling")
                  else w.with("pc", "revoke").with("outcome", "stopped").with("attempts", 0)),
    }
  }

  action init = S::init
  action step = all {
    any {
      S::wfStartStep,
      S::signalStopStep,
      S::issueOkStep,
      S::issueFailsStep,
      S::execStartStep,
      S::runnerWriteStep,
      S::runnerEndStep,
      S::forwardStep,
      S::attemptEndsStep,
      S::sandboxErrorStep,
      S::workerLossStep,
      S::timeBoundStep,
      nondet r = RUNS.oneOf() all { mutant(r), S::lastAction' = "stopSeen" },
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
  val P_WF_01 = S::P_WF_01
}
