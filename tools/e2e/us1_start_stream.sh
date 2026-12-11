#!/usr/bin/env bash
# End-to-end checks for US1 (T058) against a deployed stack with the mock model.
# Scenarios (specs/001-tracer-bullet/quickstart.md): 2, 10, 11, 12, plus two concurrent runs
# and a negative access check (FR-017).
# The script uses the HTTP API on purpose: it checks the status codes and bodies of the
# contract. US2 (us2_stop.sh) and US3 (us3_cli.sh) drive the CLI; us3_cli.sh repeats the US1
# path from the CLI only.
#
# Prerequisites:
#   - Stack deployed with the dev (or test) overlays; credential-broker upstream = mock-model.
#   - The kubectl context of that cluster, given explicitly (--context or E2E_KUBE_CONTEXT).
#     The script never uses the current context: the cluster probe changes the broker
#     credential and restarts deployments for its duration, then restores them.
#   - The mock model is test-only. Never run this against prod.
#
# Usage: tools/e2e/us1_start_stream.sh --context <ctx> [--namespace <ns>]
# Env (optional unless noted):
#   E2E_KUBE_CONTEXT   kubectl context (required if --context is not given; no default)
#   E2E_NAMESPACE      namespace of the services (default: agents)
#   E2E_API_URL        control-api URL (default: port-forward to svc/control-api)
#   E2E_UI_URL         UI URL (default: port-forward to svc/ui)
#   E2E_MOCK_URL       mock-model URL (default: port-forward to svc/mock-model:8089)
#   E2E_MAX_RUNS       configured maximum of running runs (default: read from ConfigMap, else 4)
#   E2E_OTHER_NS       namespace for the outside probe pod (default: default)
#   E2E_PROBE_IMAGE    image with curl for the outside probe (default: curlimages/curl:8.11.1)
#   E2E_RUN_TIMEOUT_S  seconds to wait for a final state (default: 60)
#   E2E_SANDBOX_NS     namespace of the sandbox pods (default: agents-sandbox)
#   E2E_PLATFORM_NS    namespace of Temporal and the collector (default: platform)
#   E2E_EDGE_HOST      host of the NodePort edges, e.g. 192.168.1.50 (default: first node InternalIP)
#   E2E_RUN_IDS_FILE   append the ID of each run this script starts to this file (verify:runtime, T056)
set -euo pipefail

ctx="${E2E_KUBE_CONTEXT:-}"
ns="${E2E_NAMESPACE:-agents}"
while [ $# -gt 0 ]; do
  case "$1" in
    --context) ctx="${2:?--context needs a value}"; shift 2 ;;
    --namespace) ns="${2:?--namespace needs a value}"; shift 2 ;;
    -h|--help) sed -n '2,30p' "$0"; exit 0 ;;
    *) echo "Unknown argument: $1" >&2; exit 2 ;;
  esac
done

for tool in kubectl curl jq; do
  command -v "$tool" >/dev/null || { echo "Missing tool: $tool" >&2; exit 2; }
done

if [ -z "$ctx" ]; then
  echo "Give the kube context of the dev or test cluster: --context <ctx> or E2E_KUBE_CONTEXT." >&2
  echo "The current context is never used, so the script cannot change the wrong cluster." >&2
  exit 2
fi
kc=(kubectl --context "$ctx")
kn=("${kc[@]}" -n "$ns")

other_ns="${E2E_OTHER_NS:-default}"
probe_image="${E2E_PROBE_IMAGE:-curlimages/curl:8.11.1}"
timeout_s="${E2E_RUN_TIMEOUT_S:-60}"
sandbox_ns="${E2E_SANDBOX_NS:-agents-sandbox}"
platform_ns="${E2E_PLATFORM_NS:-platform}"
tmp="$(mktemp -d)"
pids=()
probe_pod="e2e-outside-probe-$$"

# The port-forward PIDs go to a file: `forward` runs in `$(...)`, a subshell, so `pids+=` there
# would not reach cleanup().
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
  for p in "${pids[@]:-}"; do [ -n "$p" ] && kill "$p" 2>/dev/null || true; done
  "${kc[@]}" -n "$other_ns" delete pod "$probe_pod" --ignore-not-found --wait=false >/dev/null 2>&1 || true
  if [ -n "${mock:-}" ]; then curl -fsS -X DELETE "$mock/_mock/behavior" >/dev/null 2>&1 || true; fi
  # Last: the run stops above go through the port-forwards.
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
  echo "$!" >>"$tmp/pf-pids"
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

# The ConfigMap name has a content hash (T171): read it from the control-api Deployment.
api_cm="$("${kn[@]}" get deploy/control-api \
  -o jsonpath='{.spec.template.spec.containers[*].envFrom[*].configMapRef.name}' 2>/dev/null || true)"
api_cm_value() { # api_cm_value <key>: value from the control-api ConfigMap, empty if not found
  [ -n "$api_cm" ] || return 0
  "${kn[@]}" get configmap "$api_cm" -o jsonpath="{.data.$1}" 2>/dev/null || true
}

max_runs="${E2E_MAX_RUNS:-}"
[ -n "$max_runs" ] || max_runs="$(api_cm_value CONTROL_API_MAX_RUNNING_RUNS)"
max_runs="${max_runs:-4}"

max_prompt="${E2E_MAX_PROMPT_CHARS:-}"
[ -n "$max_prompt" ] || max_prompt="$(api_cm_value CONTROL_API_MAX_PROMPT_CHARS)"
max_prompt="${max_prompt:-20000}"

# --- helpers over the control-api -------------------------------------------------------------

start_run() { # start_run <prompt> -> prints "<http-status> <body-file>"
  local out="$tmp/start-$RANDOM.json" code
  code="$(curl -sS -o "$out" -w '%{http_code}' -X POST "$api/v1/runs" \
    -H 'content-type: application/json' \
    --data "$(jq -cn --arg p "$1" '{prompt:$p}')")"
  # Track the IDs of the runs this script creates: the credential checks read only these runs,
  # not every run in the list (GET /v1/runs), which can hold runs of other clients.
  if [ "$code" = 201 ]; then
    jq -r .id "$out" >>"$tmp/run-ids"
    if [ -n "${E2E_RUN_IDS_FILE:-}" ]; then jq -r .id "$out" >>"$E2E_RUN_IDS_FILE"; fi
  fi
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

pod_gone() { # pod_gone <run-id>: true once the pod run-<id> does not exist (waits up to 60 s)
  local id="$1"
  for _ in $(seq 1 60); do
    if ! "${kc[@]}" -n "$sandbox_ns" get pod "run-$id" -o name >/dev/null 2>&1; then return 0; fi
    sleep 1
  done
  return 1
}

mock_reset() { curl -fsS -X DELETE "$mock/_mock/behavior" >/dev/null; }

echo "Stack: api=$api ui=$ui mock=$mock namespace=$ns max_runs=$max_runs"
# Readiness: an unknown run id answers 404 when the service is up.
check "control-api answers" test "$(curl -s -o /dev/null -w '%{http_code}' "$api/v1/runs/00000000-0000-0000-0000-000000000000")" = 404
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
  check "sandbox pod of run A is deleted after the run ends" pod_gone "$id_a"
  check "sandbox pod of run B is deleted after the run ends" pod_gone "$id_b"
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

# --- a prompt of the maximum length reaches the sandbox pod (research R14) ----------------------
echo "== Maximum-length prompt ($max_prompt characters)"
curl -fsS -X POST "$mock/_mock/reply" -H 'content-type: application/json' \
  --data '{"text":"answer to the long prompt","chunks":8,"chunkDelayMs":1000}' >/dev/null
long_prompt="$(head -c "$max_prompt" /dev/zero | tr '\0' 'x')"
read -r code body < <(start_run "$long_prompt")
if [ "$code" = 201 ]; then
  id_long="$(jq -r .id "$body")"
  # The pod is deleted when the run ends: read RUN_PROMPT while the run is running.
  prompt_len=0
  for _ in $(seq 1 90); do
    prompt_len="$("${kc[@]}" -n "$sandbox_ns" get pod "run-$id_long" \
      -o jsonpath='{.spec.containers[0].env[?(@.name=="RUN_PROMPT")].value}' 2>/dev/null | wc -c | tr -d ' ')"
    [ "$prompt_len" -gt 0 ] && break
    sleep 1
  done
  check "sandbox pod started with the full prompt in RUN_PROMPT ($max_prompt characters)" test "$prompt_len" = "$max_prompt"
  check "maximum-length run completed" test "$(wait_final "$id_long")" = completed
  check "sandbox pod of the maximum-length run is deleted" pod_gone "$id_long"
else
  bad "start with a prompt of $max_prompt characters returned $code"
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
gone=1
for id in "${held[@]:-}"; do [ -n "$id" ] && { pod_gone "$id" || gone=0; }; done
check "no sandbox pod remains after the held runs ended" test "$gone" = 1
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
  ids="$(cat "$tmp/run-ids" 2>/dev/null || true)"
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
  # Sandbox pods are deleted when a run ends: follow the log of one more run while it runs.
  curl -fsS -X POST "$mock/_mock/reply" -H 'content-type: application/json' \
    --data '{"text":"canary search run","chunks":6,"chunkDelayMs":1000}' >/dev/null
  read -r code body < <(start_run "e2e canary search")
  if [ "$code" = 201 ]; then
    id_canary="$(jq -r .id "$body")"
    for _ in $(seq 1 90); do
      "${kc[@]}" -n "$sandbox_ns" get pod "run-$id_canary" -o name >/dev/null 2>&1 && break
      sleep 1
    done
    # Retry until the container runs; `logs -f` ends when the pod ends.
    for _ in $(seq 1 60); do
      "${kc[@]}" -n "$sandbox_ns" logs -f "run-$id_canary" --all-containers >"$tmp/sandbox.log" 2>/dev/null && [ -s "$tmp/sandbox.log" ] && break
      sleep 1
    done
    wait_final "$id_canary" >/dev/null
    check "sandbox pod log of a run was captured" test -s "$tmp/sandbox.log"
    # shellcheck disable=SC2016
    check "0 credential hits in the sandbox pod log" bash -c '! grep -qFf "$1" "$2"' _ "$tmp/canary" "$tmp/sandbox.log"
  else
    bad "start of the canary search run returned $code"
  fi
  mock_reset
  # Logs of sandbox pods that still exist (e.g. a stuck pod).
  sbhits=0
  for pod in $("${kc[@]}" -n "$sandbox_ns" get pods -o name 2>/dev/null || true); do
    "${kc[@]}" -n "$sandbox_ns" logs "$pod" --all-containers --tail=-1 2>/dev/null | grep -qFf "$tmp/canary" && sbhits=$((sbhits + 1)) || true
  done
  check "0 credential hits in remaining sandbox pod logs" test "$sbhits" = 0
  # Workflow history of every run created by this script (activity inputs and results).
  whits=0
  wfail=0
  for id in $(cat "$tmp/run-ids" 2>/dev/null || true); do
    if hist="$("${kc[@]}" -n "$platform_ns" exec deploy/temporal-admintools -- \
         temporal workflow show --workflow-id "run-$id" --output json 2>"$tmp/wf.err")" && [ -n "$hist" ]; then
      printf '%s' "$hist" | grep -qFf "$tmp/canary" && whits=$((whits + 1)) || true
    else
      wfail=$((wfail + 1)); echo "workflow history of run-$id not readable: $(cat "$tmp/wf.err")" >&2
    fi
  done
  check "workflow history of every run was read" test "$wfail" = 0
  check "0 credential hits in workflow history" test "$whits" = 0
  # The mock records request headers by design; the credential MUST appear there only as the
  # broker's upstream credential, never as a run token. Only count requests, never print headers.
  reqs="$(curl -fsS "$mock/_mock/requests" | jq 'length')"
  check "mock model received requests through the broker" test "$reqs" -gt 0
  rm -f "$tmp/canary"
fi
# The cluster credential probe runs by default (dev and test). It fails, never skips, if it cannot
# run. It sets a random canary as the broker credential and puts the runner in probe mode, then
# restores both. Needs cargo and node. It uses the same kube context as the rest of the script.
echo "Running the cluster credential probe test."
check "cluster credential probe test" env PROBE_CLUSTER_CONTEXT="$ctx" SQLX_OFFLINE=true \
  cargo test --manifest-path "$(dirname "$0")/../../services/credential-broker/Cargo.toml" \
    --test credential_probe cluster_probe_finds_no_credential -- --ignored --nocapture

# --- negative access check (FR-017) -----------------------------------------------------------
echo "== Negative access check"
for svc in control-api ui; do
  type="$("${kn[@]}" get svc "$svc" -o jsonpath='{.spec.type}')"
  check "service $svc is ClusterIP (no NodePort or LoadBalancer)" test "$type" = ClusterIP
done
# The ingest API (/internal/v1) has its own port with no edge (T190, FR-017). The public port
# answers 404 for it, not 401: the route does not exist there, so no edge of that port reaches it.
# A probe without a credential is enough; it can never write data.
ingest_probe() { # ingest_probe <base-url> -> prints the HTTP status of an ingest call
  curl -s -o /dev/null -w '%{http_code}' --max-time 10 -X POST \
    -H 'content-type: application/json' --data '{"state":"completed"}' \
    "$1/internal/v1/runs/00000000-0000-0000-0000-000000000000/state" || true
}
check "the public port of control-api does not serve /internal/v1 (404)" \
  test "$(ingest_probe "$api")" = 404
# Every NodePort or LoadBalancer Service of control-api (e.g. control-api-edge in test) is an edge.
# It must target the public port only, and /internal/v1 through it must answer 404.
edges="$("${kn[@]}" get svc -o json | jq -c '[.items[]
  | select(.spec.selector["app.kubernetes.io/name"] == "control-api")
  | select(.spec.type == "NodePort" or .spec.type == "LoadBalancer")
  | {name: .metadata.name, ports: [.spec.ports[] | {target: (.targetPort | tostring), node: .nodePort}]}]')"
if [ "$(jq 'length' <<<"$edges")" = 0 ]; then
  echo "SKIP  control-api edge Service check: none in namespace $ns (dev uses port-forward)."
else
  edge_host="${E2E_EDGE_HOST:-}"
  [ -n "$edge_host" ] || edge_host="$("${kc[@]}" get nodes \
    -o jsonpath='{.items[0].status.addresses[?(@.type=="InternalIP")].address}')"
  while read -r edge; do
    name="$(jq -r .name <<<"$edge")"
    check "edge $name targets only the public port of control-api (8080 or http)" \
      test "$(jq '[.ports[].target | select(. != "8080" and . != "http")] | length' <<<"$edge")" = 0
    for node_port in $(jq -r '.ports[].node // empty' <<<"$edge"); do
      check "/internal/v1 through edge $name ($edge_host:$node_port) answers 404" \
        test "$(ingest_probe "http://$edge_host:$node_port")" = 404
    done
  done < <(jq -c '.[]' <<<"$edges")
fi
# Count Ingress and IngressRoute objects that point at control-api or ui. Each kind is queried
# alone. A missing CRD counts as zero routes for that kind. Any other kubectl error fails the check.
count_routes() { # count_routes <kind> -> prints the count; returns 1 on an unexpected error
  local kind="$1" out err
  if ! out="$("${kn[@]}" get "$kind" -o json 2>"$tmp/routes.err")"; then
    err="$(cat "$tmp/routes.err")"
    case "$err" in
      *"doesn't have a resource type"*|*"no matches for kind"*)
        echo 0; return 0 ;;
    esac
    echo "kubectl get $kind failed: $err" >&2
    return 1
  fi
  printf '%s' "$out" | jq -r '[.items[] | tostring | select(test("control-api|\"ui\""))] | length'
}
if [ "${E2E_ALLOW_ROUTES:-0}" = 1 ]; then
  echo "SKIP  edge routes check: E2E_ALLOW_ROUTES=1 (test and prod route from the internal network)."
else
  routes_ok=1
  routes=0
  for kind in ingress ingressroute.traefik.io ingressroute.traefik.containo.us; do
    if n="$(count_routes "$kind")"; then routes=$((routes + n)); else routes_ok=0; fi
  done
  if [ "$routes_ok" = 1 ]; then
    check "no Ingress or IngressRoute exposes control-api or ui" test "$routes" = 0
  else
    bad "edge routes check: a kubectl query failed (see the message above)"
  fi
fi

# A pod outside the namespace cannot reach the API or the UI (NetworkPolicy). Fail closed:
# the check passes only if the pod ran, the positive control (DNS lookup of the service name
# from the same pod and image) worked, and curl failed at connect: exit 28 (timeout, a DROP
# policy) or exit 7 (refused, a REJECT policy; k3s kube-router rejects). The services answer
# in-namespace (checked above), so exit 7 here comes from the policy. Any other exit fails,
# e.g. 0 (reached), 6 (DNS failure), or an HTTP answer.
probe_outside() { # probe_outside <host> <port>; returns 0 only on a proven block
  local host="$1" port="$2" phase="" logs rc_ctrl rc_curl
  "${kc[@]}" -n "$other_ns" delete pod "$probe_pod" --ignore-not-found --wait=true >/dev/null 2>&1 || true
  if ! "${kc[@]}" -n "$other_ns" run "$probe_pod" --restart=Never --image="$probe_image" \
       --command -- sh -c "nslookup $host >/dev/null 2>&1; echo CTRL=\$?; curl -sS --max-time 5 -o /dev/null http://$host:$port/ >/dev/null 2>&1; echo CURL=\$?" \
       >/dev/null 2>"$tmp/probe.err"; then
    echo "probe pod did not start: $(cat "$tmp/probe.err")" >&2
    return 1
  fi
  for _ in $(seq 1 90); do
    phase="$("${kc[@]}" -n "$other_ns" get pod "$probe_pod" -o jsonpath='{.status.phase}' 2>/dev/null || true)"
    case "$phase" in Succeeded|Failed) break ;; esac
    sleep 1
  done
  case "$phase" in
    Succeeded) ;;
    *) echo "probe pod did not finish (phase '${phase:-unknown}'): image pull or start error" >&2; return 1 ;;
  esac
  logs="$("${kc[@]}" -n "$other_ns" logs "$probe_pod" 2>/dev/null || true)"
  rc_ctrl="$(printf '%s\n' "$logs" | sed -n 's/^CTRL=//p' | tail -1)"
  rc_curl="$(printf '%s\n' "$logs" | sed -n 's/^CURL=//p' | tail -1)"
  if [ "$rc_ctrl" != 0 ]; then
    echo "positive control failed for $host (DNS lookup exit '${rc_ctrl:-none}')" >&2
    return 1
  fi
  if [ "$rc_curl" != 28 ] && [ "$rc_curl" != 7 ]; then
    echo "expected curl exit 28 (timeout) or 7 (refused) for $host:$port, got '${rc_curl:-none}'" >&2
    return 1
  fi
  return 0
}
for target in "control-api.$ns.svc.cluster.local:8080" "ui.$ns.svc.cluster.local:8080"; do
  if probe_outside "${target%:*}" "${target##*:}"; then
    ok "pod in namespace $other_ns cannot reach $target (connect blocked after a working DNS lookup)"
  else
    bad "pod in namespace $other_ns: blocked access to $target is not proven"
  fi
  "${kc[@]}" -n "$other_ns" delete pod "$probe_pod" --ignore-not-found --wait=false >/dev/null 2>&1 || true
done

# --- every run of this script left no sandbox pod (SC-008, constitution VI) ---------------
echo "== Sandbox pods after the runs"
left=0
for id in $(cat "$tmp/run-ids" 2>/dev/null || true); do pod_gone "$id" || left=$((left + 1)); done
check "no run-<id> sandbox pod remains for any run created by this script" test "$left" = 0

echo
echo "Result: $passed passed, $failed failed."
[ "$failed" = 0 ]
