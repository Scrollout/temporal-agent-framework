# Contract: Invariant probe (runtime form of the properties)

**Feature**: [../spec.md](../spec.md) (FR-022) | **Data model**: [../data-model.md](../data-model.md), `InvariantProbe`, `DependencyHealth`

The same contract applies to control-api and credential-broker. Each service implements it on its own database (IX).

## `GET /internal/v1/invariants`

- Served on the internal listener of the service. It is not part of the public API (`api/v1/main.tsp`).
- No request body and no parameters.
- Network: reachable only from the `agents` namespace and through `kubectl port-forward` by an operator. Never from `agents-sandbox`: the existing default-deny NetworkPolicy of the sandbox namespace stays, and a NetworkPolicy test proves it (FR-022).

Response `200`, `application/json`:

```json
{
  "service": "control-api",
  "checkedAt": "2026-12-11T10:00:00.000000Z",
  "violations": [
    { "property": "P-LIMIT-01", "count": 0 },
    { "property": "P-CHUNK-01", "count": 0 },
    { "property": "P-CHUNK-02", "count": 0 },
    { "property": "P-REC-01", "count": 0 }
  ]
}
```

- `checkedAt`: the time of the last probe on the timer. JSON field names use camelCase, data-model fields use snake_case: `checkedAt` maps to data-model.md `InvariantProbe.checked_at` in the invariants response and to `DependencyHealth.checked_at` in the health response. The endpoint returns the last result. It does not run the queries again, so it costs nothing per call.
- `violations`: one entry per property that the service owns. The order is fixed.
- No field holds a run id, an owner, a prompt, a token, or a hash.

Response `503`. Body: `{ "service": "...", "reason": "<code>" }`. The reason is one fixed code. It never holds a host, a connection string, or a role name.

| Code | Meaning |
| --- | --- |
| `no_probe_yet` | No probe has finished since the service started. |
| `database_unavailable` | The last probe could not reach the database or timed out. |
| `permission_denied` | The runtime role cannot run the function, e.g. after a failed migration. The service never tries a stronger role. |
| `stale` | The last successful probe is older than 3 intervals. |

## `GET /internal/v1/health`

Same listener, same network rule. Response `200` (each dependency `ok`) or `503` (at least one is not):

```json
{ "service": "control-api", "checkedAt": "2026-12-11T10:00:00.000000Z",
  "dependencies": [ { "name": "database", "status": "ok" }, { "name": "temporal", "status": "ok" } ] }
```

- `status`: `ok`, `unreachable`, `timeout`, or `stale`. No other value.
- Dependencies per service: [../data-model.md](../data-model.md), `DependencyHealth`. control-api also reports `worker` (pollers on the run task queue); agent-runtime has no endpoint.

## Rules

- The probe is read-only. It runs only `invariant_violations(...)`.
- The service runs it every `INVARIANT_PROBE_INTERVAL_SECONDS` (minimum 60, default 300). Each run has a statement timeout of 1 s.
- Readiness and liveness endpoints do not use the probe result.
- For each count above 0: one warning log with the property id and the count, and the gauge `<service>.invariant.violations{property}`.
- The same code and the same probes run in dev, test, and prod. No code path depends on an environment name (VIII).

## Probe command (`task verify:probe`)

- Arguments: `--context <kube context>` (required), `--environment dev|test|prod` (required).
- It reads `/internal/v1/invariants` and `/internal/v1/health` of each service in the namespaces of that environment.
- Exit 0 if each count is 0 and each dependency is `ok`. Exit 1 if a count is above 0 or a dependency is not `ok`. Exit 3 if an endpoint cannot be reached.
- It finishes in under 1 minute (SC-008).
- This is the only verification command that runs in prod. It runs after each prod promotion. On exit 1: open an issue and decide about a rollback with `tools/promote.sh` and the previous digests (FR-022b). Nothing rolls back by itself.
