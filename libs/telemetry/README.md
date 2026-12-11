# telemetry

Rust library: configuration, redacted logs, OpenTelemetry trace, log and metric export (OTLP/HTTP) with run ID correlation.

## Usage

```rust
let config = telemetry::Config::from_env()?; // fails if a required variable is missing
let _guard = telemetry::init(&config)?;      // keep the guard alive; drop flushes export
let span = telemetry::run_span(&run_id);
let _entered = span.enter();                 // every log line and span carries run_id

let requests = telemetry::meter("my-service").counter("requests_total");
requests.add(1, &[opentelemetry::KeyValue::new("route", "/runs")]); // attribute values are redacted
```

`init` exports three signals to the same endpoint:

| Signal | Path | Source |
|--------|------|--------|
| Traces | `/v1/traces` | `tracing` spans |
| Logs | `/v1/logs` | `tracing` events (via `opentelemetry-appender-tracing`); stdout logging stays |
| Metrics | `/v1/metrics` | `telemetry::meter(name)`; periodic export every 60 s and at shutdown |

The `Guard` flushes and shuts down all three on drop. Before `init`, `meter()` returns a no-op meter.

## Configuration

Set through environment variables. No default hosts or names.

| Variable | Required | Meaning |
|----------|----------|---------|
| `TELEMETRY_SERVICE_NAME` | yes | Value of `service.name` on exported spans, logs and metrics |
| `TELEMETRY_OTLP_ENDPOINT` | yes | OTLP/HTTP base URL, e.g. `http://collector:4318`; `/v1/traces`, `/v1/logs`, `/v1/metrics` are appended |
| `TELEMETRY_LOG_LEVEL` | no (default `info`) | Level or directives, e.g. `info,hyper=warn` |

Unset or blank required values → `ConfigError::Missing` lists every missing name (never values).

## Redaction

Stdout logs, exported spans, exported log records and metric attributes pass through `redact`. It replaces these with `[REDACTED]`:

- `sk-ant-…` API keys
- `Authorization:` and `x-api-key:` values, `Bearer <value>`
- values of fields named like `password`, `secret`, `token`, `api_key`, `authorization`, `credential` (text, `name=value`, JSON)
- run tokens `rtk_<base64url>`
- generic tokens: 32+ characters of `[A-Za-z0-9_\-+/=]` with a digit and a letter (UUIDs excluded)

Where redaction runs:

- Spans: `RedactingExporter` wraps the span exporter (name, attributes, events, error status).
- Log records: `RedactingLoggerProvider` wraps the SDK provider under the tracing bridge. Body and every attribute are redacted when set, including nested list and map values. A sensitive attribute name masks the whole value.
- Metrics: instruments from `telemetry::meter(name)` redact attribute values before they enter the SDK. The global meter provider is not set: do not create instruments from other meters, they skip redaction. Metric names and units are not redacted: keep secrets out of them.

Log events from the export path (`opentelemetry*`, `reqwest*`, `hyper*`, `h2`, `tower*`, `rustls*`) are not sent to OTLP, to avoid a feedback loop.

Exporter: OTLP over HTTP/protobuf with the blocking reqwest client (no tonic, no async runtime needed).

## Run token format

Run tokens MUST have the shape `rtk_<base64url>`: prefix `rtk_`, then base64url characters (`A-Za-z0-9_-`, no padding).
The broker mints tokens in this shape. The redactor masks any word that starts with `rtk_`.

## Release

Services and `apps/cli` use this library by git tag, never by path (ADR-0009).
Tags are immutable. Never move or delete a released tag. To fix a release: publish a new version.

1. Bump `version` in `libs/telemetry/Cargo.toml` (e.g. `0.2.0` → `0.3.0`).
2. Run checks in `libs/telemetry`: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.
3. Commit and merge to `main`.
4. Tag the merge commit (annotated): `git tag -a telemetry-vX.Y.Z -m "telemetry vX.Y.Z"`.
5. Push the tag only: `git push origin telemetry-vX.Y.Z`.
6. In each consumer (`services/control-api`, `services/agent-runtime`, `services/credential-broker`, `apps/cli`):
   set `tag = "telemetry-vX.Y.Z"` in `Cargo.toml`, run `cargo update -p telemetry`, commit `Cargo.toml` and `Cargo.lock`.

The repository is private. Local builds need `net.git-fetch-with-cli = true` (set in the root `.cargo/config.toml`) and a git credential helper (e.g. `gh auth setup-git`).
CI and image builds pass the workflow token (`github.token`) to git; images get it as the BuildKit secret `gh_token`.

## Changes

- **0.2.3**: `redact` also hides a key marker (`rtk_`, `sk-ant-`) glued to a preceding letter or digit, e.g. `xsk-ant-abc` → `x[REDACTED]` (spec 002, P-FN-01). Kani harnesses and bounded exhaustive tests (`cfg(kani)`, test only). No API change.
- **0.2.0**: OTLP log export (`/v1/logs`) and metric export (`/v1/metrics`) with the same redaction as spans. New API: `meter`, `RedactingMeter`, `RedactingLoggerProvider`. New dependency: `opentelemetry-appender-tracing`. No new environment variables. `Guard` shuts down all three providers.
- **0.1.0**: configuration, redacting stdout logs, OTLP trace export.
