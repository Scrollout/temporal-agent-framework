#!/usr/bin/env bash
# Telemetry check (T083, FR-016, Constitution VII) against a deployed stack with the mock model.
# Runs one completed run and one stopped run, then reads what the OpenTelemetry Collector received
# (`debug` exporter, verbosity detailed, research R15) and the service pod logs. Checks:
#   - no secret (broker credential, ingest key, PostgreSQL passwords) in collector output or pod logs;
#   - traces: each run has spans with `run_id` from control-api, agent-runtime and credential-broker;
#     each other span of these services is in a run trace, or comes from a background module
#     (Temporal SDK internals, transport crates; list in tools/e2e/telemetry_parse.py);
#   - logs: each run has log records of each service that carry its `run_id` or its trace ID;
#     a log record in a trace without a run ID fails;
#   - metrics: each service exports metrics, and no data point carries a run ID (ADR-0018,
#     accepted in T170: metrics are per activity or endpoint, so the series count stays bounded;
#     they correlate to runs through traces and logs, not per run). This replaces the
#     "each metric carries the run ID" wording of T083.
# The parser and the rules: tools/e2e/telemetry_parse.py. Secret values are never printed.
#
# Prerequisites:
#   - Stack deployed with the dev (or test) overlays; credential-broker upstream = mock-model.
#   - The collector of deploy/environments/ (deployment `otel-collector`, debug exporter).
#   - The kubectl context of that cluster, given explicitly (--context or E2E_KUBE_CONTEXT).
#     The script never uses the current context, so it cannot check the wrong cluster.
#   - No other runs during the check: their telemetry would mix with the checked runs.
#   - The mock model is test-only. Never run this against prod.
#
# Usage: tools/e2e/telemetry_check.sh --context <ctx> [--namespace <ns>]
# Env (optional unless noted):
#   E2E_KUBE_CONTEXT      kubectl context (required if --context is not given; no default)
#   E2E_NAMESPACE         namespace of the services (default: agents)
#   E2E_PLATFORM_NS       namespace of the collector and PostgreSQL (default: platform)
#   E2E_RUN_TIMEOUT_S     seconds to wait for a final state (default: 60)
#   E2E_TELEMETRY_WAIT_S  seconds to wait for the metric export after the runs (default: 75;
#                         the metric reader exports every 60 s)
# jq programs use $names in single quotes on purpose (jq variables, not shell ones).
# shellcheck disable=SC2016
set -euo pipefail

ctx="${E2E_KUBE_CONTEXT:-}"
ns="${E2E_NAMESPACE:-agents}"
while [ $# -gt 0 ]; do
  case "$1" in
    --context) ctx="${2:?--context needs a value}"; shift 2 ;;
    --namespace) ns="${2:?--namespace needs a value}"; shift 2 ;;
    -h|--help) sed -n '2,31p' "$0"; exit 0 ;;
    *) echo "Unknown argument: $1" >&2; exit 2 ;;
  esac
done

for tool in kubectl curl jq python3 base64; do
  command -v "$tool" >/dev/null || { echo "Missing tool: $tool" >&2; exit 2; }
done

if [ -z "$ctx" ]; then
  echo "Give the kube context of the dev or test cluster: --context <ctx> or E2E_KUBE_CONTEXT." >&2
  echo "The current context is never used, so the script cannot check the wrong cluster." >&2
  exit 2
fi
kc=(kubectl --context "$ctx")
kn=("${kc[@]}" -n "$ns")
platform_ns="${E2E_PLATFORM_NS:-platform}"
timeout_s="${E2E_RUN_TIMEOUT_S:-60}"
wait_s="${E2E_TELEMETRY_WAIT_S:-75}"
here="$(cd "$(dirname "$0")" && pwd)"
services="control-api,agent-runtime,credential-broker"
tmp="$(mktemp -d)"
chmod 700 "$tmp"

stop_forwards() { # kill the port-forwards; return 1 if one still runs
  local p left=0
  for p in $(cat "$tmp/pf-pids" 2>/dev/null || true); do kill "$p" 2>/dev/null || true; done
  for p in $(cat "$tmp/pf-pids" 2>/dev/null || true); do
    for _ in $(seq 1 25); do kill -0 "$p" 2>/dev/null || break; sleep 0.2; done
    if kill -0 "$p" 2>/dev/null; then echo "FAIL  port-forward $p still runs after cleanup" >&2; left=1; fi
  done
  return "$left"
}

cleanup() {
  local rc=$?
  if [ -n "${mock:-}" ]; then curl -fsS -X DELETE "$mock/_mock/behavior" >/dev/null 2>&1 || true; fi
  for id in $(cat "$tmp/run-ids" 2>/dev/null || true); do
    curl -s -o /dev/null -X POST "${api:-}/v1/runs/$id/stop" 2>/dev/null || true
  done
  stop_forwards || rc=1
  rm -rf "$tmp"
  exit "$rc"
}
trap cleanup EXIT

passed=0
failed=0
ok() { passed=$((passed + 1)); echo "PASS  $*"; }
bad() { failed=$((failed + 1)); echo "FAIL  $*" >&2; }
check() { # check <description> <command...>
  local d="$1"; shift
  if "$@"; then ok "$d"; else bad "$d"; fi
}

free_port() {
  python3 - <<'PY'
import socket
s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()
PY
}

forward() { # forward <service> <remote-port> -> prints URL; bound to 127.0.0.1 only
  local svc="$1" rport="$2" lport
  lport="$(free_port)"
  "${kn[@]}" port-forward --address 127.0.0.1 "svc/$svc" "$lport:$rport" >"$tmp/pf-$svc.log" 2>&1 &
  echo "$!" >>"$tmp/pf-pids"
  for _ in $(seq 1 50); do
    if curl -s -o /dev/null "http://127.0.0.1:$lport/" 2>/dev/null; then break; fi
    sleep 0.2
  done
  echo "http://127.0.0.1:$lport"
}

api="$(forward control-api 8080)"
mock="$(forward mock-model 8089)"

state_of() { curl -fsS "$api/v1/runs/$1" | jq -r .state; }
wait_state() { # wait_state <id> <state...>: prints the state reached, or the last one seen
  local id="$1" s=""; shift
  for _ in $(seq 1 $((timeout_s * 4))); do
    s="$(state_of "$id" 2>/dev/null || true)"
    for want in "$@"; do [ "$s" = "$want" ] && { echo "$s"; return 0; }; done
    sleep 0.25
  done
  echo "$s"
}
start_run() { # start_run <prompt> -> prints the run ID
  local id
  id="$(curl -fsS -X POST "$api/v1/runs" -H 'content-type: application/json' \
    --data "$(jq -cn --arg p "$1" '{prompt:$p}')" | jq -r .id)"
  echo "$id" >>"$tmp/run-ids"
  echo "$id"
}
mock_reply() { # mock_reply <text> <chunks> <delay-ms>
  curl -fsS -X POST "$mock/_mock/reply" -H 'content-type: application/json' \
    --data "$(jq -cn --arg t "$1" --argjson c "$2" --argjson d "$3" '{text:$t,chunks:$c,chunkDelayMs:$d}')" >/dev/null
}

# --- secrets to search for (values stay in $tmp, mode 600; never printed) ---------------------

secret_values() { # secret_values <namespace> <secret>: each data value, one per line
  "${kc[@]}" -n "$1" get secret "$2" -o json 2>/dev/null \
    | jq -r '.data // {} | .[]' | while read -r v; do printf '%s\n' "$v" | base64 -d; echo; done
}
umask 077
{
  secret_values "$ns" credential-broker-credential
  secret_values "$ns" control-api-ingest
  secret_values "$platform_ns" postgres-credentials
} | awk 'length($0) >= 8' >"$tmp/secrets"
n_secrets="$(wc -l <"$tmp/secrets")"
check "secret values to search for were read (count $n_secrets)" test "$n_secrets" -ge 2

# --- runs --------------------------------------------------------------------------------------

active="$("${kc[@]}" -n "${E2E_SANDBOX_NS:-agents-sandbox}" get pods -o name 2>/dev/null | grep -c '^pod/run-' || true)"
check "no other run is active (sandbox pods: $active)" test "$active" = 0

t0="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
curl -fsS -X DELETE "$mock/_mock/behavior" >/dev/null
mock_reply "Telemetry check answer." 5 20
run_a="$(start_run "telemetry check: complete")"
check "run A completed" test "$(wait_state "$run_a" completed failed stopped)" = completed

mock_reply "Telemetry check long answer. " 200 100
run_b="$(start_run "telemetry check: stop")"
check "run B is running" test "$(wait_state "$run_b" running)" = running
sleep 2
curl -fsS -o /dev/null -X POST "$api/v1/runs/$run_b/stop"
check "run B stopped" test "$(wait_state "$run_b" stopped completed failed)" = stopped
curl -fsS -X DELETE "$mock/_mock/behavior" >/dev/null

echo "Waiting ${wait_s} s for the batch and metric export."
sleep "$wait_s"

# --- collect -----------------------------------------------------------------------------------

"${kc[@]}" -n "$platform_ns" logs deploy/otel-collector --since-time="$t0" >"$tmp/collector.log"
for svc in ${services//,/ }; do
  for pod in $("${kn[@]}" get pods -l "app.kubernetes.io/name=$svc" -o name); do
    "${kn[@]}" logs "$pod" --all-containers --since-time="$t0" >>"$tmp/pods.log" 2>/dev/null || true
  done
done
for pod in $("${kc[@]}" -n "$platform_ns" get pods -o name | grep -E 'temporal-(frontend|history|matching|worker)'); do
  "${kc[@]}" -n "$platform_ns" logs "$pod" --since-time="$t0" >>"$tmp/pods.log" 2>/dev/null || true
done
check "the collector received data ($(wc -l <"$tmp/collector.log") lines)" test -s "$tmp/collector.log"
check "0 secret hits in the service and Temporal pod logs" bash -c '! grep -qFf "$1" "$2"' _ "$tmp/secrets" "$tmp/pods.log"

# --- rules -------------------------------------------------------------------------------------

if python3 "$here/telemetry_parse.py" "$tmp/collector.log" --runs "$run_a,$run_b" \
  --services "$services" --secrets-file "$tmp/secrets" >"$tmp/parse.out"; then
  ok "collector output: no secret; traces and logs carry the run ID; metrics carry none"
else
  bad "collector output rules (details below)"
fi
cat "$tmp/parse.out"

echo
echo "Telemetry check: $passed passed, $failed failed."
[ "$failed" -eq 0 ]
