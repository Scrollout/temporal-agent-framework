// Seeded defect of P-REC-01 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-REC-01
// check: quint-liveness-run-lifecycle
// model: tools/verification/protocol/run_lifecycle.qnt
// overrides: reconcile
// step: step
// Defect: the reconciler leaves a run alone when its workflow exists, also if the workflow is closed (no
// describe, T183): a run whose reportState ended non-retryable stays running for good.
module closed_workflow_not_ended {
  const RUNS: Set[str]
  const RUN_LIMIT: int
  const MAX_ATTEMPTS: int
  const MAX_RESTARTS: int
  const MAX_SEQ: int
  import run_lifecycle(RUNS = RUNS, RUN_LIMIT = RUN_LIMIT, MAX_ATTEMPTS = MAX_ATTEMPTS,
                       MAX_RESTARTS = MAX_RESTARTS, MAX_SEQ = MAX_SEQ) as P from "../../protocol/run_lifecycle"

  // reconcile that does nothing for a run with a workflow.
  action mutant(r: str, how: str): bool =
    if (P::staleRunning(r) and P::wfPc(r) != "none")
      all {
        P::keepComponents,
        P::execs' = P::execs, P::api' = P::api, P::restarts' = P::restarts,
        P::event' = { name: "reconcile", detail: how },
      }
    else P::reconcile(r, how)

  action init = P::init
  action systemStep = any {
    P::apiCountStep,
    P::apiInsertStep,
    P::apiStartWorkflowStep,
    P::apiStopWriteStep,
    nondet r = RUNS.oneOf() nondet how = Set("started", "rejected", "unknown").oneOf() mutant(r, how),
    P::wfIssueOkStep,
    P::wfIssueFailsStep,
    P::wfRevokeOkStep,
    P::wfRevokeFailsStep,
    P::wfForwardStep,
    P::wfReportOkStep,
    P::wfReportLostStep,
    P::wfTokenExpiresStep,
    P::wfLocalStep,
  }
  // The environment of quint-liveness-run-lifecycle (stepNoProxy of the model, T109): no proxy requests.
  action step = any { systemStep, P::apiLockStep, P::apiStopReadStep, P::workerRestart }
  temporal P_REC_01_LIVE = weakFair(systemStep, P::codeVars).implies(P::recProgress)
}
