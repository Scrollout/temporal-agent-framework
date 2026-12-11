---
type: Architecture Section
title: "8. Cross-cutting Concepts"
description: "arc42 section 8: practices, patterns, regulations, and solution ideas that apply across multiple building blocks."
tags: [arc42, architecture, arc42-section-08]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-11T19:25:43Z" }
sources:
  - id: constitution-v3-0-1
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/1efef05c48e0b73284ecb5a3b0fb65e0b790ddf5/.specify/memory/constitution.md
    title: "constitution v3.0.1 I, VII, VIII, Governance: audited credential use, test-first, no secrets in telemetry, one artifact"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: adr-0013
    resource: /architecture/decisions/adr-0013-telemetry-export-and-collector.md
    title: "ADR-0013: one Collector with debug exporter, no backend; bounded metric attributes"
  - id: adr-0021
    resource: /architecture/decisions/adr-0021-formal-verification.md
    title: "ADR-0021 (accepted): Quint models with TLC, model-based conformance, Kani, bounded exhaustive tests, environment levels"
  - id: verify-readme
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/37a281cecb2510d06bdfa912119a68084fcf92e4/tools/verification/README.md"
    title: "tools/verification README at 37a281c: tasks, levels table, memory budget, blocked Kani checks, reductions"
    last_modified: "2026-12-11T20:53:06+02:00"
  - id: exhaustive
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/c81aae68f7e9306920f0895a934190c838641075/tools/verification/exhaustive.yaml"
    title: "exhaustive.yaml at c81aae6: bounded exhaustive tests where Kani does not fit; status bounded"
    last_modified: "2026-12-11T21:32:10+02:00"
  - id: ci-verify-parts
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/c81aae68f7e9306920f0895a934190c838641075/.github/workflows/ci.yml?plain=1#L445-L456"
    title: "ci.yml at c81aae6: job verify split into one parallel job per part of task verify:ci"
    last_modified: "2026-12-11T21:32:10+02:00"
  - id: adr-0017
    resource: /architecture/decisions/adr-0017-data-ownership-rls-cls.md
    title: "ADR-0017: database per service, migrator and runtime roles, RLS on owner_id, column grants"
  - id: adr-0018
    resource: /architecture/decisions/adr-0018-components-and-telemetry-scope.md
    title: "ADR-0018: the sandbox runner exports no telemetry; agent-runtime emits its events"
  - id: broker-code
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894/services/credential-broker/internal
    title: "credential-broker tokens/mod.rs and proxy/mod.rs headers: rtk_ tokens, hash only, atomic check, fixed errors, audit"
    last_modified: "2026-12-09T16:02:51+02:00"
  - id: broker-overlays
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894/services/credential-broker/deploy/overlays
    title: "credential-broker {dev,test,prod} kustomization.yaml: token TTL 3600 s, request limit 200, INITIAL"
    last_modified: "2026-12-09T14:11:17+02:00"
  - id: probe
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/services/credential-broker/tests/security/credential_probe.rs#L1-L5
    title: "credential_probe.rs header: canary credential hunted by the runner; any hit fails"
    last_modified: "2026-12-09T16:02:51+02:00"
  - id: workflow-code
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/services/agent-runtime/internal/workflows/run.rs#L110-L130
    title: "run.rs: patch markers, failure reason max 500 chars, rtk_ and sk-ant- redacted"
    last_modified: "2026-12-10T03:00:23+02:00"
  - id: replay
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894/services/agent-runtime/tests/replay
    title: "agent-runtime tests/replay: recorded histories replayed against the workflow code"
    last_modified: "2026-12-10T03:00:23+02:00"
  - id: sandbox-pod
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894/services/agent-runtime
    title: "agent-runtime internal/sandbox/pod.rs and deploy/base/rbac.yaml: pod hardening, digest pin, RBAC verbs"
    last_modified: "2026-12-10T02:11:02+02:00"
  - id: no-sql-check
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/tools/checks/no-sql-in-code.sh#L2
    title: "no-sql-in-code.sh: fail if Rust source contains SQL text"
    last_modified: "2026-12-08T23:48:32+02:00"
  - id: plan
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/specs/001-tracer-bullet/plan.md
    title: "plan.md Technical Context, Constitution Check, Structure: query_file!, env-only overlays, TypeSpec, test levels"
    last_modified: "2026-12-09T22:43:42+02:00"
  - id: telemetry-lib
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/35623a2f9501dffe1ceb6b001cb367febe6bb894/libs/telemetry/src/lib.rs#L1-L9
    title: "libs/telemetry lib.rs header: redacting exporters for all signals, run_span"
    last_modified: "2026-12-09T04:27:22+02:00"
  - id: redact-fix
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/31d4d2ca0da471190f10761626f47276e9930a4b"
    title: "telemetry v0.2.1: redact a sensitive JSON value with no closing quote (found by a property test)"
    last_modified: "2026-12-11T02:54:22+02:00"
  - id: check-tasks
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/a844deba1c8263dd550b3da5013fe4c18c0d2538/Taskfile.yml"
    title: "Taskfile.yml: task checks runs vulns, secrets, k8s-manifests, containerfiles, workflows, sast"
    last_modified: "2026-12-11T04:10:22+02:00"
  - id: ci-pins
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/a844deba1c8263dd550b3da5013fe4c18c0d2538/.github/workflows/ci.yml"
    title: "ci.yml: pinned tool versions and SHA-256 checksums, actions pinned to commit SHAs, jobs static-analysis and api-fuzz"
    last_modified: "2026-12-11T04:10:22+02:00"
  - id: api-fuzz
    resource: "https://github.com/Scrollout/temporal-agent-framework/tree/a844deba1c8263dd550b3da5013fe4c18c0d2538/services/control-api"
    title: "control-api tests/contract/api_fuzz.rs and api/v1/schemathesis.toml: Schemathesis against openapi.yaml, accepted gaps"
    last_modified: "2026-12-11T04:10:22+02:00"
  - id: validation-spike
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/a844deba1c8263dd550b3da5013fe4c18c0d2538/tools/spikes/code-validation/README.md"
    title: "Code validation spike: gitleaks, Schemathesis and CodeQL results; NUL prompt and int32 limit fixed"
    last_modified: "2026-12-11T04:10:22+02:00"
  - id: mutation-run
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/2751df3c4eeba3efebaab724944ef9519bcb5800"
    title: "cargo-mutants on libs/telemetry, 2026-12-11: 205 mutants, 138 caught, 36 missed; tests added for the gaps"
    last_modified: "2026-12-11T04:22:16+02:00"
  - id: mutation-broker
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/9ca56042103a4b22dd0eaba7ed15eecc0ff3a1f1"
    title: "cargo-mutants on credential-broker, 2026-12-11: 129 mutants, 99 caught, 21 missed; config boundary test added"
    last_modified: "2026-12-11T04:35:57+02:00"
  - id: fuzzing
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/64eee888b6b6bafd7bd730090a01c1f3c0112683"
    title: "cargo-fuzz targets redact (telemetry) and sse_parser (cli), tasks fuzz, workflow fuzz.yml weekly"
    last_modified: "2026-12-11T12:28:21+02:00"
  - id: redact-fuzz-fix
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/05acfb30e6919460638f68089bfd504ad70e72f5"
    title: "telemetry redact: three gaps found by fuzzing fixed, with regression tests"
    last_modified: "2026-12-11T12:28:18+02:00"
  - id: coverage
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/fabf2835f5d9abe416d6dbfb1589179190a377f9"
    title: "Coverage minimums: cargo-llvm-cov coverage tasks and vitest v8 thresholds, measured values"
    last_modified: "2026-12-11T11:59:07+02:00"
  - id: deps-policy
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/bdc51c3571f5924caa42f488978652db1ba64d93/deny.toml"
    title: "deny.toml: allowed licences, no wildcards, crates.io and this repository as the only sources"
    last_modified: "2026-12-11T11:37:27+02:00"
  - id: secret-scanning
    resource: "https://github.com/Scrollout/temporal-agent-framework/settings/security_analysis"
    title: "GitHub repository settings: secret scanning and push protection enabled by the project owner request, 2026-12-11"
    last_modified: "2026-12-11"
  - id: telemetry-v022
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/73264dbf670f91a79492645733f9e48c6530c416"
    title: "Services use telemetry v0.2.2 (tag telemetry-v0.2.2): the redaction gaps found by fuzzing"
    last_modified: "2026-12-11T12:30:01+02:00"
  - id: codeql-setup
    resource: "https://github.com/Scrollout/temporal-agent-framework/security/code-scanning"
    title: "GitHub code scanning: CodeQL default setup enabled on the project owner request, 2026-12-11"
    last_modified: "2026-12-11"
  - id: quality-tools
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/1c8a6effb9a50e776cbf386492c32f3e1b484cd9"
    title: "Code quality tools: Trivy image gate, actionlint, Squawk with a migration baseline, typos, cargo-shear, knip"
    last_modified: "2026-12-11T14:14:51+02:00"
  - id: ui-image-fix
    resource: "https://github.com/Scrollout/temporal-agent-framework/commit/f1823659ad311634c49608e21bf0983d9a2cff67"
    title: "UI image: nginx-unprivileged 1.31 and apk upgrade; Trivy findings 71 to 0"
    last_modified: "2026-12-11T14:14:51+02:00"
  - id: cli-client
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/35623a2f9501dffe1ceb6b001cb367febe6bb894/apps
    title: "apps/cli/src/client.rs and apps/ui/scripts/gen-api.ts: clients generated from OpenAPI, check-gen-api"
    last_modified: "2026-12-09T22:31:57+02:00"
---

This section describes the rules and patterns that apply to more than one building block of the
framework.
Each concept states the rule and how the code as built applies it.

## Credential Handling

Agents, their tools, and their sandboxes cannot read the credential in any form. The credential
does not appear in prompts, tool results, logs, traces, or execution history. Each use is scoped,
limited, revocable, and audited.[^constitution-v3-0-1]

As built:

* Only credential-broker reads the credential. It comes from a Kubernetes Secret.[^broker-code]
* A sandbox gets a run token (`rtk_` + 256 random bits). The broker stores only its SHA-256 hash.[^broker-code]
* A token expires after `BROKER_TOKEN_TTL_SECONDS` and allows `BROKER_REQUEST_LIMIT` requests (initial values 3600 s and 200).[^broker-overlays]
* The proxy checks and counts the token in one atomic database step. Then it replaces the token with the credential.[^broker-code]
* Error bodies are fixed text. Headers are never logged. Redirects are not followed.[^broker-code]
* Each proxied request writes one `CredentialUseRecord` with the run ID and the outcome, never the credential.[^broker-code]
* The credential probe test sets a canary as the broker credential. The runner hunts for it in probe mode. Any hit of the canary in an output channel fails the test. It runs locally in CI and in a cluster.[^probe]

## Durability and Workflow Versioning

* Each activity is idempotent and keyed by the run ID. A retried `issueRunToken` revokes the old token and issues a new one.[^broker-code]
* A change to workflow logic uses a patch marker, e.g. `delete-sandbox-pod`, `worker-loss-budget`, `execute-time-bound`. Running workflows keep their old path.[^workflow-code]
* Replay tests run recorded histories against the current workflow code.[^replay]

## Isolation and Least Privilege

* Each sandbox pod runs with the Kata runtime class, as non-root, with a read-only root file system, and without a service account token.[^sandbox-pod]
* The runner image is pinned by digest.[^sandbox-pod]
* agent-runtime may only create, get, and delete pods, read pod logs, and create and delete Secrets in `agents-sandbox`.[^sandbox-pod]
* Each namespace denies all traffic by default. A sandbox reaches only credential-broker and CoreDNS ([Deployment View](07-deployment-view.md)).

## Data Ownership and Access Control

* Each service owns its own database; no service has a role in another service's database.[^adr-0017]
* A migrator role owns the schema; the service uses a least-privilege runtime role that cannot bypass RLS.[^adr-0017]
* Row-level security on `owner_id` scopes runs and output per owner. Without `app.owner_id`, a session sees no rows.[^adr-0017]
* Column-level grants limit updates, make output and audit append-only, and hide token hashes.[^adr-0017]

Detail: [ADR-0017](decisions/adr-0017-data-ownership-rls-cls.md).

## Persistence and Queries

* Each query is one `.sql` file under `queries/`, loaded at compile time with `sqlx::query_file!`. Queries use bind parameters only.[^plan]
* A CI check rejects SQL text in Rust code.[^no-sql-check]

## Configuration

Secrets, environment-specific values, names, data, and queries are not hardcoded. Code does not
branch on an environment name. One build artifact runs in each environment ([ADR-0005](decisions/adr-0005-twelve-factor-configuration.md)).
All values come from environment variables; the Kustomize overlays set them ([Deployment View](07-deployment-view.md)). Values
marked `INITIAL` in the overlays wait for eval results.[^broker-overlays]

## API Contracts and Generated Clients

* The public API is TypeSpec, compiled to OpenAPI 3.[^plan]
* The CLI client is generated by progenitor; the UI client is generated from the same OpenAPI file. CI fails if a committed client differs from the contract.[^cli-client]

## Error Handling

* A run failure is a workflow result (`failed`), not a workflow failure.[^workflow-code]
* A failure reason is readable and at most 500 characters. Words that hold `rtk_` or `sk-ant-` become `[redacted]`.[^workflow-code]
* The CLI maps the final state to its exit code: `0` completed, `2` stopped, `3` failed ([Building Block View](05-building-block-view.md)).

## Observability

Each component emits structured logs, metrics, and traces, correlated across agents. Telemetry
contains no secrets.[^constitution-v3-0-1] A component is a deployable framework service or the
sandbox runner; the UI and the CLI are not components.[^constitution-v3-0-1] The sandbox runner
exports no telemetry itself: agent-runtime emits its events as logs, metrics, and spans of the run.[^adr-0018]

* `libs/telemetry` exports all three signals over OTLP/HTTP and redacts logs, spans, log records, and metric attributes before export. `run_span` correlates each log line and span with a run ID.[^telemetry-lib]
* One OpenTelemetry Collector in namespace `platform` receives them and prints them with a debug exporter. There is no telemetry backend and no retention yet.[^adr-0013]
* Metric attributes are bounded and hold no run ID; traces and logs carry the correlation to the run.[^adr-0013]
* Since telemetry v0.2.1, `redact` also removes a sensitive JSON value with no closing quote, e.g. a log line cut inside the value. A property test found the gap.[^redact-fix]

Detail: [ADR-0013](decisions/adr-0013-telemetry-export-and-collector.md).

## Testing

Tests are written before the implementation and fail first. Tests do not depend on live model
calls by default ([Architecture Constraints](02-architecture-constraints.md)).

| Level | Location | Model |
| --- | --- | --- |
| Unit and contract tests | `tests/contract/` of control-api and credential-broker; `apps/*/tests/` | None |
| Integration tests with PostgreSQL | `tests/integration/` (`tools/with-postgres.sh`) | None |
| Workflow replay tests | `services/agent-runtime/tests/replay/` | None |
| End-to-end scripts per user story | `tools/e2e/us*.sh` | Mock model |
| UI browser tests (Playwright) | `apps/ui/tests/e2e/` | Mock model |
| Property tests (proptest, fast-check) | `libs/telemetry/tests/redact_props.rs`, control-api `runs_read.rs`, runner and UI `properties.test.ts` | None |
| Contract fuzzing (Schemathesis) | control-api `tests/contract/api_fuzz.rs`, `task control-api:api-fuzz` | None |
| Fuzzing (cargo-fuzz) | `libs/telemetry/fuzz/`, `apps/cli/fuzz/`; `task telemetry:fuzz`, `task cli:fuzz` | None |

Sources: the plan[^plan] and the replay tests.[^replay]

* Contract fuzzing runs control-api in process on PostgreSQL with a fake workflow starter. Accepted gaps between contract and API are listed with reasons in `api/v1/schemathesis.toml`.[^api-fuzz]
* It found two bugs, both fixed: a NUL character in a prompt gave 500, and a `limit` above int32 was accepted.[^validation-spike]
* Line coverage has a minimum per project: the measured value minus 2 points. `task <component>:ci` fails below it (cargo-llvm-cov, vitest).[^coverage]
* Fuzzing runs weekly in CI, not on each push. It checks that `redact` leaves no key or run token, and that the CLI SSE parser gives the same events however the bytes are split.[^fuzzing]
* Fuzzing found three redaction gaps, all fixed: a token after a nested `name=`, a value after a sensitive `name:` at the end of a `name=value` word, and a token inside a sensitive JSON name.[^redact-fuzz-fix] The services use the fixes since telemetry v0.2.2.[^telemetry-v022]
* Mutation testing (`cargo-mutants`) is a manual check, not part of CI. A first run on `libs/telemetry` caught 138 of 205 mutants[^mutation-run] and on credential-broker 99 of 129;[^mutation-broker] tests were added for the gaps that matter.

## Static Analysis and Supply Chain

`task checks` runs these checks; CI runs the same tasks.[^check-tasks]

| Check | Tool | Task |
| --- | --- | --- |
| Known vulnerabilities in all lockfiles, expiring exceptions | OSV-Scanner ([ADR-0020](decisions/adr-0020-osv-scanner-vulnerability-checks.md)) | `vulns` |
| Committed secrets in the full Git history | gitleaks | `secrets` |
| Rendered Kubernetes manifests: schema and security rules | kubeconform, kube-linter | `k8s-manifests` |
| Containerfiles | hadolint | `containerfiles` |
| GitHub Actions workflows | zizmor | `workflows` |
| Source code security rules (default, Rust, TypeScript) | Semgrep | `sast` |
| Rust dependencies: licences, wildcard versions, crate sources | cargo-deny[^deps-policy] | `deps-policy` |
| Unused Rust dependencies | cargo-shear | `unused-deps` |
| Unused TypeScript files, exports and dependencies | knip, in `npm run lint` | `<component>:lint` |
| PostgreSQL migrations: locks and unsafe changes | Squawk | `migrations-lint` |
| Spelling in code, comments and docs | typos | `spelling` |
| Workflow syntax and expressions | actionlint, with zizmor | `workflows` |
| Container images: fixable HIGH and CRITICAL vulnerabilities | Trivy, CI image job | `image-scan` |

* CI installs each tool at a pinned version and checks its SHA-256 checksum. Every action is pinned to a commit SHA, and checkouts do not keep the token.[^ci-pins]
* On GitHub, without a task: CodeQL default setup scans each push to `main`, each pull request, and weekly.[^codeql-setup]
* Trivy is a gate: an image with a fixable HIGH or CRITICAL finding gets no digest, so it cannot be promoted. Accepted findings need an end date.[^quality-tools] Its first scan found 71 in the UI image, fixed by a newer base and an Alpine upgrade at build time.[^ui-image-fix]
* Squawk checks only migrations after a baseline: sqlx checks the checksums of applied migrations, so they cannot change.[^quality-tools]
* GitHub secret scanning and push protection are on: a push that contains a known secret type is blocked.[^secret-scanning]
* An accepted finding stays in the code with its reason, e.g. a `nosemgrep` comment or a kube-linter `ignore-check` annotation.[^check-tasks]

## Formal Verification

Formal checks prove the properties of the run lifecycle, the run token, and the credential audit
within stated bounds ([ADR-0021](decisions/adr-0021-formal-verification.md)). They add to the
tests; they do not replace them.[^adr-0021]

| Check kind | Tool | Scope | Task |
| --- | --- | --- | --- |
| Model check (safety, liveness) | Quint models, TLC | Run store, run tokens and audit, run workflow, the protocol model | `verify:model` |
| Function proof | Kani | `is_sensitive_field`, run id rule, `x-api-key` header extraction | `verify:kani` |
| Bounded exhaustive test | Rust unit test | `redact`, `sanitize_reason`, `format_token` (Kani does not fit) | `verify:exhaustive` |
| Mutation check | Seeded defects (model, Kani, test) | Each property; a surviving defect fails | `verify:mutants` |
| Conformance (planned) | `quint-connect` | Model traces replayed against the real component | `verify:conformance` |
| Invariant probe | SQL function per service, `GET /internal/v1/invariants` | Counts per property, read-only (control-api, credential-broker) | `verify:probe` (planned) |

Sources: ADR-0021 and the tool README.[^adr-0021][^verify-readme][^exhaustive][^ci-verify-parts]

* Each slice owns its model in `services/<slice>/verification/`. The root tool `tools/verification/` imports the slice models; no slice depends on it.[^adr-0021]
* Each property in `tools/verification/properties.yaml` has a check, a seeded defect, its bounds with a reason, and its levels. `task verify:coverage` fails on a gap.[^verify-readme]
* Each check has a time budget and a memory budget. The runner kills a check above its memory budget (exit 2).[^verify-readme]
* Check output never holds `rtk_` or `sk-ant-`; a failing byte input is printed as escaped hex.[^verify-readme]

### Verification levels

Proofs are properties of a commit. An environment inherits them through its image digest → CI run → commit.[^adr-0021]
The single source of the levels is the levels table in `tools/verification/README.md`.[^verify-readme]

| Level | Runs |
| --- | --- |
| local, PR | All checks at the PR bounds. The CI job `image` needs the job `verify`. |
| weekly | All checks at the full bounds and code mutation. A failure blocks prod promotion. |
| dev, test | Invariant probes, dependency health, synthetic runs, exported histories checked on the runner of the environment. |
| prod | Light only: read-only invariant probes and dependency health. No synthetic run, no history export, no model check. |

Source: ADR-0021.[^adr-0021]

* The probes return counts only, never a record value. A violation is a signal; it does not make a service unready.[^adr-0021]
* The probe functions are an exception to the data ownership rules above: they read across owners, as `SECURITY DEFINER` ([ADR-0021](decisions/adr-0021-formal-verification.md)).[^adr-0021]

[^constitution-v3-0-1]: constitution v3.0.1 I, VII, VIII, Governance: audited credential use, test-first, no secrets in telemetry, one artifact
[^adr-0013]: ADR-0013: one Collector with debug exporter, no backend; bounded metric attributes
[^adr-0021]: ADR-0021 (accepted): Quint models with TLC, model-based conformance, Kani, bounded exhaustive tests, environment levels
[^verify-readme]: tools/verification README at 37a281c: tasks, levels table, memory budget, blocked Kani checks, reductions
[^exhaustive]: exhaustive.yaml at c81aae6: bounded exhaustive tests where Kani does not fit; status bounded
[^ci-verify-parts]: ci.yml at c81aae6: job verify split into one parallel job per part of task verify:ci
[^adr-0017]: ADR-0017: database per service, migrator and runtime roles, RLS on owner_id, column grants
[^adr-0018]: ADR-0018: the sandbox runner exports no telemetry; agent-runtime emits its events
[^broker-code]: credential-broker tokens/mod.rs and proxy/mod.rs headers: rtk_ tokens, hash only, atomic check, fixed errors, audit
[^broker-overlays]: credential-broker {dev,test,prod} kustomization.yaml: token TTL 3600 s, request limit 200, INITIAL
[^probe]: credential_probe.rs header: canary credential hunted by the runner; any hit fails
[^workflow-code]: run.rs: patch markers, failure reason max 500 chars, rtk_ and sk-ant- redacted
[^replay]: agent-runtime tests/replay: recorded histories replayed against the workflow code
[^sandbox-pod]: agent-runtime internal/sandbox/pod.rs and deploy/base/rbac.yaml: pod hardening, digest pin, RBAC verbs
[^no-sql-check]: no-sql-in-code.sh: fail if Rust source contains SQL text
[^plan]: plan.md Technical Context, Constitution Check, Structure: query_file!, env-only overlays, TypeSpec, test levels
[^telemetry-lib]: libs/telemetry lib.rs header: redacting exporters for all signals, run_span
[^redact-fix]: telemetry v0.2.1: redact a sensitive JSON value with no closing quote (found by a property test)
[^check-tasks]: Taskfile.yml: task checks runs vulns, secrets, k8s-manifests, containerfiles, workflows, sast
[^ci-pins]: ci.yml: pinned tool versions and SHA-256 checksums, actions pinned to commit SHAs, jobs static-analysis and api-fuzz
[^api-fuzz]: control-api tests/contract/api_fuzz.rs and api/v1/schemathesis.toml: Schemathesis against openapi.yaml, accepted gaps
[^validation-spike]: Code validation spike: gitleaks, Schemathesis and CodeQL results; NUL prompt and int32 limit fixed
[^mutation-run]: cargo-mutants on libs/telemetry, 2026-12-11: 205 mutants, 138 caught, 36 missed; tests added for the gaps
[^mutation-broker]: cargo-mutants on credential-broker, 2026-12-11: 129 mutants, 99 caught, 21 missed; config boundary test added
[^fuzzing]: cargo-fuzz targets redact (telemetry) and sse_parser (cli), tasks fuzz, workflow fuzz.yml weekly
[^redact-fuzz-fix]: telemetry redact: three gaps found by fuzzing fixed, with regression tests
[^coverage]: Coverage minimums: cargo-llvm-cov coverage tasks and vitest v8 thresholds, measured values
[^deps-policy]: deny.toml: allowed licences, no wildcards, crates.io and this repository as the only sources
[^secret-scanning]: GitHub repository settings: secret scanning and push protection enabled by the project owner request, 2026-12-11
[^telemetry-v022]: Services use telemetry v0.2.2 (tag telemetry-v0.2.2): the redaction gaps found by fuzzing
[^codeql-setup]: GitHub code scanning: CodeQL default setup enabled on the project owner request, 2026-12-11
[^quality-tools]: Code quality tools: Trivy image gate, actionlint, Squawk with a migration baseline, typos, cargo-shear, knip
[^ui-image-fix]: UI image: nginx-unprivileged 1.31 and apk upgrade; Trivy findings 71 to 0
[^cli-client]: apps/cli/src/client.rs and apps/ui/scripts/gen-api.ts: clients generated from OpenAPI, check-gen-api
