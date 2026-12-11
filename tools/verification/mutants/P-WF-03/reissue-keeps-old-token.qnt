// Seeded defect of P-WF-03 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-WF-03
// check: quint-safety-run-workflow
// model: services/agent-runtime/verification/run_workflow.qnt
// overrides: issueOk
// step: step
// Defect: issueRunToken mints a new token without the broker's re-issue revoke: a retry after a lost
// answer leaves two active tokens.
module reissue_keeps_old_token {
  const RUNS: Set[str]
  const MAX_ATTEMPTS: int
  const MAX_WORKER_LOSSES: int
  const MAX_SEQ: int
  const DELETE_POD_PATCH: bool
  const WORKER_LOSS_PATCH: bool
  const TIME_BOUND_PATCH: bool
  import run_workflow(RUNS = RUNS, MAX_ATTEMPTS = MAX_ATTEMPTS, MAX_WORKER_LOSSES = MAX_WORKER_LOSSES, MAX_SEQ = MAX_SEQ, DELETE_POD_PATCH = DELETE_POD_PATCH, WORKER_LOSS_PATCH = WORKER_LOSS_PATCH, TIME_BOUND_PATCH = TIME_BOUND_PATCH) as S from "../../../../services/agent-runtime/verification/run_workflow"

  // issueOk that adds a token.
  action mutant(r: str): bool = {
    val w = S::wf.get(r)
    val x = S::world.get(r)
    all {
      w.pc == "issue",
      S::setBoth(r, if (w.stop) w.with("pc", "revoke").with("outcome", "stopped").with("attempts", 0)
                    else w.with("pc", "execute").with("attempts", 0),
                 x.with("tokens", x.tokens + 1)),
    }
  }

  action init = S::init
  action step = all {
    any {
      S::wfStartStep,
      S::signalStopStep,
      nondet r = RUNS.oneOf() all { mutant(r), S::lastAction' = "issueOk" },
      S::issueFailsStep,
      S::execStartStep,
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
