# AGENTS.md

Guidance for AI coding agents (Claude Code, Codex, Cursor, etc.) working in this repository.

## Project overview

Temporal Agent Framework: a framework that runs Claude agents as durable Temporal workflows.

- A user starts a run from the web UI or the CLI. The answer streams back live.
- Each run executes in its own Kata microVM pod. The sandbox never holds the model credential.
- A credential broker holds the credential and gives each run a short-lived run token.
- Runs survive a worker restart. Users can list, follow, and stop runs.
- Environments: dev, test, prod (k3s). Only dev is deployed (k3s-apps). Design: `knowledge/architecture/` (arc42).

## Setup

- Install [Task](https://taskfile.dev) at the version pinned in `.github/workflows/ci.yml` (`TASK_VERSION`).
- If `cargo` is not found: `export PATH=$HOME/.cargo/bin:$PATH`.
- Install `protoc` (`protobuf-compiler`, `libprotobuf-dev`). The Temporal SDK build needs it.
- Install Node 24. Each Rust project pins its toolchain in `rust-toolchain.toml`.
- Install Python 3 and `tools/knowledge-requirements.txt` for `task knowledge`.
- Install [OSV-Scanner](https://github.com/google/osv-scanner) at the version pinned in `.github/workflows/ci.yml` (`OSV_SCANNER_VERSION`) for `task vulns`.
- Install [gitleaks](https://github.com/gitleaks/gitleaks) at the version pinned in `.github/workflows/ci.yml` (`GITLEAKS_VERSION`) for `task secrets`.
- Install kubeconform, kube-linter, hadolint, zizmor, and Semgrep at the versions pinned in `.github/workflows/ci.yml` for the static analysis tasks.
- Install cargo-llvm-cov at the version pinned in `.github/workflows/ci.yml` (`CARGO_LLVM_COV_VERSION`) for the coverage tasks.
- Install actionlint, Squawk, typos, cargo-shear, and Trivy at the versions pinned in `.github/workflows/ci.yml` for the static analysis tasks.
- Install cargo-deny at the version pinned in `.github/workflows/ci.yml` (`CARGO_DENY_VERSION`) for `task deps-policy`.
- Install cargo-fuzz (`CARGO_FUZZ_VERSION` in `.github/workflows/fuzz.yml`) for the fuzz tasks. The tasks install the pinned nightly.
- Install Schemathesis at the version pinned in `.github/workflows/ci.yml` (`SCHEMATHESIS_VERSION`) for `task control-api:api-fuzz`.
- Run `task verify:setup` for the verify tools (Quint, Apalache, JDK, Kani, cargo-mutants, Temporal CLI, Python tools).
  It also pulls the PostgreSQL image of the conformance tests (`POSTGRES_DIGEST`; needs Docker).
  It reads the pins from `.github/workflows/ci.yml` (e.g. `TEMPORAL_CLI_VERSION`, `POSTGRES_DIGEST`) and installs into a cache outside the checkout.
- Dev cluster: k3s-apps (kube context `k3s-apps`), synced by ArgoCD. Setup and Secrets: `deploy/environments/dev/README.md`.

## Build, test, and run

Run `task --list` from the repo root. It lists every task with a description, e.g. `task control-api:test`, `task ui:lint`.

- Each component has its own `Taskfile.yml`. In a component directory, `task <name>` works too.
- `task <component>:ci` runs exactly what CI runs for that component. CI calls the same tasks.
- Coverage: `task <rust-component>:coverage` (cargo-llvm-cov) and `npm test` (vitest) fail below a line minimum. `task <component>:ci` runs them.
  Branches: vitest branches; Rust region coverage (`--fail-under-regions`). Both have a minimum too.
  Ratchet: CI fails if lines or branches drop over 1 point below `tools/coverage-baseline.json`.
  If coverage rose: record it with `task <rust-component>:coverage-report COVERAGE_UPDATE=1`, or `tools/coverage-summary.py vitest <component> --baseline tools/coverage-baseline.json --update`, then commit.
  Reports: the CI run page shows the totals; artifacts `coverage-<component>` hold the HTML. Local HTML: `task <rust-component>:coverage-report` → `target/llvm-cov/html/`; vitest → `coverage/index.html`.
- To change a build, lint, or test command: edit the Taskfile, not `ci.yml` or this file.
- `task checks` runs the repository checks: contracts, knowledge, no SQL in Rust code, config rollout, network API address, promote gating, CI change detection, shellcheck, known vulnerabilities (`task vulns`), committed secrets (`task secrets`).
  Formal checks run apart, not in `task checks`: `task verify` (local level, about 25 min; tools from `task verify:setup`).
  Static analysis: Kubernetes manifests (`task k8s-manifests`), Containerfiles (`task containerfiles`), workflows (`task workflows`), Semgrep (`task sast`), Rust dependency policy (`task deps-policy`), unused Rust dependencies (`task unused-deps`), migrations (`task migrations-lint`), spelling (`task spelling`).
  Container images: `task image-scan IMAGE=<ref>` (Trivy); CI scans each built image and blocks its digest on a fixable HIGH or CRITICAL finding.
  TypeScript: `npm run lint` includes knip (unused files, exports and dependencies; config `knip.jsonc` where needed).
- End-to-end tests run against a cluster, e.g. `tools/e2e/us1_start_stream.sh --context <ctx>`. Records: `deploy/environments/dev/README.md`.
- Formal verification: `task --list | grep verify:` lists the commands. Levels table: `tools/verification/README.md` (Verification levels).
  Levels: `task verify` (local), `task verify:ci` (pull request), `task verify:full` (weekly).
  Parts: `verify:coverage`, `verify:model`, `verify:kani`, `verify:exhaustive`, `verify:conformance`, `verify:mutants`.
  Environments: `task verify:probe` (dev, test, prod) and `task verify:runtime` (dev, test; refuses prod).
  Memory budget: a check above its budget (`pr` 4 GiB, `full` 6 GiB) stops with exit 2.
- Fuzzing: `task telemetry:fuzz` and `task cli:fuzz` (cargo-fuzz, nightly; `FUZZ_SECONDS`). CI: `.github/workflows/fuzz.yml`, weekly.
- API contract fuzzing: `task control-api:api-fuzz` (Schemathesis; accepted gaps in `services/control-api/api/v1/schemathesis.toml`).
- UI browser tests: Playwright in `apps/ui/tests/e2e/`. Environment variables: `deploy/environments/dev/README.md`.
- Telemetry check: `tools/e2e/telemetry_check.sh --context <ctx>` (run ID in traces and logs, no secrets).
- Budgets: `task evals:measure -- --context <ctx> --environment <env>`, then `task evals:check -- --environment <env>`.
  `prod` is refused. Rubric: `tools/evals/RUBRIC.md`. Steps: `tools/evals/README.md`.
- Budget gate: `task evals:gate` in `.github/workflows/evals-test.yml` measures test after each promotion.
  `task evals:check` alone only checks the committed results (`task evals:ci`).
- CI runs: a new push or pull request run cancels the older run of the same ref, on `main` too.
  A cancelled run publishes no `image-digests`: promote the newest passed run.
  If a push changes only overlay image pins (a promotion commit): CI skips the build, test, and image jobs.
  Any other overlay change runs the component tests, which check every overlay. The cheap checks always run. Rules: `tools/checks/ci-changes.sh`.
  If the run of the base commit did not pass, e.g. it was cancelled: CI builds and publishes `image-digests` again.
- Deploy to test: CI publishes the artifact `image-digests`. Run `tools/promote.sh test <ci-run-id>`, then commit and push.
  ArgoCD syncs the Applications in `deploy/environments/test/argocd-services.yaml`. Steps and records: `deploy/environments/test/README.md`.
- Deploy to dev: run `tools/promote.sh dev <ci-run-id>` with the same CI run, then commit and push.
  ArgoCD on k3s-apps syncs the Applications in `deploy/environments/dev/argocd-services.yaml`. Steps: `deploy/environments/dev/README.md`.
- test and prod are undeployed since 2026-12-10. Redeploy steps: the note at the top of their READMEs.
- Deploy to prod: wait for a passed `evals-test` gate on the test digests. Run `tools/promote.sh prod`, then commit and push.
  It copies the test digests only; it refuses without a passed gate. Steps: `deploy/environments/prod/README.md`.

## Project structure

- `services/control-api/`: Rust. Public API (`api/v1/main.tsp` → OpenAPI), run store, SSE output, ingest API.
- `services/agent-runtime/`: Rust. Temporal worker of `RunWorkflow`, sandbox pod adapter.
- `services/agent-runtime/runner/`: TypeScript. Sandbox runner that calls the model.
- `services/credential-broker/`: Rust. Run tokens, model proxy, credential audit.
- `libs/telemetry/`: Rust. Tracing, OpenTelemetry, redaction. Services use it by version tag.
- `apps/ui/`: TypeScript and Vite. Web UI with a generated API client.
- `apps/cli/`: Rust. CLI with a generated API client.
- `deploy/environments/`: platform per environment (dev, test, prod), network policies, ArgoCD applications.
- Each service: `service.yaml` (owner, budgets), `migrations/`, `queries/` (one `.sql` file per query), `deploy/{base,overlays}/`.
- `tools/e2e/`: end-to-end scripts per user story, mock model server.
- `tools/promote.sh`: writes image digests into the overlays of an environment (dev, test: one CI run; prod: the test digests).
- `tools/checks/`: CI checks, e.g. no SQL text in Rust code.
- `tools/verification/`: formal verification (spec 002): Quint models, Kani proofs, conformance, runtime probes.
- `tools/evals/`: budget measurements (idle CPU and memory, memory per run, time to first output, stop latency).
- `specs/`: feature specs, plans, contracts, tasks (Spec Kit).
- `knowledge/`: OKF bundle: arc42 architecture and decisions.
- `docs/knowledge-graph.md`: generated Mermaid graph of `knowledge/` that GitHub renders. Regenerate: `task knowledge-graph`.
- No root Cargo workspace: each Rust component is its own Cargo project.

## Conventions

- Follow the existing code style and patterns in the codebase.
- Keep changes focused; avoid unrelated refactors.
- Add or update tests alongside code changes.
- Never commit secrets (`.env`, credentials, keys).

## Voice and style

Scope: chat replies, specs, plans, docs, commit messages, PR descriptions.

- Start each chat reply with "**TL;DR**:" and one line with the result or answer. Details follow.
- Write ASD-STE100 Simplified Technical English: active voice, one instruction per sentence, max 20 words per instruction, max 25 per description. One idea per line.
- Use the imperative: "Run the script", not "You should run the script".
- Write conditions as "If X: do Y".
- Give examples inline with "e.g." and arrows (→).
- Use bold only for key points and lead-ins.
- No hedging or filler: "perhaps", "might want to", "basically", "just".
- No first-person narration: "Branch created", not "I created the branch".
- Use RFC 2119 keywords (MUST, SHOULD, MAY) only in the constitution and specs, as defined there; never in chat.

Example: "I think it might be a good idea to maybe split this requirement." → "If a requirement has two triggers: split it."

## Spec-driven development (GitHub Spec Kit)

This project uses [Spec Kit](https://github.com/github/spec-kit) with the `git` extension (feature branches per spec).

- Project principles: `.specify/memory/constitution.md` — follow them.
- Workflow: `/speckit-constitution` → `/speckit-specify` → (`/speckit-clarify`) → `/speckit-plan` → (`/speckit-checklist`) → `/speckit-tasks` → (`/speckit-analyze`) → `/speckit-implement`.
- Git helpers: `/speckit-git-feature`, `/speckit-git-commit`, `/speckit-git-validate`, `/speckit-git-remote`, `/speckit-git-initialize`.
- Feature specs, plans and tasks live under `specs/<feature>/`.

## Knowledge base (Open Knowledge Format, OKF v0.3)

Project knowledge lives in the OKF bundle `knowledge/`. Its scope: the `description` in `knowledge/index.md`.

- If you write, update, migrate, or verify knowledge: use the `okf-generate` skill and follow all its rules.
- If you answer from the bundle: use the `okf-consume` skill.
- Done = `task knowledge` passes. CI runs it; warnings fail.
- Do not edit `.claude/skills/okf-*`. To update them: re-copy from `open-knowledge-format/open-knowledge-format`. Pinned commit: `527e81a`.
- Do not use `GoogleCloudPlatform/open-knowledge-format`; it is deprecated.

## Notes for agents

- This file is the single source of truth for agent instructions. `CLAUDE.md` imports it — edit this file, not `CLAUDE.md`.
