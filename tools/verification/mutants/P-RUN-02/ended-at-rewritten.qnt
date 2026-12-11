// Seeded defect of P-RUN-02 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-RUN-02
// check: quint-safety-run-store
// model: services/control-api/verification/run_store.qnt
// overrides: setFinal
// step: step
// Defect: set_final_state.sql keeps a final state (CASE on state) but writes ended_at = now() on every
// call, also on a run that ended before.
module ended_at_rewritten {
  const RUNS: Set[str]
  const OWNERS: Set[str]
  const RUN_LIMIT: int
  const MAX_SEQ: int
  import run_store(RUNS = RUNS, OWNERS = OWNERS, RUN_LIMIT = RUN_LIMIT, MAX_SEQ = MAX_SEQ) as S from "../../../../services/control-api/verification/run_store"

  // setFinal: the state changes only if running, but ended_at is written on each call.
  action mutant(r: str, st: str, w: bool): bool = {
    val rn = S::runs.get(r)
    all {
      rn.state != S::NONE,
      S::runs' = S::runs.set(r, rn.with("state", if (rn.state == "running") st else rn.state)
                                  .with("endedWrites", rn.endedWrites + 1)
                                  .with("reason", if (rn.state == "running") st == "failed" and w else rn.reason)),
      S::chunks' = S::chunks, S::startTx' = S::startTx, S::lockHolder' = S::lockHolder,
      S::stopPending' = S::stopPending, S::scanPending' = S::scanPending,
    }
  }

  action init = S::init
  action step = all {
    any {
      S::startLockStep,
      S::startCountStep,
      S::startInsertStep,
      S::appendChunkStep,
      nondet r = RUNS.oneOf() nondet st = S::FINAL.oneOf() nondet w = Set(true, false).oneOf() all { mutant(r, st, w), S::track("setFinal", r) },
      S::stopReadStep,
      S::stopWriteStep,
      S::reconcileScanStep,
      S::reconcileEndStep,
    },
    S::ghost,
  }
  val P_RUN_02 = S::P_RUN_02
}
