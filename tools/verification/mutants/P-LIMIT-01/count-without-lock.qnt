// Seeded defect of P-LIMIT-01 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-LIMIT-01
// check: quint-safety-run-limit
// model: services/control-api/verification/run_store.qnt
// overrides: startLock
// step: stepLimit
// Defect: RunStore::start runs count_running.sql without lock_starts.sql. Two starts of one owner
// count the same number, and both insert.
module count_without_lock {
  const RUNS: Set[str]
  const OWNERS: Set[str]
  const RUN_LIMIT: int
  const MAX_SEQ: int
  import run_store(RUNS = RUNS, OWNERS = OWNERS, RUN_LIMIT = RUN_LIMIT, MAX_SEQ = MAX_SEQ) as S from "../../../../services/control-api/verification/run_store"

  // startLock that takes no advisory lock.
  action mutant(r: str, o: str): bool = all {
    S::runs.get(r).state == S::NONE,
    S::startTx.get(r).phase == "idle",
    S::lockHolder' = S::lockHolder,
    S::startTx' = S::startTx.set(r, { phase: "locked", owner: o, count: 0 }),
    S::runs' = S::runs, S::chunks' = S::chunks,
    S::stopPending' = S::stopPending, S::scanPending' = S::scanPending,
  }

  action init = S::init
  action stepLimit = all {
    any {
      nondet r = RUNS.oneOf() nondet o = OWNERS.oneOf() all { mutant(r, o), S::track("startLock", r) },
      S::startCountStep,
      S::startInsertStep,
      nondet r = RUNS.oneOf() all { S::setFinal(r, "completed", false), S::track("setFinal", r) },
    },
    S::ghost,
  }
  val P_LIMIT_01 = S::P_LIMIT_01
}
