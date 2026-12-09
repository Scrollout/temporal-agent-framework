#!/usr/bin/env bash
# End-to-end checks for US4 (T080) against a deployed stack with the mock model.
# Scenario 8 (specs/001-tracer-bullet/quickstart.md): restart the agent-runtime worker during a
# run → the run reaches a final state; no lost or repeated text (US4, FR-010).
# The CLI starts a long, slow answer (`cli run`) and a second CLI client follows it
# (`cli follow`). During the stream the script restarts the worker, once per restart mode:
#   kill     `kubectl delete pod --grace-period=0 --force` of the worker pods (a crash). The
#            activity retry after the heartbeat timeout MUST reattach to the same sandbox pod.
#   delete   `kubectl delete pod` of the worker pods (SIGTERM, selected by label)
#   rollout  `kubectl rollout restart` of the agent-runtime Deployment
# On SIGTERM the worker waits for its running activities (cmd/worker/main.rs), up to the pod
# grace period. So after `delete` or `rollout` the run can end on the old worker or on a retry.
# In each mode: one sandbox pod `run-<id>` (one UID), and the output has no lost or repeated
# text. curl checks the stored output and state.
# Scenario 9 (reload the UI) is apps/ui/tests/e2e/reconnect.spec.ts.
#
# Prerequisites:
#   - Stack deployed with the dev (or test) overlays; credential-broker upstream = mock-model.
#   - The kubectl context of that cluster, given explicitly (--context or E2E_KUBE_CONTEXT).
#     The script never uses the current context, so it cannot check the wrong cluster.
#   - Rights to delete pods and restart the agent-runtime Deployment in the services namespace.
#   - cargo (to build apps/cli), unless E2E_CLI_BIN names a built binary.
#   - The mock model is test-only. Never run this against prod.
#
# Usage: tools/e2e/us4_durability.sh --context <ctx> [--namespace <ns>]
# Env (optional unless noted):
#   E2E_KUBE_CONTEXT     kubectl context (required if --context is not given; no default)
#   E2E_NAMESPACE        namespace of the services (default: agents)
#   E2E_API_URL          control-api URL (default: port-forward to svc/control-api)
#   E2E_MOCK_URL         mock-model URL (default: port-forward to svc/mock-model:8089)
#   E2E_CLI_BIN          CLI binary (default: build apps/cli with cargo, use target/debug/cli)
#   E2E_RUN_TIMEOUT_S    seconds to wait for a state or for output (default: 60)
#   E2E_RESTART_TIMEOUT_S  seconds to wait for the final state after a restart (default: 180).
#                        The retry starts after the activity heartbeat timeout (30 s, run.rs).
#   E2E_RESTART_MODES    restart modes to run, in order (default: "kill delete rollout")
#   E2E_SANDBOX_NS       namespace of the sandbox pods (default: agents-sandbox)
#   E2E_PLATFORM_NS      namespace of Temporal (default: platform)
# jq programs use $names in single quotes on purpose (jq variables, not shell ones).
# shellcheck disable=SC2016
set -euo pipefail

ctx="${E2E_KUBE_CONTEXT:-}"
ns="${E2E_NAMESPACE:-agents}"
while [ $# -gt 0 ]; do
  case "$1" in
    --context) ctx="${2:?--context needs a value}"; shift 2 ;;
    --namespace) ns="${2:?--namespace needs a value}"; shift 2 ;;
    -h|--help) sed -n '2,38p' "$0"; exit 0 ;;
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
restart_timeout_s="${E2E_RESTART_TIMEOUT_S:-180}"
modes="${E2E_RESTART_MODES:-kill delete rollout}"
sandbox_ns="${E2E_SANDBOX_NS:-agents-sandbox}"
platform_ns="${E2E_PLATFORM_NS:-platform}"
worker_label="app.kubernetes.io/name=agent-runtime"
repo="$(cd "$(dirname "$0")/../.." && pwd)"
tmp="$(mktemp -d)"
pids=()

for mode in $modes; do
  case "$mode" in
    kill|delete|rollout) ;;
    *) echo "Unknown restart mode in E2E_RESTART_MODES: $mode (use kill, delete, rollout)" >&2; exit 2 ;;
  esac
done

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
rc_of() { cat "$tmp/$1.rc" 2>/dev/null; }
jqt() { jq -e "$@" >/dev/null; } # jqt <jq args...>: true if the jq program yields true
# The .out file is written when the CLI ends; while it runs, read the .ts file without times.
live_out() { cut -d' ' -f2- "$tmp/$1.ts" 2>/dev/null || true; }
chunk_text() { jq -rj 'select(.type == "chunk") | .text' "$tmp/$1.out"; }
last_line() { tail -n 1 "$tmp/$1.out"; }

chunks_exact() { # chunks_exact <name> <n>: chunk seq values are exactly 1..n, in order, each once
  jq -s -e --argjson n "$2" '[.[] | select(.type == "chunk") | .seq] == [range(1; $n + 1)]' \
    "$tmp/$1.out" >/dev/null
}

wait_file_line() { # wait_file_line <file> <pattern>: true once a line of <file> matches
  for _ in $(seq 1 "$((timeout_s * 2))"); do
    grep -q -- "$2" "$1" 2>/dev/null && return 0
    sleep 0.5
  done
  return 1
}

wait_pid() { # wait_pid <pid> <seconds>: true once the process ended
  for _ in $(seq 1 "$(($2 * 2))"); do
    kill -0 "$1" 2>/dev/null || return 0
    sleep 0.5
  done
  return 1
}

# --- helpers over the control-api -------------------------------------------------------------

run_state() { curl -fsS "$api/v1/runs/$1" | jq -r '.state'; }

wait_state_for() { # wait_state_for <seconds> <id> <state...> -> prints the state reached, or "timeout"
  local secs="$1" id="$2" s want; shift 2
  for _ in $(seq 1 "$((secs * 2))"); do
    s="$(run_state "$id" 2>/dev/null || true)"
    for want in "$@"; do [ "$s" = "$want" ] && { echo "$s"; return 0; }; done
    sleep 0.5
  done
  echo timeout
}

output_json() { curl -fsS "$api/v1/runs/$1/output"; }
run_text() { output_json "$1" | jq -r '[.items[].text] | join("")'; }
chunk_count() { output_json "$1" 2>/dev/null | jq -r '.items | length' 2>/dev/null || echo 0; }

wait_chunks() { # wait_chunks <id> <n>: true once the stored output has at least n chunks
  for _ in $(seq 1 "$((timeout_s * 2))"); do
    [ "$(chunk_count "$1")" -ge "$2" ] && return 0
    sleep 0.5
  done
  return 1
}

seqs_exact() { # seqs_exact <id> <n>: stored seq values are exactly 1..n, in order, each once
  output_json "$1" | jq -e --argjson n "$2" '[.items[].seq] == [range(1; $n + 1)]' >/dev/null
}

# --- helpers over the cluster -----------------------------------------------------------------

sandbox_uid() { # sandbox_uid <run-id> -> UID of the pod run-<id>, or empty
  "${kc[@]}" -n "$sandbox_ns" get pod "run-$1" -o jsonpath='{.metadata.uid}' 2>/dev/null || true
}

wait_sandbox_uid() { # wait_sandbox_uid <run-id> -> prints the UID once the pod exists
  local uid
  for _ in $(seq 1 "$((timeout_s * 2))"); do
    uid="$(sandbox_uid "$1")"
    [ -n "$uid" ] && { echo "$uid"; return 0; }
    sleep 0.5
  done
  return 1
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

execute_attempt() { # execute_attempt <run-id> -> attempt of the executeInSandbox start that ended
  "${kc[@]}" -n "$platform_ns" exec deploy/temporal-admintools -- \
    temporal workflow show --workflow-id "run-$1" --output json 2>/dev/null \
    | jq -r '[.events[] | select(.activityTaskScheduledEventAttributes.activityType.name == "executeInSandbox") | .eventId] as $sched
      | [.events[] | .activityTaskStartedEventAttributes | select(. != null)
        | select(.scheduledEventId as $s | $sched | index($s)) | .attempt] | max // 0' 2>/dev/null \
    || echo 0
}

worker_pods() { # names of the agent-runtime worker pods, sorted
  "${kn[@]}" get pods -l "$worker_label" -o jsonpath='{range .items[*]}{.metadata.name}{"\n"}{end}' | sort
}

worker_ready() { # the agent-runtime Deployment has all its replicas updated and ready
  "${kn[@]}" rollout status deploy/agent-runtime --timeout="${timeout_s}s" >/dev/null 2>&1 || return 1
  local want ready
  want="$("${kn[@]}" get deploy agent-runtime -o jsonpath='{.spec.replicas}')"
  ready="$("${kn[@]}" get deploy agent-runtime -o jsonpath='{.status.readyReplicas}')"
  [ -n "$want" ] && [ "$want" -ge 1 ] && [ "${ready:-0}" = "$want" ]
}

old_workers_gone() { # old_workers_gone <file with names>: none of the named pods exists
  local p
  while IFS= read -r p; do
    [ -n "$p" ] || continue
    "${kn[@]}" wait --for=delete "pod/$p" --timeout="${timeout_s}s" >/dev/null 2>&1 </dev/null || return 1
  done <"$1"
}

new_worker_ready() { # new_worker_ready <file with old names>: a worker pod not in the file is
  # ready (waits up to the run timeout)
  local p
  for _ in $(seq 1 "$((timeout_s * 2))"); do
    for p in $(worker_pods); do
      grep -qxF "$p" "$1" && continue
      [ "$("${kn[@]}" get pod "$p" -o jsonpath='{.status.conditions[?(@.type=="Ready")].status}')" = True ] \
        && return 0
    done
    sleep 0.5
  done
  return 1
}

mock_reset() { curl -fsS -X DELETE "$mock/_mock/behavior" >/dev/null; }
mock_reply() { # mock_reply <text> <chunks> <delay-ms>
  curl -fsS -X POST "$mock/_mock/reply" -H 'content-type: application/json' \
    --data "$(jq -cn --arg t "$1" --argjson c "$2" --argjson d "$3" '{text:$t,chunks:$c,chunkDelayMs:$d}')" >/dev/null
}
model_calls() { # number of POST /v1/messages requests the mock model recorded
  curl -fsS "$mock/_mock/requests" \
    | jq '[.. | objects | select(.method? == "POST" and .path? == "/v1/messages")] | length'
}

echo "Stack: api=$api mock=$mock namespace=$ns modes=$modes"
check "control-api answers" test "$(curl -s -o /dev/null -w '%{http_code}' "$api/v1/runs/00000000-0000-0000-0000-000000000000")" = 404
check "mock model is healthy" curl -fsS -o /dev/null "$mock/healthz"
check "agent-runtime Deployment is ready before the restarts" worker_ready
mock_reset

# --- scenario 8: restart the worker during a run (US4, FR-010) --------------------------------
# One word per chunk (the mock model splits the text into `parts` chunks), no trailing space.
# About 27 s of answer: the runner ends a model request after 40 s (MAX_TOTAL_MS in
# services/agent-runtime/runner/src/model.ts). The retry starts after the heartbeat timeout
# (30 s), so the runner can finish while no worker forwards; the retry then forwards the rest.
parts=30
delay_ms=900
answer="$(for i in $(seq 1 "$parts"); do printf 'p%02d ' "$i"; done)"
answer="${answer% }"

scenario8() { # scenario8 <mode>
  local mode="$1" name="s8$1" id uid at_restart attempt state_after run_pid fol_pid watch_pid
  echo "== Scenario 8 ($mode): restart the agent-runtime worker during a run"
  mock_reset
  mock_reply "$answer" "$parts" "$delay_ms"
  curl -fsS -X DELETE "$mock/_mock/requests" >/dev/null

  cli_cap "$name-run" --output json run "e2e us4 restart $mode" &
  run_pid=$!
  pids+=("$run_pid")
  if ! wait_file_line "$tmp/$name-run.ts" '"type":"run"'; then
    bad "cli run printed no started run"
    return
  fi
  id="$(live_out "$name-run" | jq -r 'select(.type == "run") | .id' | head -n 1)"
  echo "$id" >>"$tmp/run-ids"
  echo "run $id"

  # A second client follows the run through the restart (FR-007a).
  cli_cap "$name-fol" --output json follow "$id" &
  fol_pid=$!
  pids+=("$fol_pid")

  if ! uid="$(wait_sandbox_uid "$id")"; then
    bad "sandbox pod run-$id was not created"
    return
  fi
  ok "sandbox pod run-$id exists (uid $uid)"
  # Record each UID of run-<id> until the pod is gone: a second pod shows as a second UID.
  ( while true; do sandbox_uid "$id"; echo; sleep 0.5; done ) >"$tmp/$name-uids" 2>/dev/null &
  watch_pid=$!
  pids+=("$watch_pid")

  check "run streams some output before the restart (3 chunks)" wait_chunks "$id" 3
  check "cli follow streams a chunk before the restart" wait_file_line "$tmp/$name-fol.ts" '"type":"chunk"'
  check "run is running before the restart" test "$(run_state "$id")" = running

  worker_pods >"$tmp/$name-old-workers"
  at_restart="$(chunk_count "$id")"
  echo "restart ($mode) at $at_restart of $parts chunks; old workers: $(tr '\n' ' ' <"$tmp/$name-old-workers")"
  case "$mode" in
    kill) "${kn[@]}" delete pod -l "$worker_label" --grace-period=0 --force --wait=false >/dev/null 2>&1 ;;
    delete) "${kn[@]}" delete pod -l "$worker_label" --wait=false >/dev/null ;;
    rollout) "${kn[@]}" rollout restart deploy/agent-runtime >/dev/null ;;
  esac
  check "old worker pods are gone" old_workers_gone "$tmp/$name-old-workers"
  check "a new worker pod is ready" new_worker_ready "$tmp/$name-old-workers"
  state_after="$(run_state "$id")"
  if [ "$mode" = kill ] || [ "$state_after" = running ]; then
    check "run did not end at the restart (still running)" test "$state_after" = running
    check "sandbox pod run-$id survives the worker restart (same uid)" test "$(sandbox_uid "$id")" = "$uid"
  else
    echo "info  the old worker finished the activity before it stopped (state $state_after)"
  fi

  check "run reaches the final state completed (within ${restart_timeout_s} s)" \
    test "$(wait_state_for "$restart_timeout_s" "$id" completed failed stopped)" = completed
  check "output grew after the restart: the retry reattached and forwarded the rest" \
    test "$(chunk_count "$id")" -gt "$at_restart"
  check "API: stored output equals the whole answer (no lost or repeated text)" \
    test "$(run_text "$id")" = "$answer"
  check "API: stored seq values are 1..$parts, each once" seqs_exact "$id" "$parts"

  check "cli run ends after the final state" wait_pid "$run_pid" "$timeout_s"
  check "cli follow ends after the final state" wait_pid "$fol_pid" "$timeout_s"
  wait "$run_pid" 2>/dev/null || true
  wait "$fol_pid" 2>/dev/null || true
  for c in run fol; do
    check "cli $c exits 0" test "$(rc_of "$name-$c")" = 0
    check "cli $c ends with state completed" \
      jqt '.type == "state" and .state == "completed"' <<<"$(last_line "$name-$c")"
    check "cli $c printed chunk seq 1..$parts, each once" chunks_exact "$name-$c" "$parts"
    check "cli $c printed the whole answer exactly once" test "$(chunk_text "$name-$c")" = "$answer"
  done

  check "mock model got one request: the retry did not call the model again" \
    test "$(model_calls)" = 1
  check "sandbox pod of the completed run is deleted" pod_gone "$id"
  kill "$watch_pid" 2>/dev/null || true
  wait "$watch_pid" 2>/dev/null || true
  check "one sandbox pod for the whole run (one uid seen: $(grep -c . "$tmp/$name-uids" || true) samples)" \
    test "$(grep . "$tmp/$name-uids" | sort -u | tr '\n' ' ')" = "$uid "
  check "workflow of the run is closed" workflow_closed "$id"
  attempt="$(execute_attempt "$id")"
  if [ "$mode" = kill ]; then
    check "executeInSandbox ended on a retry (attempt $attempt >= 2)" test "${attempt:-0}" -ge 2
  else
    echo "info  executeInSandbox ended on attempt $attempt"
  fi
  check "agent-runtime Deployment is ready again" worker_ready
  mock_reset
}

for mode in $modes; do scenario8 "$mode"; done

# --- every run of this script left no sandbox pod (SC-008, constitution VI) ---------------
echo "== Sandbox pods after the runs"
for id in $(sort -u "$tmp/run-ids" 2>/dev/null || true); do
  check "run $id reached a final state" \
    test "$(wait_state_for "$timeout_s" "$id" completed failed stopped)" != timeout
done
left=0
for id in $(sort -u "$tmp/run-ids" 2>/dev/null || true); do pod_gone "$id" || left=$((left + 1)); done
check "no run-<id> sandbox pod remains for any run created by this script" test "$left" = 0
check "agent-runtime Deployment is ready at the end" worker_ready

echo
echo "Result: $passed passed, $failed failed."
[ "$failed" = 0 ]
