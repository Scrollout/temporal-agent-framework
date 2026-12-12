// Seeded defect of P-REC-01 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-REC-01
// check: quint-safety-run-lifecycle
// model: tools/verification/protocol/run_lifecycle.qnt
// overrides: reconcile
// step: step
// Defect: control-api starts `run-<runId>` with WorkflowIdReusePolicy::AllowDuplicate (no RejectDuplicate):
// the reconciler starts a second execution of a run whose workflow already exists.
module start_twice {
  const RUNS: Set[str]
  const RUN_LIMIT: int
  const MAX_ATTEMPTS: int
  const MAX_RESTARTS: int
  const MAX_SEQ: int
  import run_lifecycle(RUNS = RUNS, RUN_LIMIT = RUN_LIMIT, MAX_ATTEMPTS = MAX_ATTEMPTS,
                       MAX_RESTARTS = MAX_RESTARTS, MAX_SEQ = MAX_SEQ) as P from "../../protocol/run_lifecycle"

  // reconcile that starts a new execution also when the run has a workflow.
  action mutant(r: str, how: str): bool =
    if (P::staleRunning(r) and P::wfPc(r) != "none" and how == "started")
      all {
        P::keepComponents,
        P::execs' = P::execs.set(r, P::execs.get(r) + 1),
        P::api' = P::api, P::restarts' = P::restarts,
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
  action step = any { systemStep, P::apiLockStep, P::apiStopReadStep, P::workerRestart, P::sandboxRequestStep }
  val P_REC_01 = P::P_REC_01
}
