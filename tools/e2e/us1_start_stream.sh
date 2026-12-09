#!/usr/bin/env bash
# End-to-end checks for US1 (T058) against a deployed stack with the mock model.
# Scenarios (specs/001-tracer-bullet/quickstart.md): 2, 10, 11, 12, plus two concurrent runs
# and a negative access check (FR-017).
#
# Prerequisites:
#   - Stack deployed with the dev (or test) overlays; credential-broker upstream = mock-model.
#   - kubectl context pointing at that cluster. The script changes nothing except runs and one
#     short-lived probe pod (deleted at exit).
#   - The mock model is test-only. Never run this against prod.
#
# Usage: tools/e2e/us1_start_stream.sh [--context <ctx>] [--namespace <ns>]
# Env (all optional):
#   E2E_KUBE_CONTEXT   kubectl context (default: current)
#   E2E_NAMESPACE      namespace of the services (default: agents)
#   E2E_API_URL        control-api URL (default: port-forward to svc/control-api)
#   E2E_UI_URL         UI URL (default: port-forward to svc/ui)
#   E2E_MOCK_URL       mock-model URL (default: port-forward to svc/mock-model:8089)
#   E2E_MAX_RUNS       configured maximum of running runs (default: read from ConfigMap, else 4)
#   E2E_OTHER_NS       namespace for the outside probe pod (default: default)
#   E2E_PROBE_IMAGE    image with curl for the outside probe (default: curlimages/curl:8.11.1)
#   E2E_RUN_TIMEOUT_S  seconds to wait for a final state (default: 60)
set -euo pipefail

ctx="${E2E_KUBE_CONTEXT:-}"
ns="${E2E_NAMESPACE:-agents}"
while [ $# -gt 0 ]; do
  case "$1" in
    --context) ctx="${2:?--context needs a value}"; shift 2 ;;
    --namespace) ns="${2:?--namespace needs a value}"; shift 2 ;;
    -h|--help) sed -n '2,25p' "$0"; exit 0 ;;
    *) echo "Unknown argument: $1" >&2; exit 2 ;;
  esac
done

for tool in kubectl curl jq; do
  command -v "$tool" >/dev/null || { echo "Missing tool: $tool" >&2; exit 2; }
done

kc=(kubectl)
[ -n "$ctx" ] && kc+=(--context "$ctx")
kn=("${kc[@]}" -n "$ns")

other_ns="${E2E_OTHER_NS:-default}"
probe_image="${E2E_PROBE_IMAGE:-curlimages/curl:8.11.1}"
timeout_s="${E2E_RUN_TIMEOUT_S:-60}"
tmp="$(mktemp -d)"
pids=()
probe_pod="e2e-outside-probe-$$"

cleanup() {
  local rc=$?
  for p in "${pids[@]:-}"; do [ -n "$p" ] && kill "$p" 2>/dev/null || true; done
  "${kc[@]}" -n "$other_ns" delete pod "$probe_pod" --ignore-not-found --wait=false >/dev/null 2>&1 || true
  if [ -n "${mock:-}" ]; then curl -fsS -X DELETE "$mock/_mock/behavior" >/dev/null 2>&1 || true; fi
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

free_port() { # prints a free local port
  python3 - <<'PY'
import socket
s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()
PY
}

forward() { # forward <service> <remote-port> -> prints URL; bound to 127.0.0.1 only
  local svc="$1" rport="$2" lport
  lport="$(free_port)"
  "${kn[@]}" port-forward --address 127.0.0.1 "svc/$svc" "$lport:$rport" >"$tmp/pf-$svc.log" 2>&1 &
  pids+=("$!")
  for _ in $(seq 1 50); do
    if curl -s -o /dev/null "http://127.0.0.1:$lport/" 2>/dev/null; then break; fi
    sleep 0.2
  done
  echo "http://127.0.0.1:$lport"
}

api="${E2E_API_URL:-}"; [ -n "$api" ] || api="$(forward control-api 8080)"
ui="${E2E_UI_URL:-}";   [ -n "$ui" ]  || ui="$(forward ui 8080)"
mock="${E2E_MOCK_URL:-}"; [ -n "$mock" ] || mock="$(forward mock-model 8089)"
api="${api%/}"; ui="${ui%/}"; mock="${mock%/}"

max_runs="${E2E_MAX_RUNS:-}"
if [ -z "$max_runs" ]; then
  max_runs="$("${kn[@]}" get configmap -o json 2>/dev/null \
    | jq -r '[.items[].data.CONTROL_API_MAX_RUNNING_RUNS // empty][0] // empty' || true)"
fi
max_runs="${max_runs:-4}"

# --- helpers over the control-api -------------------------------------------------------------

start_run() { # start_run <prompt> -> prints "<http-status> <body-file>"
  local out="$tmp/start-$RANDOM.json" code
  code="$(curl -sS -o "$out" -w '%{http_code}' -X POST "$api/v1/runs" \
    -H 'content-type: application/json' \
    --data "$(jq -cn --arg p "$1" '{prompt:$p}')")"
  echo "$code $out"
}

run_state() { curl -fsS "$api/v1/runs/$1" | jq -r '.state'; }

wait_final() { # wait_final <id> -> prints final state, or "timeout"
  local id="$1" s
  for _ in $(seq 1 "$((timeout_s * 2))"); do
    s="$(run_state "$id")"
    case "$s" in completed|failed|stopped) echo "$s"; return 0 ;; esac
    sleep 0.5
  done
  echo timeout
}

run_text() { # run_text <id> -> concatenated output text
  curl -fsS "$api/v1/runs/$1/output" | jq -r '[.items[].text] | join("")'
}

mock_reset() { curl -fsS -X DELETE "$mock/_mock/behavior" >/dev/null; }

echo "Stack: api=$api ui=$ui mock=$mock namespace=$ns max_runs=$max_runs"
check "control-api answers" curl -fsS -o /dev/null "$api/v1/runs"
check "mock model is healthy" curl -fsS -o /dev/null "$mock/healthz"
mock_reset
curl -fsS -X DELETE "$mock/_mock/requests" >/dev/null

# --- scenario 2: empty prompt rejected (US1-3, FR-002) ----------------------------------------
echo "== Scenario 2: empty prompt"
for prompt in "" "   "; do
  read -r code body < <(start_run "$prompt")
  if [ "$code" = 400 ] && [ -n "$(jq -r '.detail // .title // empty' "$body")" ]; then
    ok "prompt '$prompt' rejected with 400 and a message"
  else
    bad "prompt '$prompt': expected 400 with a message, got $code"
  fi
done

# --- two concurrent runs proceed independently (US1, FR-007b) ----------------------------------
echo "== Concurrent runs"
curl -fsS -X POST "$mock/_mock/reply" -H 'content-type: application/json' \
  --data '{"text":"concurrent answer from the mock model","chunks":8,"chunkDelayMs":250}' >/dev/null
read -r code_a body_a < <(start_run "e2e concurrent A")
read -r code_b body_b < <(start_run "e2e concurrent B")
if [ "$code_a" = 201 ] && [ "$code_b" = 201 ]; then
  id_a="$(jq -r .id "$body_a")"; id_b="$(jq -r .id "$body_b")"
  check "two runs have different ids" test "$id_a" != "$id_b"
  sleep 0.5
  s_a="$(run_state "$id_a")"; s_b="$(run_state "$id_b")"
  check "both runs run at the same time" test "$s_a" = running -a "$s_b" = running
  fa="$(wait_final "$id_a")"; fb="$(wait_final "$id_b")"
  check "run A completed" test "$fa" = completed
  check "run B completed" test "$fb" = completed
  ta="$(run_text "$id_a")"; tb="$(run_text "$id_b")"
  check "run A has output" test -n "$ta"
  check "run B has output" test -n "$tb"
  # shellcheck disable=SC2016  # the jq and bash text is meant to stay literal
  check "each run has its own output stream (sequence has no gaps)" bash -c '
    for id in "$1" "$2"; do
      curl -fsS "$3/v1/runs/$id/output" \
        | jq -e "[.items[].seq] as \$s | (\$s | length) > 0 and \$s == [range(\$s[0]; \$s[0] + (\$s | length))]" >/dev/null || exit 1
    done' _ "$id_a" "$id_b" "$api"
else
  bad "could not start two runs (got $code_a and $code_b)"
fi
mock_reset

# --- scenario 10: maximum of running runs (FR-007b) -------------------------------------------
echo "== Scenario 10: run limit ($max_runs)"
curl -fsS -X POST "$mock/_mock/reply" -H 'content-type: application/json' \
  --data '{"text":"long answer to hold the slot","chunks":20,"chunkDelayMs":1000}' >/dev/null
held=()
start_ok=1
for n in $(seq 1 "$max_runs"); do
  read -r code body < <(start_run "e2e limit $n")
  if [ "$code" = 201 ]; then held+=("$(jq -r .id "$body")"); else start_ok=0; bad "start $n of $max_runs returned $code"; fi
done
[ "$start_ok" = 1 ] && ok "$max_runs runs started up to the maximum"
read -r code body < <(start_run "e2e limit over")
if [ "$code" = 429 ] && [ -n "$(jq -r '.detail // .title // empty' "$body")" ]; then
  ok "start over the maximum rejected with 429 and a reason"
else
  bad "start over the maximum: expected 429 with a reason, got $code"
fi
# Let the held runs end (stop is US2); a shorter reply keeps the wait small.
for id in "${held[@]:-}"; do [ -n "$id" ] && wait_final "$id" >/dev/null; done
mock_reset

# --- scenario 12: revoked credential (edge cases) ---------------------------------------------
echo "== Scenario 12: revoked credential"
curl -fsS -X POST "$mock/_mock/fail" -H 'content-type: application/json' \
  --data '{"count":5,"status":401}' >/dev/null
read -r code body < <(start_run "e2e revoked credential")
if [ "$code" = 201 ]; then
  id="$(jq -r .id "$body")"
  final="$(wait_final "$id")"
  check "run ends in state failed" test "$final" = failed
  reason="$(curl -fsS "$api/v1/runs/$id" | jq -r '.failureReason // empty')"
  # shellcheck disable=SC2016
  check "failure reason tells the user to renew the credential" \
    bash -c 'printf "%s" "$1" | grep -qi "renew"' _ "$reason"
else
  bad "start with revoked credential returned $code"
fi
mock_reset

# --- scenario 11: credential never leaks (FR-012, FR-013) -------------------------------------
echo "== Scenario 11: credential probe"
canary="$("${kn[@]}" get secret credential-broker-credential -o jsonpath='{.data.credential}' 2>/dev/null | base64 -d 2>/dev/null || true)"
if [ -z "$canary" ]; then
  bad "cannot read Secret credential-broker-credential in $ns (needed to search for the value)"
else
  printf '%s' "$canary" >"$tmp/canary"
  unset canary
  hits=0
  # Output of every run created by this script, through the public API.
  ids="$(curl -fsS "$api/v1/runs?limit=100" | jq -r '.items[].id')"
  for id in $ids; do
    { run_text "$id"; curl -fsS "$api/v1/runs/$id"; } | grep -qFf "$tmp/canary" && hits=$((hits + 1)) || true
  done
  check "0 credential hits in run output and run records" test "$hits" = 0
  # Logs of every pod in the namespace except the broker (the broker holds the value by design).
  loghits=0
  for pod in $("${kn[@]}" get pods -o name | grep -v credential-broker || true); do
    "${kn[@]}" logs "$pod" --all-containers --tail=-1 2>/dev/null | grep -qFf "$tmp/canary" && loghits=$((loghits + 1)) || true
  done
  check "0 credential hits in pod logs (broker excluded)" test "$loghits" = 0
  brokerhits=0
  for pod in $("${kn[@]}" get pods -o name | grep credential-broker || true); do
    "${kn[@]}" logs "$pod" --all-containers --tail=-1 2>/dev/null | grep -qFf "$tmp/canary" && brokerhits=$((brokerhits + 1)) || true
  done
  check "0 credential hits in broker logs" test "$brokerhits" = 0
  # The mock records request headers by design; the credential MUST appear there only as the
  # broker's upstream credential, never as a run token. Only count requests, never print headers.
  reqs="$(curl -fsS "$mock/_mock/requests" | jq 'length')"
  check "mock model received requests through the broker" test "$reqs" -gt 0
  rm -f "$tmp/canary"
fi
if [ -n "${PROBE_CLUSTER_CONTEXT:-}" ]; then
  echo "Running the cluster credential probe test (PROBE_CLUSTER_CONTEXT is set)."
  check "cluster credential probe test" \
    cargo test --manifest-path "$(dirname "$0")/../../services/credential-broker/Cargo.toml" \
      --test credential_probe cluster_probe_finds_no_credential -- --ignored
else
  echo "SKIP  cluster credential probe test: set PROBE_CLUSTER_CONTEXT to run it."
fi

# --- negative access check (FR-017) -----------------------------------------------------------
echo "== Negative access check"
for svc in control-api ui; do
  type="$("${kn[@]}" get svc "$svc" -o jsonpath='{.spec.type}')"
  check "service $svc is ClusterIP (no NodePort or LoadBalancer)" test "$type" = ClusterIP
done
routes="$("${kn[@]}" get ingress,ingressroute.traefik.io,ingressroute.traefik.containo.us -o json 2>/dev/null \
  | jq -r '[.items[] | tostring | select(test("control-api|\"ui\""))] | length' 2>/dev/null || echo 0)"
if [ "${E2E_ALLOW_ROUTES:-0}" = 1 ]; then
  echo "SKIP  edge routes check: E2E_ALLOW_ROUTES=1 (test and prod route from the internal network)."
else
  check "no Ingress or IngressRoute exposes control-api or ui" test "${routes:-0}" = 0
fi
# A pod outside the namespace MUST NOT reach the API or the UI (NetworkPolicy).
for target in "control-api.$ns.svc.cluster.local:8080" "ui.$ns.svc.cluster.local:8080"; do
  if "${kc[@]}" -n "$other_ns" run "$probe_pod" --rm -i --restart=Never --image="$probe_image" \
       --command -- curl -sS --max-time 5 -o /dev/null "http://$target/" >/dev/null 2>&1; then
    bad "pod in namespace $other_ns reached $target"
  else
    ok "pod in namespace $other_ns cannot reach $target"
  fi
  "${kc[@]}" -n "$other_ns" delete pod "$probe_pod" --ignore-not-found --wait=false >/dev/null 2>&1 || true
done

echo
echo "Result: $passed passed, $failed failed."
[ "$failed" = 0 ]
