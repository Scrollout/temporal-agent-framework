// Seeded defect of P-CHUNK-02 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-CHUNK-02
// check: quint-safety-run-store
// model: services/control-api/verification/run_store.qnt
// overrides: appendChunk
// step: step
// Defect: append.sql uses ON CONFLICT (run_id, seq) DO UPDATE SET text: a replayed chunk replaces the
// stored text.
module replay_overwrites_text {
  const RUNS: Set[str]
  const OWNERS: Set[str]
  const RUN_LIMIT: int
  const MAX_SEQ: int
  import run_store(RUNS = RUNS, OWNERS = OWNERS, RUN_LIMIT = RUN_LIMIT, MAX_SEQ = MAX_SEQ) as S from "../../../../services/control-api/verification/run_store"

  // appendChunk with an upsert instead of DO NOTHING.
  action mutant(r: str, s: int, t: str): bool = {
    val rn = S::runs.get(r)
    val stored = S::chunks.get(r)
    all {
      rn.state == "running",
      S::chunks' = S::chunks.set(r, stored.put(s, t)),
      S::runs' = S::runs.set(r, rn.with("lastSeq", if (s > rn.lastSeq) s else rn.lastSeq)),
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
