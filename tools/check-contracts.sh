#!/usr/bin/env bash
# Verify key contract identifiers appear in the spec and in the published copy.
# Usage: tools/check-contracts.sh   (run from anywhere)
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
spec="$root/specs/001-tracer-bullet/contracts/internal-contracts.md"
fail=0

check() { # <published file> <identifier>...
  local file="$root/$1"; shift
  [ -f "$file" ] || { echo "MISSING FILE: $1"; fail=1; return; }
  local id
  for id in "$@"; do
    grep -qF -- "$id" "$spec" || { echo "NOT IN SPEC: $id"; fail=1; }
    grep -qF -- "$id" "$file" || { echo "NOT IN ${file#"$root"/}: $id"; fail=1; }
  done
}

# Backticks below are literal Markdown, not command substitution.
# shellcheck disable=SC2016
check services/agent-runtime/api/v1/README.md \
  'agent-runtime.RunWorkflow' '.runs' 'run-<run id>' '{ runId, ownerId, prompt }' \
  'Signal** `stop`' 'Query** `state`' \
  'issueRunToken' 'executeInSandbox' 'deleteSandboxPod' 'revokeRunToken' 'reportState' \
  '→ `{ state, failureReason? }` or' \
  'RUN_ID' 'RUN_PROMPT' 'ANTHROPIC_BASE_URL' 'ANTHROPIC_API_KEY' 'RUNNER_MODEL' 'RUNNER_BACKEND' 'RUNNER_STATE_DIR' 'at most 5 model requests' \
  '"type":"chunk"' '"type":"done"' '"type":"error"'

# shellcheck disable=SC2016
check services/control-api/api/v1/internal.md \
  'POST /internal/v1/runs/{id}/chunks' 'POST /internal/v1/runs/{id}/state' \
  '`204`' '`409`' '`200 { state, failureReason? }`' 'X-Owner-Id' 'app.owner_id'

# shellcheck disable=SC2016
check services/credential-broker/api/v1/README.md \
  'POST /internal/v1/run-tokens' 'DELETE /internal/v1/run-tokens/{runId}' \
  '`201 { token, expiresAt }`' '`401`' 'rtk_<base64url>' '`rtk_`' 'x-api-key' \
  'CredentialUseRecord'

# The agent-runtime image builds from its own directory, so it holds a copy of the broker
# OpenAPI contract for the progenitor client (services/agent-runtime/build.rs).
if ! cmp -s "$root/services/credential-broker/api/v1/openapi.yaml" \
  "$root/services/agent-runtime/api/clients/credential-broker.openapi.yaml"; then
  echo "DRIFT: services/agent-runtime/api/clients/credential-broker.openapi.yaml differs from the broker openapi.yaml; copy it again"
  fail=1
fi

if [ "$fail" -ne 0 ]; then echo "check-contracts: FAILED"; exit 1; fi
echo "check-contracts: OK"
