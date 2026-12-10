# Quickstart: Tracer Bullet Validation

**Feature**: [spec.md](spec.md) | **Contracts**: [contracts/](contracts/)

This guide proves the feature end to end. Commands are added by the implementation tasks;
names below match the contracts.

## Prerequisites

- dev: kubectl access to `k3s-apps`; ArgoCD on `k3s-apps` syncs dev (`deploy/environments/dev/README.md`, ADR-0019); Rust toolchain, Node 24.
- test: kubectl access to `k3s-ci`; ArgoCD on `k3s-apps` registered for `k3s-ci`; `gh`, `jq`, `python3` for `tools/promote.sh`.
- test, once per cluster: the Secrets `ghcr-pull`, ingest key, and broker credential on `k3s-ci`, never in git.
  Steps and the test edges: `deploy/environments/test/README.md`, section "Services".
- dev, once per cluster: the same three Secrets on `k3s-apps`, plus the database Secrets (`deploy/environments/dev/README.md`, "One-time setup").
- test and prod are undeployed since 2026-12-10; redeploy steps: their READMEs. Until then, SC-007 runs in dev only.
- A credential for the environment, stored as a Kubernetes Secret for the broker only.

## 1. Start the stack (dev)

1. Apply the dev ArgoCD Applications once (`deploy/environments/dev/README.md`, "One-time setup").
   ArgoCD installs the platform on `k3s-apps`: Temporal v1.32.3 and PostgreSQL 16.6.
2. Check Kata: run the Kata test pod (research R6).
3. Run `tools/promote.sh dev <ci-run-id>` with the CI run of test → dev and test pin the same digests (SC-007).
   Commit and push: ArgoCD syncs `deploy/environments/dev/agents` and the dev overlays. Steps: `deploy/environments/dev/README.md`, "Deploy".
4. Set up the CLI (scenarios 5–7): build it with `cargo build --manifest-path apps/cli/Cargo.toml`
   (binary: `apps/cli/target/debug/cli`).
   Port-forward `svc/control-api` to a local port, e.g. `kubectl -n agents port-forward svc/control-api 8080:8080`.
   Set `CONTROL_API_URL=http://127.0.0.1:8080`, or pass `--api-url http://127.0.0.1:8080` on each command.
   The CLI has no default host: without a base URL it exits 1.

## 2. Scenarios

| # | Do | Expect | Spec |
| --- | --- | --- | --- |
| 1 | In the UI, enter a prompt and start | State `running`; text appears in parts; then `completed` | US1 |
| 2 | Start with an empty prompt | Rejected with a message | US1-3, FR-002 |
| 3 | Start a long answer, press Stop | No new text; text so far stays; state `stopped` | US2 |
| 4 | Stop a completed run | State stays `completed`; message says it ended | US2-2 |
| 5 | `cli run "<prompt>" --output json` | JSON lines; exit 0 | US3, FR-009 |
| 6 | Start in the UI, follow it with `cli follow <id>`; start in the CLI, open it from the UI list | Same output and state in both directions | US3-2 (UI → CLI), FR-007a (CLI → UI) |
| 7 | Start in the CLI, stop in the UI | Both show `stopped`; CLI exits 2 | US3-3 |
| 8 | Restart the agent-runtime worker during a run | Run reaches a final state; no lost or repeated text | US4, FR-010 |
| 9 | Reload the UI during a run | Text so far and live text continue | US4-2 |
| 10 | Start runs up to the configured maximum, then one more | Last start rejected with a reason | FR-007b |
| 11 | Run the credential probe test | Sandbox cannot read the credential; 0 hits in output, logs, traces, history | FR-012, FR-013 |
| 12 | Revoke the credential, start a run | State `failed`; reason tells the user to renew it | Edge cases |

## 3. Automated checks

- `cargo test` and `vitest` in each component.
- `tools/e2e/` runs scenarios against the mock model server:
  - US1 (`us1_start_stream.sh`) runs scenarios 2 and 10–12.
    It keeps the HTTP API on purpose: it checks the status codes and bodies of the contract.
  - US2 (`us2_stop.sh`) runs scenario 4 and stops a streaming run with the CLI.
    curl checks only the HTTP details.
  - US3 (`us3_cli.sh`) runs scenario 5 and the other CLI commands.
    It also repeats the US1 and US2 paths from the CLI only.
  - US4 adds scenario 8 (`tools/e2e/us4_durability.sh`, T080).
- Playwright browser tests in `apps/ui/tests/e2e/` run scenarios 1, 3, 6, 7, and 9 against the
  mock model server; scenarios 6 and 7 also drive the CLI.
- `tools/evals/` measures the budgets (research R13).

## 4. test environment

Follow `deploy/environments/test/README.md`, section "Services". The flow:

1. Push to `001-tracer-bullet` or `main` → CI builds each image once and publishes the artifact `image-digests`.
2. Run `tools/promote.sh test <ci-run-id>` → it writes the digests into the test overlays.
3. Commit and push the changed overlays. The commit is the record.
4. ArgoCD syncs the Applications in `deploy/environments/test/argocd-services.yaml` to `k3s-ci`.
   Apply them once with `deploy/environments/test/apply-application.sh`.
5. Run the same scenarios against `k3s-ci`, e.g. `tools/e2e/us1_start_stream.sh --context k3s-ci`.
   Results: the test README.

The same image digests go to dev (`tools/promote.sh dev <ci-run-id>`) and later to prod (SC-007).
`tools/promote.sh` accepts `dev` and `test` today.
