# control-api contracts (v1)

- **Owner**: control-api.

| Contract | Callers | Network | Files |
| --- | --- | --- | --- |
| Public API | UI, CLI | Edge (Traefik in prod, NodePort in test), port 8080 | [`main.tsp`](main.tsp) (source) → [`openapi.yaml`](openapi.yaml) (generated) |
| Internal ingest API | agent-runtime | Internal network only, own port 8081, no edge (T190) | [`internal.md`](internal.md) |

## Public API

- Edit `main.tsp` only. Do not edit `openapi.yaml` by hand.
- Regenerate: `npm ci && npm run build` in this directory.
- CI fails if `openapi.yaml` differs from the generated file. CI also lints it with Redocly.
- Clients: the CLI generates from `openapi.yaml` (progenitor); the UI generates from `main.tsp`
  (TypeSpec http-client-js, research R7a).

## Internal ingest API

- See [`internal.md`](internal.md). `tools/check-contracts.sh` checks it against the spec.
