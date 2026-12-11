# Contract: Invariant probe (runtime form of the properties)

**Feature**: [../spec.md](../spec.md) (FR-022) | **Data model**: [../data-model.md](../data-model.md), "Invariant probe"

The same contract applies to control-api and credential-broker. Each service implements it on its own database (IX).

## `GET /internal/v1/invariants`

- Served on the internal listener of the service. It is not part of the public API (`api/v1/main.tsp`).
- No request body and no parameters.
- Network: reachable from the `agents` namespace and through `kubectl port-forward` for the operator probe. The NetworkPolicies do not change.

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

- `checkedAt`: the time of the last probe on the timer. The endpoint returns the last result. It does not run the queries again, so it costs nothing per call.
- `violations`: one entry per property that the service owns. The order is fixed.
- No field holds a run id, an owner, a prompt, a token, or a hash.

Response `503`: no probe has finished yet since start, or the last probe could not reach the database. Body: `{ "service": "...", "error": "<readable reason>" }`.

## Rules

- The probe is read-only. It runs only `invariant_violations(...)`.
- The service runs it every `INVARIANT_PROBE_INTERVAL_SECONDS`. Each run has a statement timeout of 1 s.
- Readiness and liveness endpoints do not use the probe result.
- For each count above 0: one warning log with the property id and the count, and the gauge `<service>.invariant.violations{property}`.
- The same code and the same probes run in dev, test, and prod. No code path depends on an environment name (VIII).

## Probe command (`task verify:probe`)

- Arguments: `--context <kube context>` (required), `--environment dev|test|prod` (required).
- It reads the endpoint of each service in the namespaces of that environment.
- Exit 0 if each count is 0. Exit 1 if a count is above 0. Exit 3 if an endpoint returns `503` or cannot be reached.
- This is the only verification command that runs in prod.
