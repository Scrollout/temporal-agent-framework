// -*- mode: Bluespec; -*-
// # Conformance instance of the run workflow model (spec 002, User Story 2, T029)
//
// The conformance test tests/conformance/run_workflow.rs replays traces of this module
// (`quint run --mbt`) against RunWorkflow with scripted fake activities on a local Temporal server.
// Constants: those of quint-safety-run-workflow at profile pr (run_workflow.qnt, "Scaled constants"):
// 1 run, MAX_ATTEMPTS 3, MAX_WORKER_LOSSES 2, MAX_SEQ 2, all patches (current workflow code).
// The step is `step` of run_workflow.qnt.
module run_workflow_mbt {
  import run_workflow(RUNS = Set("r1"), MAX_ATTEMPTS = 3, MAX_WORKER_LOSSES = 2, MAX_SEQ = 2,
                      DELETE_POD_PATCH = true, WORKER_LOSS_PATCH = true, TIME_BOUND_PATCH = true).* from "./run_workflow"
}
