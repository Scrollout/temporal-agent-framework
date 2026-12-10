# Research: Tracer Bullet — End-to-End Run

**Feature**: [spec.md](spec.md) | **Plan**: [plan.md](plan.md) | **Date**: 2026-12-08

Versions were checked on 2026-12-08 against crates.io, npm, and GitHub releases.

## R1. Language stack

- **Decision**: Rust for services and the CLI; TypeSpec for the public API contract; TypeScript
  for the agent runner and the UI.
- **Rationale**: the project owner chose this stack. Rust gives the lowest CPU and memory use for
  long-running services (Principle VI). TypeSpec gives one source for the API contract, from which
  OpenAPI and clients are generated (Principle V). The Claude Agent SDK exists for TypeScript and
  Python only, so the code inside the sandbox is TypeScript.
- **Alternatives considered**: Go + TypeScript; TypeScript only; Python + TypeScript.

## R2. Temporal SDK for Rust

- **Decision**: `temporalio-sdk` and `temporalio-client` 1.4.0.
- **Rationale**: the official Temporal Rust SDK (repository `temporalio/sdk-rust`) is at 1.x and
  released 1.4.0 on 2026-12-07. The same Rust core powers the TypeScript, Python, .NET, and Ruby
  SDKs. Server pin: Temporal Server v1.32.3 (ADR-0011).
- **Alternatives considered**: the TypeScript SDK for the worker — rejected, because the owner
  chose Rust for services and Node uses more memory.

## R3. Agent runner inside the sandbox

- **Decision**: a small TypeScript program on Node 24 with two backends behind one process
  contract (env in, JSON lines out). Config `RUNNER_BACKEND` selects the backend; it has no
  default.
  - `messages_api` (test, prod): the Messages API via `@anthropic-ai/sdk` (pinned, `1.18.0`),
    streaming, no tools, SDK retries 0 and the contract retry limit applied by the runner, run
    token only as `x-api-key`.
  - `agent_sdk` (dev): `@anthropic-ai/claude-agent-sdk` (pinned), no tools. It is the only backend
    that works with the dev subscription token (T010 PASS; live check below).
- **Rationale**:
  - The runner must send only model requests with no tools and print only JSON lines (contract §4,
    zero-knowledge probe). The Agent SDK starts Claude Code, which has built-in tools, sends extra
    requests, reads user configuration, and can print non-JSON output; for test and prod the
    Messages API meets the contract with less risk.
  - Live check (2026-12-09, local broker, `claude-haiku-5-5`): with the subscription token, plain
    Messages API calls get `429 rate_limit_error` (also with `anthropic-beta: oauth-2025-04-20`).
    The token is accepted only for Claude Code traffic. The runner MUST NOT imitate Claude Code
    (e.g. its system prompt) to pass this check; dev uses the real Agent SDK instead.
  - Later features that need tools, handoff, and subagents can move test and prod to the Agent
    SDK without changing the broker, the worker, or the UI.
- **Alternatives considered**:
  - Agent SDK in all environments — deferred to the feature that enables tools; it must pass the
    same probe and request checks.
  - Dev API key instead of the subscription token — R4 fallback; not chosen by the owner.
  - Direct Messages API calls from Rust — rejected; the runner stays in TypeScript.
- **Revision**: 2026-12-09, at T035/T095 (was: Agent SDK 0.3.x in all environments).

## R4. Credential delegation (zero knowledge)

- **Decision**: a `credential-broker` service is the only holder of the credential. The sandbox
  gets `ANTHROPIC_BASE_URL` pointing at the broker and a run-scoped token in place of a real key.
  The broker checks the run token, swaps it for the real credential, forwards the request, and
  writes an audit record. The run token expires and is revoked when the run ends.
- **Rationale**: satisfies Principle I and FR-011 to FR-014. A network policy allows sandbox
  egress only to the broker. The credential lives only in a Kubernetes Secret mounted into the
  broker.
- **Credential types**: an API key (test, prod) is sent upstream as `x-api-key`. A subscription
  token (dev) is sent as a bearer token. **Result (T010, 2026-12-08)**: PASS with the Agent SDK
  only; plain Messages API calls with the subscription token are refused (R3 live check).
  - Setup: spike proxy `tools/spikes/token-proxy/`, Agent SDK 0.3.337, model `claude-haiku-5-5`,
    one `query()` call with the dummy run token as `ANTHROPIC_API_KEY`. Reply: `pong`.
  - Broker headers for a subscription token: remove `x-api-key` and `authorization` from the
    sandbox request; add `Authorization: Bearer <token>`; forward the other headers unchanged
    (the SDK sends `anthropic-version` and `anthropic-beta`). Adding `anthropic-beta:
    oauth-2025-04-20` is not needed: the call passed with and without it.
  - Broker headers for an API key: `x-api-key: <key>` (not tested live in T010).
  - Streaming: `POST /v1/messages?beta=true` → 200; the response streams through unchanged.
  - Secrets: the proxy log holds header names only; a search for the token in the log: 0 hits.
  - Owner decision: use the subscription token in dev despite the terms finding below (risk 1).
    Fallback: dev API key.
- **Terms finding (risk 1)**: dev use of a subscription token through a broker is a policy risk.
  - "Developers building products or services ... including those using the Agent SDK, should use API
    key authentication ... Anthropic does not permit third-party developers ... to route requests
    through Free, Pro, Max, or Ultra plan credentials on behalf of their users. ... developers may not
    collect, store, or intermediate Claude.ai credentials or session tokens."
    https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use
  - "Advertised usage limits for Pro, Max, and Ultra plans assume ordinary, individual usage of Claude
    Code and the Agent SDK." Same page, "Acceptable use".
  - "Unless previously approved, Anthropic does not allow third party developers to offer claude.ai
    login or rate limits for their products, including agents built on the Claude Agent SDK."
    https://code.claude.com/docs/en/agent-sdk/overview
  - Reading: one developer using their own token for their own dev runs is the lowest-risk case.
    A broker that stores and forwards the token is "intermediating" a credential. Automated, multi-run
    use may exceed "ordinary, individual usage". Not cleared. Confirm with Anthropic sales before
    relying on it. Fallback: dev uses an API key (ADR-0002 would then need an update).
- **Alternatives considered**: credential injected into the sandbox — violates Principle I.

## R5. Streaming output to clients

- **Decision**: the runner writes JSON-line events to stdout. An activity in `agent-runtime`
  follows the sandbox pod log stream through the Kubernetes API and forwards events in batches to
  the internal ingest endpoint of `control-api`. `control-api` stores chunks in its own database
  and pushes them to clients with Server-Sent Events (SSE).
- **Rationale**: output is stored, so "output so far" survives reconnects and restarts (FR-007).
  The workflow history holds only state changes, not tokens, which keeps history small.
  The activity heartbeats its last forwarded sequence number; after a worker restart, the retried
  activity reattaches to the same pod and continues from that number (FR-010).
- **Live fan-out**: when chunks are stored, control-api sends a PostgreSQL `NOTIFY` on a per-run
  channel. One shared listening connection per control-api process holds the `LISTEN` of each
  watched run and wakes its open SSE streams in process (T180); each stream reads the new chunks
  through its RLS-scoped session. The notification carries no data.
- **Alternatives considered**: per-token signals to the workflow — rejected (history growth);
  WebSockets — rejected (SSE is simpler and one-way is enough).

## R6. Sandbox

- **Decision**: one Kubernetes pod per run with `runtimeClassName` from configuration (default
  `kata-qemu-runtime-rs`), no service account token, read-only root filesystem, non-root user,
  CPU and memory limits from configuration, and a network policy that allows egress only to the
  broker.
- **Rationale**: ADR-0004 (all agent work in microVMs), ADR-0012 (Kata installed and tested on
  both clusters), Principle IV (deny by default). k3s ships a network policy controller.
- **Namespaces and labels (T013)**: `platform` (PostgreSQL, Temporal), `agents` (control-api, agent-runtime,
  credential-broker, ui; label `app.kubernetes.io/name=<service>`, port 8080), `agents-sandbox` (run pods,
  label `sandbox="true"`). Policies: `deploy/environments/base/network/network-policies.yaml`. The sandbox may reach
  only the broker (8080) and CoreDNS.
- **Result (T009, 2026-12-08)**: runs 1-2 FAIL (k3d); run 3 PASS (dedicated WSL2 distro).
  - Run 1, k3d on rootless Docker: FAIL. `/dev/kvm` mount → `permission denied`; without it k3s
    exits with `failed to find cpuset cgroup (v2)`.
  - Run 2, k3d on rootful Docker 29.10.1 (k3d v5.9.0, `rancher/k3s:v1.36.5-k3s1`, kata-deploy 4.4.0):
    FAIL. Node has no `/etc/machine-id` and no systemd (`/run/systemd/private`). With both faked,
    init container `load-kernel-modules` hangs. No runtime class installed. Cause: kata-deploy needs
    a host with systemd. Clusters deleted.
  - Run 3, WSL2 distro `k3s-dev`: **PASS**.
    - Host: WSL 3.0.5.0, kernel 6.18.58.1-microsoft-standard-WSL2, 15 GiB RAM, `/dev/kvm` present.
    - Create: `wsl.exe --install Ubuntu-26.04 --name k3s-dev --location 'D:\WSL\k3s-dev' --no-launch`.
      Disk: `D:\WSL\k3s-dev\ext4.vhdx` (1.4 GB after install, 8.3 GB after kata). The `Ubuntu` distro is untouched.
    - systemd was already enabled in the new distro (`/etc/wsl.conf` `[boot] systemd=true`; PID 1 =
      systemd). Hostname set with `[network] hostname=k3s-dev`, then `wsl.exe --terminate k3s-dev`.
    - k3s `v1.36.5+k3s1` via the official script (read first), `INSTALL_K3S_VERSION=v1.36.5+k3s1`,
      default flags. Node Ready in 20 s. containerd 2.3.4-k3s1.36.
    - kata-deploy 4.4.0 (`--set k8sDistribution=k3s`, helm v4.3.3 on the host, kubeconfig copied
      from `/etc/rancher/k3s/k3s.yaml`). Install done in about 2 min. Runtime class
      `kata-qemu-runtime-rs` present (also `kata-qemu`, `kata-clh`, `kata-dragonball`).
    - Pod `kata-check` (`kata-qemu-runtime-rs`, busybox): Running 9 s after create (incl. image
      pull). `kubectl exec kata-check -- uname -r` → `6.18.62`; WSL kernel `6.18.58.1-microsoft-standard-WSL2`
      (differs: the pod runs in a microVM). Trivial command via `kubectl exec`: 0.16 s. Guest VM: 1 vCPU, ~2 GB RAM.
    - Gotchas: (1) WSL stops an idle distro, which stops k3s. Keep a process running, e.g.
      `wsl.exe -d k3s-dev -u root -- sleep infinity`. A `helm --wait` run while the distro was
      stopped left the release in `pending-install`; fix: `helm uninstall`, delete namespace, reinstall.
      (2) The distro shares the WSL VM memory (15 GiB total with `Ubuntu`); `.wslconfig` not changed.
    - Pod deleted. Distro left running.
  - Decision: dev = k3s in a dedicated WSL2 distro `k3s-dev` on `D:\WSL\k3s-dev`. k3d rejected
    (no systemd). A Hyper-V VM is the fallback. Setup: `deploy/environments/dev/README.md`.
  - **Superseded (2026-12-10, ADR-0019)**: dev runs on `k3s-apps` via ArgoCD. The `k3s-dev` distro is removed.
    The T009 record above stays as history.

## R7. Public API contract

- **Decision**: TypeSpec 1.18 (`@typespec/http`, `@typespec/openapi3`) in
  `services/control-api/api/v1/`. It emits OpenAPI 3. Clients are generated: Rust (progenitor
  0.17) for the CLI, TypeScript for the UI.
- **Rationale**: one contract, two generated clients, so UI and CLI parity is enforced at build
  time (FR-008).

## R7a. UI API client

- **Decision**: generate the UI client with `@typespec/http-client-js` 0.16.4 from the TypeSpec
  contract (`@typespec/compiler` 1.18.1, `http` 1.18.0, `rest` 0.88.0). Runtime:
  `@typespec/ts-http-runtime` 0.3.11 and `uri-template` 2.0.0. All pinned exactly. Output:
  `apps/ui/src/api/gen/` (committed). Command: `npm run gen:api` in `apps/ui`. CI checks drift
  with `git diff --exit-code -- src/api/gen`. `src/api/client.ts` is the facade.
- **Rationale**: openapi-typescript is in maintenance mode and crashes on TypeScript 7 (no JS
  compiler API). hey-api crashes on TypeScript 7. The emitter does not use the `typescript`
  package. Trial: installs clean, deterministic output, `tsc` strict, oxlint and prettier pass.
- **Mitigations**:
  1. Format after generation: `prettier --write src/api/gen`.
  2. Narrow oxlint override for `src/api/gen/**`: 6 rules off (5 `typescript/no-unsafe-*` and
     `no-unnecessary-type-assertion`, plus `eslint/no-underscore-dangle`). Consumer code keeps all
     checks; exported types contain no `any` (type test).
  3. `maxRetries: 0` is forced in `createApiClient`. The runtime retries POST on 5xx by default;
     that could double-submit `POST /v1/runs`.
  4. Drop the emitted template `package.json` and `tsconfig.json`; pin the runtime to 0.3.11
     (the emitter pins 0.2.1 in its own template).
- **Trade-offs**: bundle +42 kB (+14 kB gzip) over openapi-fetch; emitter is 0.x preview; the
  `uri-template` package has no release since 2022; `int64` becomes `bigint`; `utcDateTime`
  becomes `Date`; declared 4xx return `T | Problem` (use `isProblem`); `events` is not streamed
  (use `EventSource`); tests inject `httpClient` instead of mocking `fetch`.
- **Revisit**: when the emitter reaches 1.0, or if a TypeScript 7 compatible generator with a
  smaller output appears.

## R8. Service stack (Rust)

- **Decision**: tokio 1.54, axum 0.8 (HTTP and SSE), sqlx 0.9 (PostgreSQL, bind parameters only,
  migrations), kube 5.3 (Kubernetes API), reqwest 0.13 (HTTP client and broker upstream),
  `tracing` with OpenTelemetry export.
- **Rationale**: common, maintained crates with async support; sqlx enforces bind parameters
  (CWE-89, Principle VIII).
- **Queries outside the code**: each SQL query is a `.sql` file in `services/<service>/queries/`.
  Rust code loads it with sqlx `query_file!`, which checks the SQL against the schema at build
  time and enforces bind parameters. Rust source files contain no SQL text. The schema is in
  `migrations/*.sql`. A CI check fails if SQL text appears in Rust source files (Principle VIII:
  queries are not hardcoded).

## R9. UI

- **Decision**: TypeScript 7 with Vite 8, no UI framework. Three views: run list, start form, run
  view with live output and a stop button. Served as static files from its own container.
- **Rationale**: the thinnest UI that meets the spec. A framework can come later.

## R9a. TypeScript linting

- **Decision**: Oxlint 1.97 with oxlint-tsgolint 7.0 (`oxlint --type-aware`), Prettier, and strict
  `tsc`. No ESLint.
- **Rationale**: typescript-eslint 8.75 supports TypeScript below 6.1 only; it cannot support
  TypeScript 7 until TypeScript 7 publishes an API (typescript-eslint issue #10940). tsgolint runs
  type-aware rules on typescript-go, the TypeScript 7 compiler, and covers 61 of 63
  typescript-eslint type-aware rules (e.g. `no-floating-promises`).
- **Alternatives considered**: typescript-eslint with TypeScript 6 side by side — two compilers
  and possible type drift; waiting — no date.

## R10. Storage

- **Decision**: PostgreSQL 16.6 (ADR-0011). Each service that stores data has its own database and
  its own role: `control_api` (runs, output chunks), `credential_broker` (run tokens, audit
  records). Temporal has its own databases. In this feature one PostgreSQL server per environment
  hosts all of them.
- **Rationale**: no service can read another service's data (Principle IX). One server keeps the
  footprint small; see Complexity Tracking in the plan.
- **Access control inside each database**: a migration role owns the schema; the runtime role has
  least privilege. Row-level security on `owner_id` for runs and output (one fixed owner from
  configuration until sign-in exists). Column-level `GRANT`s limit updates, make audit records
  append-only, and hide `token_hash` behind a check function. Details:
  [data-model.md](data-model.md#data-ownership-and-access-control).
- **Rationale for doing it now**: the tracer-bullet code is kept; adding ownership after sign-in
  would change the schema and every query.
- **Logins** (decided 2026-12-09, after T024): the migrations create NOLOGIN group roles
  `<db>_migrator` and `<db>_runtime` (no passwords). Two LOGIN users per database connect:

  | Login | Member of | Used by |
  | --- | --- | --- |
  | `<db>` (existing; owns the database) | `<db>_migrator` | migration Job (T026) |
  | `<db>_app` (new) | `<db>_runtime` | the service |

  - The PostgreSQL init script creates the group roles and both logins; passwords come from
    Secret `postgres-credentials` (new keys for the `_app` logins).
  - The service never uses the migration login: that login owns the tables and could delete rows.
  - The init script runs only on an empty data directory. Existing dev, test, and prod databases
    need a one-time bootstrap step (T026).
- **Token check** (decided 2026-12-09): `consume_run_token(token_hash bytea) → (outcome text, run_id text)`
  checks and counts in one conditional UPDATE (strict limit under concurrent requests). Outcomes:
  `ok` (counted), `rejected_limit` (valid token at its limit; `run_id` set, so the audit record
  carries the run), `rejected_token` (unknown, expired, or revoked; `run_id` NULL). It never
  returns the hash. `token_hash` is SHA-256 (32
  bytes). The runtime role cannot update `request_count`.

## R11. Testing

- **Decision**:
  - Rust: `cargo test`; workflow tests with the SDK test environment; replay tests for workflow
    changes.
  - TypeScript: vitest.
  - Contract tests: generated clients against the running service.
  - End-to-end: scripted CLI scenarios in `tools/e2e/`.
  - UI end-to-end: Playwright (`@playwright/test` 1.65) browser tests in `apps/ui/tests/e2e/`.
  - Model calls go to a mock model server by default (Principle VII); a live-model test runs only
    when enabled in configuration.
  - Credential test (FR-013): a canary credential in the broker; a probe mode in the runner tries
    to find it (environment, files, process memory, direct egress); the test then searches
    output, logs, traces, and history for it. Any hit fails the build.

## R12. Deployment

- **Decision**: Kustomize `deploy/base` and `deploy/overlays/{dev,test,prod}` per service;
  Temporal via the official Temporal Helm chart in the root `deploy/`; ArgoCD applications for
  test (k3s-ci) and prod (k3s-apps); dev on `k3s-apps` via ArgoCD (ADR-0019; was the WSL2 distro `k3s-dev`, R6). Database migrations run as one-off Kubernetes
  Jobs (factor XII).

## R13. Budgets

- **Decision**: no numbers in this plan. An eval harness in `tools/evals/` measures: idle CPU and
  memory per service, memory per running run (including the microVM), time to first output, and
  stop latency. A rubric turns the first measurements into budgets in each `service.yaml`; CI
  fails on a regression beyond the tolerance.

## R14. Prompt delivery to the sandbox runner

- **Decision**: the prompt goes to the runner as the plain env var `RUN_PROMPT` in the pod spec
  (contract §4). No prompt Secret, volume, or file. The run token keeps its own Secret (a
  credential). The control-api maximum prompt length (configuration, data-model.md Run.prompt)
  caps the size. Decision: 2026-12-09, owner.
- **Rationale**:
  - The prompt is not a credential (Principle I protects the model credential). It already lives
    in the workflow input, the activity input, and `Run.prompt`.
  - One-shot task containers take input in the spec at create time. Anthropic hosting guide:
    "The container runs a one-shot entrypoint that reads the task from the `TASK_PROMPT`
    environment variable, calls the SDK, and exits."
    https://code.claude.com/docs/en/agent-sdk/hosting
  - Kubernetes Jobs bake per-item input into the manifest.
    https://kubernetes.io/docs/tasks/job/parallel-processing-expansion/
  - The spec is fixed at creation, so reattach by pod name `run-<runId>` needs no extra step.
    No new RBAC, no new egress, no new cleanup.
  - Not documented in the sources read: env var and Secret size limits. Mitigation: enforce the
    length cap and test one maximum-length run on the dev cluster.
- **Alternatives considered**:
  - Per-run Secret, mounted file (old `RUN_PROMPT_FILE`): extra object, extra cleanup, no benefit.
  - ConfigMap or initContainer file: more RBAC or an init image.
  - Pull from control-api with the run token: new endpoint, authz, and egress rule.
  - Push by stdin or exec: needs `pods/attach` or `pods/exec`; input lost on reattach.
  - Long-lived sandbox with a work channel (Modal, Daytona, agent-sandbox): breaks pod-per-run.
- **When to revisit**:
  - Prompts above the cap (documents, attachments) → pull with a claim check.
  - Prompt must be hidden from `get pods` readers → per-run Secret volume.
  - Multi-turn input → long-lived sandbox or Agent SDK `streamInput()`.
- **Hygiene**: the runner and logs do not echo the prompt. `kubectl describe` shows env values:
  keep the sandbox namespace readable by operators only.

## R15. Telemetry collector and backend

- **Decision**: deploy a pinned OpenTelemetry Collector in namespace `platform`: official Helm chart,
  `mode=deployment`, one replica, OTLP/HTTP receiver on 4318, `debug` exporter, no backend. Service
  `otel-collector` (the host already in the overlays). Decision: 2026-12-09, owner.
- **Rationale**:
  - Constitution VII and FR-016 require emission. They name no backend, retention or query UI.
  - `libs/telemetry` exports traces, logs, and metrics over OTLP/HTTP (`/v1/traces`, `/v1/logs`,
    `/v1/metrics`; since `telemetry-v0.2.0`, T098). Redaction runs before export, so the collector
    sees redacted data only.
  - The T029 canary search reads the collector output with `kubectl logs`.
  - Chart: "requires that `mode` is set" (daemonset, deployment, statefulset).
    https://opentelemetry.io/docs/platforms/kubernetes/helm/collector/
  - Distributions: "The components included in the distributions can be found in the `manifest.yaml` of
    each distribution." https://opentelemetry.io/docs/collector/distributions/
  - A backend adds storage, memory, and ops work with no spec need. otel-lgtm: "intended for
    development, demo, and testing environments". https://github.com/grafana/docker-otel-lgtm
  - Jaeger v2: "Only tracing data is accepted, since Jaeger does not store other telemetry types."
    https://www.jaegertracing.io/docs/latest/architecture/apis/
  - Not documented in the sources read: collector CPU and memory, Jaeger footprint and licence, OpenObserve
    single-node footprint, Tempo sizing. The `debug` exporter page was not fetched; its use for output
    on stdout is verified by the local run in T097.
- **Alternatives considered**:
  - Collector + Jaeger v2: traces only, no logs or metrics; the runner-up when a trace UI is wanted.
  - Collector + Tempo, Loki, Prometheus, Grafana: 4 to 5 charts, heavy for dev.
  - grafana/otel-lgtm: vendor says development, demo and test only.
  - SigNoz: "At least 4GB of memory allocated to Docker"; too heavy for dev.
  - OpenObserve: AGPL-3.0 needs a licence review.
  - Export disabled: fails FR-016 for traces.
- **When to revisit**:
  - A retention or search requirement → add a backend (Jaeger v2 first).
  - `libs/telemetry` gains log and metric export → pick a store for them.
  - Dashboards wanted in test or prod → Grafana stack, or otel-lgtm on dev only.
  - Collector footprint above the R13 budget.
- **Confidence**: medium. "Diagnose incidents" (Principle VII rationale) is weak without a store.
