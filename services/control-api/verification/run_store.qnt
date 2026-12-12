// -*- mode: Bluespec; -*-
// # Run store model (control-api)
//
// Scope: the runs and output_chunks tables of control-api and the calls that write them.
// Owner: control-api. Spec: specs/002-formal-verification (User Story 1, T019).
// The model describes these files. A change to one of them needs a change here:
// - queries/runs/lock_starts.sql, count_running.sql, insert.sql (start with the run limit)
// - queries/runs/set_final_state.sql (conditional UPDATE: only a running run ends)
// - queries/chunks/append.sql (row lock, ON CONFLICT DO NOTHING, last_seq = greatest(...))
// - internal/store/mod.rs (one transaction per call), internal/http/stop.rs, internal/http/ingest.rs
// - internal/reconcile.rs (scan of stale running runs, then set_final_state)
// - migrations/0002_runs.sql, 0003_output_chunks.sql
//
// ## Platform assumptions (FR-009)
// - PostgreSQL READ COMMITTED (https://www.postgresql.org/docs/16/transaction-iso.html#XACT-READ-COMMITTED):
//   a statement sees the rows committed before it starts. An UPDATE that waits on a row lock
//   checks its WHERE clause again on the new row version. So set_final_state.sql and append.sql
//   (SELECT ... FOR UPDATE on the run row) are each one atomic step on one run.
// - pg_advisory_xact_lock (https://www.postgresql.org/docs/16/functions-admin.html#FUNCTIONS-ADVISORY-LOCKS)
//   of lock_starts.sql is held until the start transaction ends. It is per owner (the key
//   includes owner_id), so the model has one lock per owner.
// - A transaction commits all its writes at once. start is lock, count, insert and commit; the
//   model splits it into these steps, so other calls interleave between them.
// - The run limit is per owner (spec 001, FR-007b). Until sign-in exists, one owner holds all
//   runs; the model has two owners to show that the lock and the count are per owner.
//
// ## Fairness
// - None. The model has only safety properties. Liveness is in the protocol model
//   (tools/verification/protocol/run_lifecycle.qnt).
//
// ## Scaled constants (FR-009)
// - Chunks per run: MAX_SEQ (2). The rules of append.sql do not depend on the number of chunks:
//   two seqs show a replay, a gap, and an older seq after a newer one.
// - Chunk text: two values. Two texts show a replay with a different text.
// - Batch size: one chunk per call. DISTINCT ON (keep the first text of a seq in one batch) is
//   checked by the conformance test (User Story 2), not here.
// - ended_at: the model counts the writes of ended_at (endedWrites) instead of a timestamp.
//   A second write would set a new now(), so "set once" is "written at most once".
//
// ## Checks and bound profiles (tools/verification/model_check.py, bounds.yaml)
// - quint-safety-run-store: P-RUN-01..03, P-CHUNK-01..02 with one run (RUNS 1, OWNERS 1).
//   Reason: these properties are per run. Each action writes only the row and the chunks of its
//   own run. The only read of other runs is the count of start, and it only decides between
//   insert and 429; a refused run stays "none" and has no further action. So each behaviour of
//   one run in a model with more runs is a behaviour of this one-run model. A product of runs
//   grows as (1,838 states per run)^runs: 3 runs did not end in 5 minutes (measured 2026-12-11).
//   MAX_SEQ: pr 2, full 3.
// - quint-safety-run-limit: P-LIMIT-01 with the profile constants, step `stepLimit`, OWNERS 2.
//   pr: RUNS 3, RUN_LIMIT 2. full: RUNS 6, RUN_LIMIT 4.
//
// ## Properties (tools/verification/properties.yaml)
// - P_RUN_01, P_RUN_02, P_RUN_03, P_LIMIT_01, P_CHUNK_01, P_CHUNK_02 (vals at the end).
module run_store {
  // Run ids. Profile constant `runs`.
  const RUNS: Set[str]
  // Owner ids.
  const OWNERS: Set[str]
  // Maximum of running runs per owner. Profile constant `run_limit`.
  const RUN_LIMIT: int
  // Highest chunk seq. Scaled constant.
  const MAX_SEQ: int

  pure val TEXTS: Set[str] = Set("a", "b")
  pure val FINAL: Set[str] = Set("completed", "stopped", "failed")
  // "none": not stored (not started yet, or the start was refused by the limit).
  pure val NONE: str = "none"

  type Run = {
    state: str,       // none | running | completed | stopped | failed
    owner: str,       // "" while not stored
    endedWrites: int, // writes of ended_at
    reason: bool,     // failure_reason is set
    lastSeq: int,     // runs.last_seq
  }

  // Start transaction of one run id: idle → locked → counted → done.
  type StartTx = { phase: str, owner: str, count: int }

  // Ghost of P_RUN_03: a stop call on a run that was final before the call.
  type StopProbe = { rid: str, before: Run, chunksBefore: int -> str }

  pure val NO_RUN: Run = { state: NONE, owner: "", endedWrites: 0, reason: false, lastSeq: 0 }
  pure val NO_TX: StartTx = { phase: "idle", owner: "", count: 0 }
  pure val NO_PROBE: StopProbe = { rid: "", before: NO_RUN, chunksBefore: Map() }

  // ---- state of the code
  // runs table
  var runs: str -> Run
  // output_chunks table: run → seq → text
  var chunks: str -> (int -> str)
  // open start transaction per run id
  var startTx: str -> StartTx
  // advisory lock per owner: the run id whose start holds it, "" if free
  var lockHolder: str -> str
  // stop handler: read the run as running, `stopped` not yet written (stop.rs steps 1 to 4)
  var stopPending: Set[str]
  // reconciler: listed as stale running, final state not yet written (reconcile.rs)
  var scanPending: Set[str]

  // ---- ghosts (not in the code; for properties and counterexamples)
  // The name of the last action.
  var lastAction: str
  // Per run: the first final state seen before a step, and the chunks at that time.
  var seenFinal: str -> str
  var finalChunks: str -> (int -> str)
  // Per run: each chunk seen before a step (first text per seq), and the highest last_seq seen.
  var seenChunks: str -> (int -> str)
  var seenLastSeq: str -> int
  // Set by a stop call on a final run; NO_PROBE after every other step.
  var stopProbe: StopProbe

  // ---- helpers
  pure def isFinal(s: str): bool = FINAL.contains(s)

  def runningOf(o: str): int =
    RUNS.filter(r => runs.get(r).state == "running" and runs.get(r).owner == o).size()

  pure def maxSeq(m: int -> str): int = m.keys().fold(0, (acc, s) => if (s > acc) s else acc)

  // The conditional UPDATE of set_final_state.sql: only a running run changes.
  // failure_reason is stored only with `failed`.
  def finalWrite(r: str, st: str, withReason: bool): str -> Run =
    val rn = runs.get(r)
    if (rn.state == "running")
      runs.set(r, rn.with("state", st)
                    .with("endedWrites", rn.endedWrites + 1)
                    .with("reason", st == "failed" and withReason))
    else runs

  action keepStart = all { startTx' = startTx, lockHolder' = lockHolder }
  action keepPending = all { stopPending' = stopPending, scanPending' = scanPending }

  // ---- start: store/mod.rs RunStore::start (one transaction)
  // lock_starts.sql: waits while another start of the same owner holds the lock.
  action startLock(r: str, o: str): bool = all {
    runs.get(r).state == NONE,
    startTx.get(r).phase == "idle",
    lockHolder.get(o) == "",
    lockHolder' = lockHolder.set(o, r),
    startTx' = startTx.set(r, { phase: "locked", owner: o, count: 0 }),
    runs' = runs, chunks' = chunks, keepPending,
  }

  // count_running.sql: counts the committed running runs of the owner.
  action startCount(r: str): bool = all {
    startTx.get(r).phase == "locked",
    startTx' = startTx.set(r, startTx.get(r).with("phase", "counted")
                                            .with("count", runningOf(startTx.get(r).owner))),
    lockHolder' = lockHolder,
    runs' = runs, chunks' = chunks, keepPending,
  }

  // insert.sql and commit, or rollback at the limit (429). Both end the lock.
  action startInsert(r: str): bool = {
    val tx = startTx.get(r)
    all {
      tx.phase == "counted",
      runs' = if (tx.count < RUN_LIMIT)
                runs.set(r, NO_RUN.with("state", "running").with("owner", tx.owner))
              else runs,
      startTx' = startTx.set(r, tx.with("phase", "done")),
      lockHolder' = if (lockHolder.get(tx.owner) == r) lockHolder.set(tx.owner, "") else lockHolder,
      chunks' = chunks, keepPending,
    }
  }

  // ---- chunks: append.sql (one statement; the run row lock makes it atomic)
  action appendChunk(r: str, s: int, t: str): bool = {
    val rn = runs.get(r)
    val stored = chunks.get(r)
    val insert = rn.state == "running" and not(stored.keys().contains(s))
    all {
      chunks' = if (insert) chunks.set(r, stored.put(s, t)) else chunks,
      runs' = if (insert) runs.set(r, rn.with("lastSeq", if (s > rn.lastSeq) s else rn.lastSeq))
              else runs,
      keepStart, keepPending,
    }
  }

  // ---- final state: the ingest `state` call (reportState) and the failed start (runs.rs)
  action setFinal(r: str, st: str, withReason: bool): bool = all {
    runs' = finalWrite(r, st, withReason),
    chunks' = chunks, keepStart, keepPending,
  }

  // ---- stop: stop.rs. Step 1 reads the run; a final run returns 200 and changes nothing.
  action stopRead(r: str): bool = all {
    stopPending' = if (runs.get(r).state == "running") stopPending.union(Set(r)) else stopPending,
    scanPending' = scanPending,
    runs' = runs, chunks' = chunks, keepStart,
  }

  // Step 4: set_final_state(stopped). The signal of step 3 is in the protocol model.
  action stopWrite(r: str): bool = all {
    stopPending.contains(r),
    runs' = finalWrite(r, "stopped", false),
    stopPending' = stopPending.exclude(Set(r)),
    scanPending' = scanPending,
    chunks' = chunks, keepStart,
  }

  // ---- reconciler: list_stale_running.sql, then set_final_state (closed workflow or rejected start)
  action reconcileScan(r: str): bool = all {
    runs.get(r).state == "running",
    scanPending' = scanPending.union(Set(r)),
    stopPending' = stopPending,
    runs' = runs, chunks' = chunks, keepStart,
  }

  action reconcileEnd(r: str, st: str): bool = all {
    scanPending.contains(r),
    runs' = finalWrite(r, st, st == "failed"),
    scanPending' = scanPending.exclude(Set(r)),
    stopPending' = stopPending,
    chunks' = chunks, keepStart,
  }

  // ---- ghosts
  // Records the action name. A stop call on a final run sets the probe of P_RUN_03.
  action track(name: str, r: str): bool = all {
    lastAction' = name,
    stopProbe' = if (Set("stopRead", "stopWrite").contains(name) and isFinal(runs.get(r).state))
                   { rid: r, before: runs.get(r), chunksBefore: chunks.get(r) }
                 else NO_PROBE,
  }

  // Updates the seen ghosts from the state before the step. Part of every step.
  action ghost = all {
    seenFinal' = RUNS.mapBy(r =>
      if (seenFinal.get(r) == "" and isFinal(runs.get(r).state)) runs.get(r).state
      else seenFinal.get(r)),
    finalChunks' = RUNS.mapBy(r =>
      if (seenFinal.get(r) == "" and isFinal(runs.get(r).state)) chunks.get(r)
      else finalChunks.get(r)),
    seenChunks' = RUNS.mapBy(r =>
      val seen = seenChunks.get(r)
      chunks.get(r).keys().fold(seen, (acc, s) =>
        if (acc.keys().contains(s)) acc else acc.put(s, chunks.get(r).get(s)))),
    seenLastSeq' = RUNS.mapBy(r =>
      if (runs.get(r).lastSeq > seenLastSeq.get(r)) runs.get(r).lastSeq else seenLastSeq.get(r)),
  }

  // ---- steps with their nondeterministic choices (the conformance driver uses these names)
  action startLockStep = nondet r = RUNS.oneOf() nondet o = OWNERS.oneOf()
    all { startLock(r, o), track("startLock", r) }
  action startCountStep = nondet r = RUNS.oneOf()
    all { startCount(r), track("startCount", r) }
  action startInsertStep = nondet r = RUNS.oneOf()
    all { startInsert(r), track("startInsert", r) }
  action appendChunkStep = nondet r = RUNS.oneOf() nondet s = 1.to(MAX_SEQ).oneOf() nondet t = TEXTS.oneOf()
    all { appendChunk(r, s, t), track("appendChunk", r) }
  action setFinalStep = nondet r = RUNS.oneOf() nondet st = FINAL.oneOf() nondet w = Set(true, false).oneOf()
    all { setFinal(r, st, w), track("setFinal", r) }
  action stopReadStep = nondet r = RUNS.oneOf()
    all { stopRead(r), track("stopRead", r) }
  action stopWriteStep = nondet r = RUNS.oneOf()
    all { stopWrite(r), track("stopWrite", r) }
  action reconcileScanStep = nondet r = RUNS.oneOf()
    all { reconcileScan(r), track("reconcileScan", r) }
  action reconcileEndStep = nondet r = RUNS.oneOf() nondet st = FINAL.oneOf()
    all { reconcileEnd(r, st), track("reconcileEnd", r) }

  // Ghosts unchanged (the protocol model checks no property that reads them).
  action keepGhosts = all {
    lastAction' = lastAction, seenFinal' = seenFinal, finalChunks' = finalChunks,
    seenChunks' = seenChunks, seenLastSeq' = seenLastSeq, stopProbe' = stopProbe,
  }

  // No change (the protocol model uses it in steps of other components).
  action stutter = all {
    runs' = runs, chunks' = chunks, keepStart, keepPending, lastAction' = lastAction,
    seenFinal' = seenFinal, finalChunks' = finalChunks, seenChunks' = seenChunks,
    seenLastSeq' = seenLastSeq, stopProbe' = stopProbe,
  }

  action init = all {
    runs' = RUNS.mapBy(_ => NO_RUN),
    chunks' = RUNS.mapBy(_ => Map()),
    startTx' = RUNS.mapBy(_ => NO_TX),
    lockHolder' = OWNERS.mapBy(_ => ""),
    stopPending' = Set(),
    scanPending' = Set(),
    lastAction' = "init",
    seenFinal' = RUNS.mapBy(_ => ""),
    finalChunks' = RUNS.mapBy(_ => Map()),
    seenChunks' = RUNS.mapBy(_ => Map()),
    seenLastSeq' = RUNS.mapBy(_ => 0),
    stopProbe' = NO_PROBE,
  }

  action step = all {
    any {
      startLockStep, startCountStep, startInsertStep, appendChunkStep, setFinalStep,
      stopReadStep, stopWriteStep, reconcileScanStep, reconcileEndStep,
    },
    ghost,
  }

  // Step of the check of P_LIMIT_01 (more runs, see the header "Checks"). It leaves out the
  // actions that cannot change a state or an owner (chunks) and the callers of finalWrite other
  // than setFinal (stop, reconciler): each one writes the same conditional UPDATE. A final
  // state frees a slot whatever its value, so setFinal writes `completed` only.
  action stepLimit = all {
    any {
      startLockStep, startCountStep, startInsertStep,
      nondet r = RUNS.oneOf() all { setFinal(r, "completed", false), track("setFinal", r) },
    },
    ghost,
  }

  // ---- properties (tools/verification/properties.yaml)
  // P-RUN-01: a final state never changes.
  // Source: specs/001-tracer-bullet/data-model.md#state-transitions
  val P_RUN_01 = RUNS.forall(r =>
    seenFinal.get(r) != "" implies runs.get(r).state == seenFinal.get(r))

  // P-RUN-02: ended_at is set once, on the first move to a final state
  // (migration 0002: CHECK (state = 'running') = (ended_at IS NULL)).
  // Source: specs/001-tracer-bullet/data-model.md#state-transitions
  val P_RUN_02 = RUNS.forall(r => and {
    runs.get(r).endedWrites <= 1,
    isFinal(runs.get(r).state) iff runs.get(r).endedWrites == 1,
  })

  // P-RUN-03: a stop on a final run changes nothing (no run field, no chunk).
  // Source: specs/001-tracer-bullet/spec.md (FR-004, FR-006)
  val P_RUN_03 = stopProbe.rid != "" implies and {
    runs.get(stopProbe.rid) == stopProbe.before,
    chunks.get(stopProbe.rid) == stopProbe.chunksBefore,
  }

  // P-LIMIT-01: the running runs of one owner never exceed the limit.
  // Source: specs/001-tracer-bullet/spec.md (FR-007b)
  val P_LIMIT_01 = OWNERS.forall(o => runningOf(o) <= RUN_LIMIT)

  // P-CHUNK-01: no chunk is stored after its run is final.
  // Source: specs/001-tracer-bullet/spec.md (FR-005)
  val P_CHUNK_01 = RUNS.forall(r =>
    seenFinal.get(r) != "" implies chunks.get(r) == finalChunks.get(r))

  // P-CHUNK-02: seqs per run start at 1, last_seq is the highest stored seq and never goes down,
  // and a stored chunk never changes (a replayed chunk changes nothing). The primary key
  // (run_id, seq) makes seqs unique, so a read in seq order strictly increases.
  // Source: specs/001-tracer-bullet/data-model.md#outputchunk-owner-control-api
  val P_CHUNK_02 = RUNS.forall(r =>
    val stored = chunks.get(r)
    val seen = seenChunks.get(r)
    and {
      stored.keys().forall(s => s >= 1),
      runs.get(r).lastSeq == maxSeq(stored),
      runs.get(r).lastSeq >= seenLastSeq.get(r),
      seen.keys().forall(s => stored.keys().contains(s) and stored.get(s) == seen.get(s)),
    })

  // All properties of this model, for one check run.
  val inv = and { P_RUN_01, P_RUN_02, P_RUN_03, P_LIMIT_01, P_CHUNK_01, P_CHUNK_02 }
}
