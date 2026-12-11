# Code validation spike: gitleaks, Schemathesis, CodeQL (2026-12-11)

Question: which extra checks find real problems in this repository at a low cost?
Result: gitleaks now runs in CI (`task secrets`). Schemathesis runs in CI (`task control-api:api-fuzz`).
CodeQL was stopped: too slow and too large for a local check.

## gitleaks 8.30.1

```bash
gitleaks git . --config .gitleaks.toml --redact --no-banner
```

* Scanned the full history (188 commits, about 9 MB) in about 1 s.
* Found 1 value in 2 commits: a fake JWT in `libs/telemetry/tests/telemetry.rs`. The redaction test needs it.
  `.gitleaks.toml` allows it for that rule and file only.
* A planted fake GitHub token in a temp repository gave exit code 1.

## Schemathesis 4.35.3

Ran against the dev API with the committed contract. It starts real runs on dev (7 runs, all ended).

```bash
docker run --rm -v "$PWD/services/control-api/api/v1":/spec:ro schemathesis/schemathesis:stable \
  run /spec/openapi.yaml --url http://192.168.1.51:30880 --checks all --max-examples 10 --request-timeout 10
```

* Tested 6 of 6 operations, about 200 requests in 11 s.
* Findings (ST202: a request that is valid by the contract gets 400; ST108: an SSE event does not match the schema):

| Finding | Request | Status |
| --- | --- | --- |
| ST202 | `POST /v1/runs` with `prompt: ""` | Fixed: `minLength: 1` |
| ST202 | `GET /v1/runs?limit=-2147483648` | Fixed: `minimum: 1` |
| ST202 | `POST /v1/runs` with a prompt above the configured maximum | Accepted: the maximum is configuration, not contract |
| ST202 | `GET /v1/runs?cursor=` (any cursor that is not a run id) | Accepted: a cursor is opaque |
| ST108 | `GET /v1/runs/{id}/events` | Accepted: OpenAPI 3.0 cannot describe SSE events; operation left out |
| ST201 | `GET /v1/runs?limit=2147483648` (above the declared int32) | Fixed: 400 |
| ST101 | `POST /v1/runs` with a NUL character in the prompt | Fixed: 400 (was 500: PostgreSQL text cannot hold NUL) |

* A blank prompt (only whitespace) also gives 400. A `pattern` would state it, but the generated Rust client then needs the `regress` crate.
* The CLI now refuses an empty or blank prompt before any request.

## CodeQL 2.27.6 (stopped)

* The bundle is about 700 MB, 1.4 GB unpacked. It filled the 8 GB `/tmp` once.
* A Rust database took about 3 min each (control-api, agent-runtime, credential-broker, CLI). JavaScript and Actions took a few seconds.
* Only credential-broker was analyzed: 2 `rust/cleartext-logging` results in `tests/contract/broker_api.rs`.
  Two test assertions printed the canary credential or token on failure. Fixed in commit `fc7fe96`.
* The owner stopped the spike: it takes too long.

## Not tested

* Schemathesis in CI: done. `tests/contract/api_fuzz.rs` runs control-api in process on PostgreSQL with a fake
  workflow starter; `api/v1/schemathesis.toml` lists the accepted gaps. The last 3 rows above were found there.
* CodeQL default setup on GitHub: free for public repositories, runs on GitHub, not locally.
