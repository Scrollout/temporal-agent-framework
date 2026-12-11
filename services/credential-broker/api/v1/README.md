# credential-broker API (v1)

- **Owner**: credential-broker.
- **Callers**: agent-runtime (token API); the sandbox only (model proxy).
- **Network**: two ports. Token API on its own port, reachable from agent-runtime only; model proxy
  port reachable from the sandbox only. Network policy `credential-broker` enforces both (T188).

Related: [agent-runtime workflow and runner process](../../../agent-runtime/api/v1/README.md) (callers of both APIs; the runner sets `x-api-key`).

| Contract | Callers | Network | Files |
| --- | --- | --- | --- |
| Token API | agent-runtime | Own port (`BROKER_TOKEN_API_LISTEN_ADDR`), agent-runtime only | [`main.tsp`](main.tsp) (source) → [`openapi.yaml`](openapi.yaml) (generated) |
| Model proxy | sandbox | Proxy port (`BROKER_LISTEN_ADDR`), sandbox only | This file only; not in the OpenAPI document |

## 3. Broker API

### Token API

Caller: agent-runtime, internal.

- Listener: its own port (`BROKER_TOKEN_API_LISTEN_ADDR`), never the model proxy port. The
  network policy admits agent-runtime only on it; sandboxes never reach it. The token API has
  no caller authentication: the port split and the policy are its access control (T188).
  The token API port answers `404` to every other path; it never proxies.

- Edit `main.tsp` only. Do not edit `openapi.yaml` by hand.
- Regenerate: `npm ci && npm run build` in this directory.
- CI fails if `openapi.yaml` differs from the generated file. CI also lints it with Redocly.
- agent-runtime generates its client from `openapi.yaml` (progenitor). The image builds from the
  agent-runtime directory, so it holds a copy at
  `services/agent-runtime/api/clients/credential-broker.openapi.yaml`.
  `tools/check-contracts.sh` fails if the copy differs.
- The broker contract test (`tests/contract/broker_api.rs`) checks real responses against
  `openapi.yaml`.

- `POST /internal/v1/run-tokens` body `{ runId }` → `201 { token, expiresAt }`.
- `DELETE /internal/v1/run-tokens/{runId}` → `204` (idempotent).
- Errors (all `application/problem+json`, body `{ title, status }`, never a token, credential,
  or SQL text): `400` invalid body or `runId` (blank, over 256 bytes), `409` concurrent issue for
  the same run (retry), `500` token generation or database failure.
- Run tokens: `rtk_<base64url>` (prefix `rtk_`, then `A-Za-z0-9_-`, no padding), at least 32
  characters in total; the broker mints them in this shape so telemetry can redact them.

### Model proxy

Caller: sandbox only, enforced by network policy. Not modeled in `main.tsp`: it is a catch-all
passthrough of the upstream model API, not a broker-owned API.

- Listener: `BROKER_LISTEN_ADDR`, the only broker port that sandboxes reach. It does not serve
  the token API: a request to `/internal/v1/run-tokens` there is a proxy request like any other
  (a run token is needed, and it never issues or revokes a token).

- Any path under `/` is forwarded to the upstream base URL from configuration.
- The sandbox sends the run token as `x-api-key`. The broker checks it (exists, not expired,
  not revoked, under the request limit), removes it, and writes a `CredentialUseRecord`
  before the credential leaves the broker. Then it adds the real credential and forwards.
- Audit write fails → `503` with a fixed body, no forward, no credential data in the body.
- Rejected run token (missing, unknown, expired, revoked, or at its request limit) → `403` with
  a fixed body, no forward, no credential data in the body:
  `{"type":"error","error":{"type":"permission_error","message":"Run token rejected: the run reached its request limit, or its token expired or was revoked"}}`.
  The runner matches this message. Not `401`: a run-token rejection is no credential fault.
- Responses (including streams) pass through unchanged, also an upstream `401` (credential
  rejected) or `403`.

### Probe endpoints (spec 002)

- `GET /internal/v1/invariants` and `GET /internal/v1/health` on the token API port only, no authentication.
  The model proxy port never serves them.
- Callers: namespace `agents` and an operator through `kubectl port-forward`; never `agents-sandbox`.
- Contract: `specs/002-formal-verification/contracts/invariant-probe.md`.
  Network check: `task probe-network`.

## Source and change rule

- **Source**: `specs/001-tracer-bullet/contracts/internal-contracts.md` §3.
- **Change rule**: Changes to v1 MUST stay backward compatible. Breaking changes go to v2. Update the spec copy and this file in the same commit.
- **Check**: `tools/check-contracts.sh`.
