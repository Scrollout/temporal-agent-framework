# control-api internal ingest API (v1)

- **Owner**: control-api.
- **Callers**: agent-runtime.
- **Network**: internal network only. Not part of the public `openapi.yaml`.
  Served on its own port (`CONTROL_API_INGEST_LISTEN_ADDR`, 8081 in the deployment), apart from the public API (8080).
  No edge targets that port; only agent-runtime reaches it (NetworkPolicy `control-api`, T190).

Related: [agent-runtime workflow](../../../agent-runtime/api/v1/README.md) (the `reportState` activity and chunk forwarding call this API).

## 2. Ingest API

- `POST /internal/v1/runs/{id}/chunks` body `{ items: [{ seq, text }] }`
  → `204`. Duplicate `seq` values are ignored. After a final state → `409`.
- `POST /internal/v1/runs/{id}/state` body `{ state, failureReason? }` →
  `200 { state, failureReason? }`: the final state that control-api holds. A final state is
  written once; later calls change nothing and get the stored state (e.g. `stopped` from a user
  stop, not the reported `completed`). An older control-api answered `204` with no body; the
  caller then keeps the state it reported.
- Each request carries the header `X-Owner-Id` (the run's owner, from the workflow input);
  control-api sets it as `app.owner_id` for row-level security.
- Authentication: a service credential from configuration.

## Probe endpoints (spec 002)

- `GET /internal/v1/invariants` and `GET /internal/v1/health` on the same port, no authentication.
- Callers: namespace `agents` and an operator through `kubectl port-forward`; never `agents-sandbox`.
- Contract: `specs/002-formal-verification/contracts/invariant-probe.md`.
  Network check: `task probe-network`.

## Source and change rule

- **Source**: `specs/001-tracer-bullet/contracts/internal-contracts.md` §2.
- **Change rule**: Changes to v1 MUST stay backward compatible. Breaking changes go to v2. Update the spec copy and this file in the same commit.
- **Check**: `tools/check-contracts.sh`.
