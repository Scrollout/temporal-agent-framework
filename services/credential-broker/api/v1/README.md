# credential-broker API (v1)

- **Owner**: credential-broker.
- **Callers**: agent-runtime (token API); the sandbox only (model proxy).
- **Network**: token API internal only; model proxy reachable from the sandbox only, enforced by network policy.

Related: [agent-runtime workflow and runner process](../../../agent-runtime/api/v1/README.md) (callers of both APIs; the runner sets `x-api-key`).

## 3. Broker API

### Token API

Caller: agent-runtime, internal.

- `POST /internal/v1/run-tokens` body `{ runId }` → `201 { token, expiresAt }`.
- `DELETE /internal/v1/run-tokens/{runId}` → `204` (idempotent).
- Run tokens: `rtk_<base64url>` (prefix `rtk_`, then `A-Za-z0-9_-`, no padding), at least 32
  characters in total; the broker mints them in this shape so telemetry can redact them.

### Model proxy

Caller: sandbox only, enforced by network policy.

- Any path under `/` is forwarded to the upstream base URL from configuration.
- The sandbox sends the run token as `x-api-key`. The broker checks it (exists, not expired,
  not revoked, under the request limit), removes it, adds the real credential, forwards, and
  writes a `CredentialUseRecord`.
- Invalid token → `401` with a body that contains no credential data.
- Responses (including streams) pass through unchanged.

## Source and change rule

- **Source**: `specs/001-tracer-bullet/contracts/internal-contracts.md` §3.
- **Change rule**: Changes to v1 MUST stay backward compatible. Breaking changes go to v2. Update the spec copy and this file in the same commit.
- **Check**: `tools/check-contracts.sh`.
