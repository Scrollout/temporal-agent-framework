// Seeded defect of P-CHUNK-02 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-CHUNK-02
// check: quint-safety-run-store
// model: services/control-api/verification/run_store.qnt
// overrides: appendChunk
// step: step
// Defect: append.sql sets last_seq = max(inserted.seq) without greatest(runs.last_seq, ...): an older seq
// that arrives after a newer one moves last_seq down.
module last_seq_not_greatest {
  const RUNS: Set[str]
  const OWNERS: Set[str]
  const RUN_LIMIT: int
  const MAX_SEQ: int
  import run_store(RUNS = RUNS, OWNERS = OWNERS, RUN_LIMIT = RUN_LIMIT, MAX_SEQ = MAX_SEQ) as S from "../../../../services/control-api/verification/run_store"

  // appendChunk that overwrites last_seq with the inserted seq.
  action mutant(r: str, s: int, t: str): bool = {
    val rn = S::runs.get(r)
    val stored = S::chunks.get(r)
    val insert = rn.state == "running" and not(stored.keys().contains(s))
    all {
      S::chunks' = if (insert) S::chunks.set(r, stored.put(s, t)) else S::chunks,
      S::runs' = if (insert) S::runs.set(r, rn.with("lastSeq", s)) else S::runs,
      S::startTx' = S::startTx, S::lockHolder' = S::lockHolder,
      S::stopPending' = S::stopPending, S::scanPending' = S::scanPending,
    }
  }

  action init = S::init
  action step = all {
    any {
      S::startLockStep,
      S::startCountStep,
      S::startInsertStep,
      nondet r = RUNS.oneOf() nondet s = 1.to(MAX_SEQ).oneOf() nondet t = S::TEXTS.oneOf() all { mutant(r, s, t), S::track("appendChunk", r) },
      S::setFinalStep,
      S::stopReadStep,
      S::stopWriteStep,
      S::reconcileScanStep,
      S::reconcileEndStep,
    },
    S::ghost,
  }
  val P_CHUNK_02 = S::P_CHUNK_02
}
