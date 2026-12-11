// -*- mode: Bluespec; -*-
// # Conformance instance of the run tokens and audit model (spec 002, User Story 2, T028)
//
// The conformance test tests/conformance/run_tokens.rs replays traces of this module
// (`quint run --mbt`) against the token and audit SQL on PostgreSQL.
// Constants: those of quint-safety-run-tokens and quint-safety-run-audit at profile pr
// (run_tokens.qnt, "Scaled constants"): 1 run, 3 issues, a request limit of 2, 3 proxy requests.
// The step is `step` of run_tokens.qnt: the token and the audit actions together.
module run_tokens_mbt {
  import run_tokens(RUNS = Set("r1"), MAX_ISSUES = 3, REQUEST_LIMIT = 2, REQUESTS = 3).* from "./run_tokens"
}
