// Seeded defect of P-RUN-01 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-RUN-01
// check: quint-safety-run-store
// model: services/control-api/verification/run_store.qnt
// overrides: stopWrite
// step: step
// Defect: set_final_state.sql without `AND state = 'running'` for a stop. A stop that read the run as
// running overwrites a final state that a report stored in between.
module stop_overwrites_final {
  const RUNS: Set[str]
  const OWNERS: Set[str]
  const RUN_LIMIT: int
  const MAX_SEQ: int
  import run_store(RUNS = RUNS, OWNERS = OWNERS, RUN_LIMIT = RUN_LIMIT, MAX_SEQ = MAX_SEQ) as S from "../../../../services/control-api/verification/run_store"

  // stopWrite with an UPDATE that has no state condition.
  action mutant(r: str): bool = all {
    S::stopPending.contains(r),
    S::runs' = S::runs.set(r, S::runs.get(r).with("state", "stopped")
                                            .with("endedWrites", S::runs.get(r).endedWrites + 1)
                                            .with("reason", false)),
    S::stopPending' = S::stopPending.exclude(Set(r)),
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
      S::stopReadStep,
      nondet r = RUNS.oneOf() all { mutant(r), S::track("stopWrite", r) },
      S::reconcileScanStep,
      S::reconcileEndStep,
    },
    S::ghost,
  }
  val P_RUN_01 = S::P_RUN_01
}
