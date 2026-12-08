# telemetry

Rust library: configuration, redacted logs, OpenTelemetry trace export with run ID correlation.

## Usage

```rust
let config = telemetry::Config::from_env()?; // fails if a required variable is missing
let _guard = telemetry::init(&config)?;      // keep the guard alive; drop flushes export
let span = telemetry::run_span(&run_id);
let _entered = span.enter();                 // every log line and span carries run_id
```

## Configuration

Set through environment variables. No default hosts or names.

| Variable | Required | Meaning |
|----------|----------|---------|
| `TELEMETRY_SERVICE_NAME` | yes | Value of `service.name` on exported spans |
| `TELEMETRY_OTLP_ENDPOINT` | yes | OTLP/HTTP base URL, e.g. `http://collector:4318`; `/v1/traces` is appended |
| `TELEMETRY_LOG_LEVEL` | no (default `info`) | Level or directives, e.g. `info,hyper=warn` |

Unset or blank required values → `ConfigError::Missing` lists every missing name (never values).

## Redaction

Logs and exported spans pass through `redact`. It replaces these with `[REDACTED]`:

- `sk-ant-…` API keys
- `Authorization:` and `x-api-key:` values, `Bearer <value>`
- values of fields named like `password`, `secret`, `token`, `api_key`, `authorization`, `credential` (text, `name=value`, JSON)
- run tokens `rtk_<base64url>`
- generic tokens: 32+ characters of `[A-Za-z0-9_\-+/=]` with a digit and a letter (UUIDs excluded)

Exporter: OTLP over HTTP/protobuf with the blocking reqwest client (no tonic, no async runtime needed).

## Run token format

Run tokens MUST have the shape `rtk_<base64url>`: prefix `rtk_`, then base64url characters (`A-Za-z0-9_-`, no padding).
The broker mints tokens in this shape. The redactor masks any word that starts with `rtk_`.

## Release

Services and `apps/cli` use this library by git tag, never by path (ADR-0009).
Tags are immutable. Never move or delete a released tag. To fix a release: publish a new version.

1. Bump `version` in `libs/telemetry/Cargo.toml` (e.g. `0.1.0` → `0.2.0`).
2. Run checks in `libs/telemetry`: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`.
3. Commit and merge to `main`.
4. Tag the merge commit (annotated): `git tag -a telemetry-vX.Y.Z -m "telemetry vX.Y.Z"`.
5. Push the tag only: `git push origin telemetry-vX.Y.Z`.
6. In each consumer (`services/control-api`, `services/agent-runtime`, `services/credential-broker`, `apps/cli`):
   set `tag = "telemetry-vX.Y.Z"` in `Cargo.toml`, run `cargo update -p telemetry`, commit `Cargo.toml` and `Cargo.lock`.

The repository is private. Local builds need `net.git-fetch-with-cli = true` (set in the root `.cargo/config.toml`) and a git credential helper (e.g. `gh auth setup-git`).
CI and image builds pass the workflow token (`github.token`) to git; images get it as the BuildKit secret `gh_token`.
