// -*- mode: Bluespec; -*-
// # Conformance instance of the run store model (spec 002, User Story 2, T027)
//
// The conformance test tests/conformance/run_store.rs replays traces of this module
// (`quint run --mbt`) against internal/store on PostgreSQL.
// Constants: 3 runs of one owner and a run limit of 2, so traces reach the limit, a refused start,
// and a freed slot. MAX_SEQ 2 as in quint-safety-run-store (run_store.qnt, "Scaled constants").
// The step is `step` of run_store.qnt: each action of the model, with its nondeterministic choices.
module run_store_mbt {
  import run_store(RUNS = Set("r1", "r2", "r3"), OWNERS = Set("o1"), RUN_LIMIT = 2, MAX_SEQ = 2).* from "./run_store"
}
