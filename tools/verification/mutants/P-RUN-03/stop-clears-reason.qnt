// Seeded defect of P-RUN-03 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-RUN-03
// check: quint-safety-run-store
// model: services/control-api/verification/run_store.qnt
// overrides: stopRead
// step: step
// Defect: the stop handler clears failure_reason before it reads the state, also on a final run.
module stop_clears_reason {
  const RUNS: Set[str]
  const OWNERS: Set[str]
  const RUN_LIMIT: int
  const MAX_SEQ: int
  import run_store(RUNS = RUNS, OWNERS = OWNERS, RUN_LIMIT = RUN_LIMIT, MAX_SEQ = MAX_SEQ) as S from "../../../../services/control-api/verification/run_store"

  // stopRead that writes failure_reason = NULL first.
  action mutant(r: str): bool = all {
    S::runs' = S::runs.set(r, S::runs.get(r).with("reason", false)),
    S::stopPending' = if (S::runs.get(r).state == "running") S::stopPending.union(Set(r)) else S::stopPending,
    S::scanPending' = S::scanPending,
    S::chunks' = S::chunks, S::startTx' = S::startTx, S::lockHolder' = S::lockHolder,
  }

  action init = S::init
  action step = all {
    any {
      S::startLockStep,
      S::startCountStep,
      S::startInsertStep,
      S::appendChunkStep,
      S::setFinalStep,
      nondet r = RUNS.oneOf() all { mutant(r), S::track("stopRead", r) },
      S::stopWriteStep,
      S::reconcileScanStep,
      S::reconcileEndStep,
    },
    S::ghost,
  }
  val P_RUN_03 = S::P_RUN_03
}
