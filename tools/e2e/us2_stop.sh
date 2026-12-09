#!/usr/bin/env bash
# End-to-end checks for US2 (T066) against a deployed stack with the mock model.
# Scenarios (specs/001-tracer-bullet/quickstart.md): 4 (stop a final run), and stop of a
# streaming run from the command line (FR-004, FR-005, FR-006, FR-008, T123).
# The CLI stops the streaming run (`cli stop <id>`); a `cli follow <id>` of the same run exits 2
# and prints no text after the stop. curl checks only the HTTP details (status codes, 404 Problem,
# stored output and state, idempotent POST /v1/runs/{id}/stop).
# Scenario 3 (stop in the UI) is apps/ui/tests/e2e/stop.spec.ts; scenario 7 is
# apps/ui/tests/e2e/cross_client.spec.ts. All CLI commands: tools/e2e/us3_cli.sh.
#
# Prerequisites:
#   - Stack deployed with the dev (or test) overlays; credential-broker upstream = mock-model.
#   - The kubectl context of that cluster, given explicitly (--context or E2E_KUBE_CONTEXT).
#     The script never uses the current context, so it cannot check the wrong cluster.
#   - cargo (to build apps/cli), unless E2E_CLI_BIN names a built binary.
#   - The mock model is test-only. Never run this against prod.
#
# Usage: tools/e2e/us2_stop.sh --context <ctx> [--namespace <ns>]
# Env (optional unless noted):
#   E2E_KUBE_CONTEXT   kubectl context (required if --context is not given; no default)
#   E2E_NAMESPACE      namespace of the services (default: agents)
#   E2E_API_URL        control-api URL (default: port-forward to svc/control-api)
#   E2E_MOCK_URL       mock-model URL (default: port-forward to svc/mock-model:8089)
#   E2E_CLI_BIN        CLI binary (default: build apps/cli with cargo, use target/debug/cli)
#   E2E_RUN_TIMEOUT_S  seconds to wait for a final state (default: 60)
#   E2E_QUIET_S        seconds to watch a stopped run for new output (default: 5)
#   E2E_SANDBOX_NS     namespace of the sandbox pods (default: agents-sandbox)
#   E2E_PLATFORM_NS    namespace of Temporal (default: platform)
# jq programs use $names in single quotes on purpose (jq variables, not shell ones).
# shellcheck disable=SC2016
set -euo pipefail

ctx="${E2E_KUBE_CONTEXT:-}"
ns="${E2E_NAMESPACE:-agents}"
while [ $# -gt 0 ]; do
  case "$1" in
    --context) ctx="${2:?--context needs a value}"; shift 2 ;;
    --namespace) ns="${2:?--namespace needs a value}"; shift 2 ;;
    -h|--help) sed -n '2,28p' "$0"; exit 0 ;;
    *) echo "Unknown argument: $1" >&2; exit 2 ;;
  esac
done

for tool in kubectl curl jq python3; do
  command -v "$tool" >/dev/null || { echo "Missing tool: $tool" >&2; exit 2; }
done

if [ -z "$ctx" ]; then
  echo "Give the kube context of the dev or test cluster: --context <ctx> or E2E_KUBE_CONTEXT." >&2
  echo "The current context is never used, so the script cannot check the wrong cluster." >&2
  exit 2
fi
kc=(kubectl --context "$ctx")
kn=("${kc[@]}" -n "$ns")

timeout_s="${E2E_RUN_TIMEOUT_S:-60}"
quiet_s="${E2E_QUIET_S:-5}"
sandbox_ns="${E2E_SANDBOX_NS:-agents-sandbox}"
platform_ns="${E2E_PLATFORM_NS:-platform}"
repo="$(cd "$(dirname "$0")/../.." && pwd)"
tmp="$(mktemp -d)"
pids=()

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
  if [ -n "${mock:-}" ]; then curl -fsS -X DELETE "$mock/_mock/behavior" >/dev/null 2>&1 || true; fi
  # Do not leave a long mock run holding a slot: stop every run this script started.
  for id in $(cat "$tmp/run-ids" 2>/dev/null || true); do
    curl -s -o /dev/null -X POST "${api:-}/v1/runs/$id/stop" 2>/dev/null || true
  done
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

# --- the CLI binary (same approach as tools/e2e/us3_cli.sh) ------------------------------------

cli_bin="${E2E_CLI_BIN:-}"
if [ -z "$cli_bin" ]; then
  command -v cargo >/dev/null || { echo "Missing tool: cargo (or set E2E_CLI_BIN)" >&2; exit 2; }
  echo "Building the CLI (apps/cli)."
  cargo build --quiet --manifest-path "$repo/apps/cli/Cargo.toml" >&2
  cli_bin="$repo/apps/cli/target/debug/cli"
fi
[ -x "$cli_bin" ] || { echo "The CLI binary is not executable: $cli_bin" >&2; exit 2; }

api="${E2E_API_URL:-}"; [ -n "$api" ] || api="$(forward control-api 8080)"
mock="${E2E_MOCK_URL:-}"; [ -n "$mock" ] || mock="$(forward mock-model 8089)"
api="${api%/}"; mock="${mock%/}"

# The API base URL comes only from configuration: here from the environment, as a user sets it.
export CONTROL_API_URL="$api"

# cli_cap <name> <cli args...>: runs the CLI. Writes $tmp/<name>.out (stdout), .ts (each stdout
# line with its arrival time in ms), .err (stderr), and .rc (exit code). Never fails.
cli_cap() {
  local name="$1"; shift
  local rc
  set +e
  "$cli_bin" "$@" 2>"$tmp/$name.err" \
    | while IFS= read -r line || [ -n "$line" ]; do printf '%s %s\n' "$(date +%s%3N)" "$line"; done \
      >"$tmp/$name.ts"
  # The exit code of the CLI, not of the time-stamp loop.
  rc="${PIPESTATUS[0]}"
  set -e
  cut -d' ' -f2- "$tmp/$name.ts" >"$tmp/$name.out"
  echo "$rc" >"$tmp/$name.rc"
}
rc_of() { cat "$tmp/$1.rc"; }
jqt() { jq -e "$@" >/dev/null; } # jqt <jq args...>: true if the jq program yields true
chunk_text() { jq -rj 'select(.type == "chunk") | .text' "$tmp/$1.out"; }
last_line() { tail -n 1 "$tmp/$1.out"; }

wait_file_line() { # wait_file_line <file> <pattern>: true once a line of <file> matches
  for _ in $(seq 1 "$((timeout_s * 2))"); do
    grep -q -- "$2" "$1" 2>/dev/null && return 0
    sleep 0.5
  done
  return 1
}

# --- helpers over the control-api -------------------------------------------------------------

start_run() { # start_run <prompt> -> prints "<http-status> <body-file>"
  local out="$tmp/start-$RANDOM.json" code
  code="$(curl -sS -o "$out" -w '%{http_code}' -X POST "$api/v1/runs" \
    -H 'content-type: application/json' \
    --data "$(jq -cn --arg p "$1" '{prompt:$p}')")"
  if [ "$code" = 201 ]; then jq -r .id "$out" >>"$tmp/run-ids"; fi
  echo "$code $out"
}

stop_run() { # stop_run <id> -> prints "<http-status> <body-file>"
  local out="$tmp/stop-$RANDOM.json" code
  code="$(curl -sS -o "$out" -w '%{http_code}' -X POST "$api/v1/runs/$1/stop")"
  echo "$code $out"
}

run_state() { curl -fsS "$api/v1/runs/$1" | jq -r '.state'; }

wait_state() { # wait_state <id> <state...> -> prints the state reached, or "timeout"
  local id="$1" s want; shift
  for _ in $(seq 1 "$((timeout_s * 2))"); do
    s="$(run_state "$id")"
    for want in "$@"; do [ "$s" = "$want" ] && { echo "$s"; return 0; }; done
    sleep 0.5
  done
  echo timeout
}

wait_final() { wait_state "$1" completed failed stopped; }

run_text() { # run_text <id> -> concatenated output text
  curl -fsS "$api/v1/runs/$1/output" | jq -r '[.items[].text] | join("")'
}

wait_text() { # wait_text <id>: true once the run has some output (waits up to the run timeout)
  for _ in $(seq 1 "$((timeout_s * 2))"); do
    [ -n "$(run_text "$1")" ] && return 0
    sleep 0.5
  done
  return 1
}

seq_no_gaps() { # seq_no_gaps <id>: output sequence numbers have no gaps
  curl -fsS "$api/v1/runs/$1/output" \
    | jq -e '[.items[].seq] as $s | ($s | length) == 0 or $s == [range($s[0]; $s[0] + ($s | length))]' >/dev/null
}

pod_gone() { # pod_gone <run-id>: true once the pod run-<id> does not exist (waits up to 60 s)
  local id="$1"
  for _ in $(seq 1 60); do
    if ! "${kc[@]}" -n "$sandbox_ns" get pod "run-$id" -o name >/dev/null 2>&1; then return 0; fi
    sleep 1
  done
  return 1
}

workflow_closed() { # workflow_closed <run-id>: the workflow run-<id> is closed (waits up to 60 s)
  local id="$1" status=""
  for _ in $(seq 1 60); do
    status="$("${kc[@]}" -n "$platform_ns" exec deploy/temporal-admintools -- \
      temporal workflow describe --workflow-id "run-$id" --output json 2>/dev/null \
      | jq -r '.workflowExecutionInfo.status // empty' 2>/dev/null || true)"
    case "$status" in
      *RUNNING*|"") sleep 1 ;;
      *COMPLETED*) return 0 ;;
      *) echo "workflow run-$id closed with status $status" >&2; return 1 ;;
    esac
  done
  echo "workflow run-$id did not close (status '${status:-unknown}')" >&2
  return 1
}

mock_reset() { curl -fsS -X DELETE "$mock/_mock/behavior" >/dev/null; }
mock_reply() { # mock_reply <text> <chunks> <delay-ms>
  curl -fsS -X POST "$mock/_mock/reply" -H 'content-type: application/json' \
    --data "$(jq -cn --arg t "$1" --argjson c "$2" --argjson d "$3" '{text:$t,chunks:$c,chunkDelayMs:$d}')" >/dev/null
}

echo "Stack: api=$api mock=$mock namespace=$ns"
check "control-api answers" test "$(curl -s -o /dev/null -w '%{http_code}' "$api/v1/runs/00000000-0000-0000-0000-000000000000")" = 404
check "mock model is healthy" curl -fsS -o /dev/null "$mock/healthz"
mock_reset

# --- stop of an unknown run -------------------------------------------------------------------
echo "== Stop an unknown run"
for id in 00000000-0000-0000-0000-000000000000 not-a-uuid; do
  read -r code body < <(stop_run "$id")
  if [ "$code" = 404 ] && [ -n "$(jq -r '.detail // .title // empty' "$body")" ]; then
    ok "stop of unknown run '$id' answers 404 with a message"
  else
    bad "stop of unknown run '$id': expected 404 with a message, got $code"
  fi
done

# --- scenario 4: stop a completed run (US2-2) --------------------------------------------------
echo "== Scenario 4: stop a completed run"
mock_reply "short answer that ends before the stop" 4 100
read -r code body < <(start_run "e2e us2 completed")
if [ "$code" = 201 ]; then
  id="$(jq -r .id "$body")"
  check "run completed" test "$(wait_final "$id")" = completed
  before="$(run_text "$id")"
  read -r code body < <(stop_run "$id")
  check "stop of a completed run answers 200" test "$code" = 200
  check "stop answer shows state completed" test "$(jq -r .state "$body")" = completed
  check "stored state stays completed" test "$(run_state "$id")" = completed
  check "output of the completed run is unchanged" test "$(run_text "$id")" = "$before"
  read -r code body < <(stop_run "$id")
  check "a second stop of the completed run also answers 200 completed" \
    test "$code" = 200 -a "$(jq -r .state "$body")" = completed
else
  bad "start of the run to complete returned $code"
fi
mock_reset

# --- stop a failed run: the state stays failed ------------------------------------------------
echo "== Stop a failed run"
curl -fsS -X POST "$mock/_mock/fail" -H 'content-type: application/json' \
  --data '{"count":5,"status":401}' >/dev/null
read -r code body < <(start_run "e2e us2 failed")
if [ "$code" = 201 ]; then
  id="$(jq -r .id "$body")"
  check "run failed" test "$(wait_final "$id")" = failed
  reason="$(curl -fsS "$api/v1/runs/$id" | jq -r '.failureReason // empty')"
  read -r code body < <(stop_run "$id")
  check "stop of a failed run answers 200 with state failed" \
    test "$code" = 200 -a "$(jq -r .state "$body")" = failed
  check "stored state stays failed" test "$(run_state "$id")" = failed
  check "failure reason is unchanged" \
    test "$(curl -fsS "$api/v1/runs/$id" | jq -r '.failureReason // empty')" = "$reason"
else
  bad "start of the run to fail returned $code"
fi
mock_reset

# --- stop a streaming run with the CLI (US2-1, FR-004, FR-005, FR-008) ------------------------
echo "== Stop a streaming run with the CLI"
# About 2 minutes of answer: the run still streams when the stop arrives.
long="$(for i in $(seq 1 120); do printf 'word%d ' "$i"; done)"
mock_reply "$long" 120 1000
read -r code body < <(start_run "e2e us2 stop while streaming")
if [ "$code" = 201 ]; then
  id="$(jq -r .id "$body")"
  check "run is running" test "$(wait_state "$id" running)" = running
  check "run streams some output before the stop" wait_text "$id"
  # A CLI client follows the run (FR-007a); then the CLI stops it (FR-004, FR-008).
  cli_cap fol --output json follow "$id" &
  fol_pid=$!
  pids+=("$fol_pid")
  check "cli follow streams a chunk of the running run" wait_file_line "$tmp/fol.ts" '"type":"chunk"'
  cli_cap stop --output json stop "$id"
  at_stop="$(run_text "$id")"
  check "cli stop exits 2" test "$(rc_of stop)" = 2
  check "cli stop prints the run with state stopped" \
    jqt --arg id "$id" '.id == $id and .state == "stopped"' "$tmp/stop.out"
  check "API: stored state is stopped" test "$(run_state "$id")" = stopped
  fol_done=0
  for _ in $(seq 1 "$((timeout_s * 2))"); do
    kill -0 "$fol_pid" 2>/dev/null || { fol_done=1; break; }
    sleep 0.5
  done
  wait "$fol_pid" 2>/dev/null || true
  check "cli follow ends after the stop (within ${timeout_s} s)" test "$fol_done" = 1
  check "cli follow of the same run exits 2" test "$(cat "$tmp/fol.rc" 2>/dev/null)" = 2
  check "cli follow ends with state stopped" \
    jqt '.type == "state" and .state == "stopped"' <<<"$(last_line fol)"
  sleep "$quiet_s"
  after="$(run_text "$id")"
  check "API: no new output after the stop ($quiet_s s)" test "$after" = "$at_stop"
  check "cli follow printed no text after the stop (its text equals the stored output)" \
    test "$(chunk_text fol)" = "$after"
  check "output so far stays (not empty)" test -n "$after"
  check "output is a prefix of the answer, not the whole answer" \
    test "$after" != "$long" -a "${long#"$after"}" != "$long"
  check "output sequence has no gaps" seq_no_gaps "$id"
  read -r code body < <(stop_run "$id")
  check "API: a second stop answers 200 stopped (idempotent)" \
    test "$code" = 200 -a "$(jq -r .state "$body")" = stopped
  check "sandbox pod of the stopped run is deleted" pod_gone "$id"
  check "workflow of the stopped run is closed" workflow_closed "$id"
  sleep 1
  check "state stays stopped after the workflow ends" test "$(run_state "$id")" = stopped
  check "output still unchanged after the workflow ends" test "$(run_text "$id")" = "$at_stop"
else
  bad "start of the long run returned $code"
fi

# --- stop a run right after the start, before the sandbox streams -----------------------------
echo "== Stop a run right after the start"
read -r code body < <(start_run "e2e us2 stop at once")
if [ "$code" = 201 ]; then
  id="$(jq -r .id "$body")"
  read -r code body < <(stop_run "$id")
  check "stop right after the start answers 200 stopped" \
    test "$code" = 200 -a "$(jq -r .state "$body")" = stopped
  sleep "$quiet_s"
  check "state stays stopped" test "$(run_state "$id")" = stopped
  check "sandbox pod of the early-stopped run is deleted" pod_gone "$id"
  check "workflow of the early-stopped run is closed" workflow_closed "$id"
else
  bad "start of the run to stop at once returned $code"
fi
mock_reset

# --- every run of this script left no sandbox pod (SC-008, constitution VI) ---------------
echo "== Sandbox pods after the runs"
left=0
for id in $(cat "$tmp/run-ids" 2>/dev/null || true); do pod_gone "$id" || left=$((left + 1)); done
check "no run-<id> sandbox pod remains for any run created by this script" test "$left" = 0

echo
echo "Result: $passed passed, $failed failed."
[ "$failed" = 0 ]
