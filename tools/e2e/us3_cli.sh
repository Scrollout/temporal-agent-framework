#!/usr/bin/env bash
# End-to-end checks for US3 (T073) against a deployed stack with the mock model.
# Scenario 5 (specs/001-tracer-bullet/quickstart.md): `cli run "<prompt>" --output json` prints
# JSON lines and exits 0 (US3, FR-009). The script also drives the other CLI commands of
# contracts/internal-contracts.md §5 (list, follow, get, stop) and their exit codes, and the
# US1 and US2 paths from the CLI only (US3 independent test). It uses curl only for checks the
# CLI cannot show (the stored output after a stop, the list page by the API, that an empty
# prompt creates no run).
# Scenarios 6 and 7 (CLI with the UI) are apps/ui/tests/e2e/cross_client.spec.ts.
#
# Prerequisites:
#   - Stack deployed with the dev (or test) overlays; credential-broker upstream = mock-model.
#   - The kubectl context of that cluster, given explicitly (--context or E2E_KUBE_CONTEXT).
#     The script never uses the current context, so it cannot check the wrong cluster.
#   - cargo (to build apps/cli), unless E2E_CLI_BIN names a built binary.
#   - The mock model is test-only. Never run this against prod.
#
# Usage: tools/e2e/us3_cli.sh --context <ctx> [--namespace <ns>]
# Env (optional unless noted):
#   E2E_KUBE_CONTEXT   kubectl context (required if --context is not given; no default)
#   E2E_NAMESPACE      namespace of the services (default: agents)
#   E2E_API_URL        control-api URL (default: port-forward to svc/control-api)
#   E2E_MOCK_URL       mock-model URL (default: port-forward to svc/mock-model:8089)
#   E2E_CLI_BIN        CLI binary (default: build apps/cli with cargo, use target/debug/cli)
#   E2E_RUN_TIMEOUT_S  seconds to wait for a final state (default: 60)
#   E2E_QUIET_S        seconds to watch a stopped run for new output (default: 5)
#   E2E_SANDBOX_NS     namespace of the sandbox pods (default: agents-sandbox)
# jq programs use $names in single quotes on purpose (jq variables, not shell ones).
# shellcheck disable=SC2016
set -euo pipefail

ctx="${E2E_KUBE_CONTEXT:-}"
ns="${E2E_NAMESPACE:-agents}"
while [ $# -gt 0 ]; do
  case "$1" in
    --context) ctx="${2:?--context needs a value}"; shift 2 ;;
    --namespace) ns="${2:?--namespace needs a value}"; shift 2 ;;
    -h|--help) sed -n '2,27p' "$0"; exit 0 ;;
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

# --- the CLI binary ---------------------------------------------------------------------------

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
out_of() { cat "$tmp/$1.out"; }
err_of() { cat "$tmp/$1.err"; }

# track_ids <name>: records the run id of a `run --output json` result for the cleanup.
track_ids() { jq -r 'select(.type == "run") | .id' "$tmp/$1.out" 2>/dev/null >>"$tmp/run-ids" || true; }

all_json_lines() { # all_json_lines <name>: stdout is non-empty and each line is one JSON value
  [ -s "$tmp/$1.out" ] || return 1
  while IFS= read -r line; do jq -e . >/dev/null 2>&1 <<<"$line" || return 1; done <"$tmp/$1.out"
}

jqt() { jq -e "$@" >/dev/null; } # jqt <jq args...>: true if the jq program yields true

chunk_text() { jq -rj 'select(.type == "chunk") | .text' "$tmp/$1.out"; }
last_line() { tail -n 1 "$tmp/$1.out"; }

chunks_in_order() { # chunks_in_order <name>: chunk seq values are 1..n without gaps or repeats
  jq -s -e '[.[] | select(.type == "chunk") | .seq] as $s
    | ($s | length) > 0 and $s == [range(1; ($s | length) + 1)]' "$tmp/$1.out" >/dev/null
}

spread_ms() { # spread_ms <name>: ms between the first chunk line and the final state line
  local first last
  first="$(grep -m1 '"type":"chunk"' "$tmp/$1.ts" | cut -d' ' -f1)"
  last="$(grep '"type":"state"' "$tmp/$1.ts" | tail -n 1 | cut -d' ' -f1)"
  [ -n "$first" ] && [ -n "$last" ] || { echo 0; return; }
  echo "$((last - first))"
}

# --- helpers over the control-api (checks the CLI cannot show) ---------------------------------

run_state() { curl -fsS "$api/v1/runs/$1" | jq -r '.state'; }
run_text() { curl -fsS "$api/v1/runs/$1/output" | jq -r '[.items[].text] | join("")'; }

wait_state() { # wait_state <id> <state...> -> prints the state reached, or "timeout"
  local id="$1" s want; shift
  for _ in $(seq 1 "$((timeout_s * 2))"); do
    s="$(run_state "$id" 2>/dev/null || true)"
    for want in "$@"; do [ "$s" = "$want" ] && { echo "$s"; return 0; }; done
    sleep 0.5
  done
  echo timeout
}

wait_file_line() { # wait_file_line <file> <pattern>: true once a line of <file> matches
  for _ in $(seq 1 "$((timeout_s * 2))"); do
    grep -q -- "$2" "$1" 2>/dev/null && return 0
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

mock_reset() { curl -fsS -X DELETE "$mock/_mock/behavior" >/dev/null; }
mock_reply() { # mock_reply <text> <chunks> <delay-ms>
  curl -fsS -X POST "$mock/_mock/reply" -H 'content-type: application/json' \
    --data "$(jq -cn --arg t "$1" --argjson c "$2" --argjson d "$3" '{text:$t,chunks:$c,chunkDelayMs:$d}')" >/dev/null
}

echo "Stack: api=$api mock=$mock namespace=$ns cli=$cli_bin"
check "control-api answers" test "$(curl -s -o /dev/null -w '%{http_code}' "$api/v1/runs/00000000-0000-0000-0000-000000000000")" = 404
check "mock model is healthy" curl -fsS -o /dev/null "$mock/healthz"
mock_reset

# The CLI and UI text for a stop of an ended run (apps/ui/src/views/run.ts; US2/AC2).
already_ended="The run already ended. Its state does not change."

# --- configuration: the base URL comes only from configuration (contract §5) -------------------
echo "== Configuration"
rc=0; env -u CONTROL_API_URL "$cli_bin" list >/dev/null 2>"$tmp/nourl.err" || rc=$?
check "without CONTROL_API_URL or --api-url the CLI exits 1" test "$rc" = 1
check "the error names the setting CONTROL_API_URL" grep -q CONTROL_API_URL "$tmp/nourl.err"
dead="http://127.0.0.1:$(free_port)"
cli_cap dead --api-url "$dead" list
check "an unreachable API exits 1 with a message" \
  test "$(rc_of dead)" = 1 -a -s "$tmp/dead.err"
rc=0; env -u CONTROL_API_URL "$cli_bin" --api-url "$api" list >/dev/null 2>&1 || rc=$?
check "--api-url works without CONTROL_API_URL" test "$rc" = 0
cli_cap usage run
check "run without a prompt is a usage error (exit 1)" test "$(rc_of usage)" = 1

# --- empty prompt: the API rejects it, no run is created (US1/AC3, FR-002) ---------------------
echo "== Empty prompt"
empty_detail="The prompt is empty. Enter a prompt."
newest_run() { curl -fsS "$api/v1/runs?limit=1" | jq -r '.items[0].id // "none"'; }
before_empty="$(newest_run)"
for p in "" "   "; do
  cli_cap empty run "$p"
  check "cli run \"$p\" exits 1" test "$(rc_of empty)" = 1
  check "cli run \"$p\" shows the API detail on stderr" grep -qF "$empty_detail" "$tmp/empty.err"
  check "cli run \"$p\" prints nothing on stdout" test ! -s "$tmp/empty.out"
done
check "no run is created for an empty prompt (newest run unchanged)" test "$(newest_run)" = "$before_empty"

# --- errors as one JSON line on stderr with --output json (T146; FR-009, contract §5) ------------
echo "== JSON error lines"
# json_error <name> <jq args...>: exit 1, empty stdout, one stderr line that is a JSON error
# with a non-empty detail, and the jq program (last of the jq args) is true for it.
json_error() {
  local name="$1"; shift
  test "$(rc_of "$name")" = 1 -a ! -s "$tmp/$name.out" -a "$(wc -l <"$tmp/$name.err")" = 1 &&
    jqt '.type == "error" and (.detail | type == "string" and length > 0)' "$tmp/$name.err" &&
    jqt "$@" "$tmp/$name.err"
}
cli_cap jerr400 --output json run ""
check "cli --output json run \"\" writes one JSON error line with status 400 and the detail" \
  json_error jerr400 --arg d "$empty_detail" '.status == 400 and .detail == $d'
cli_cap jerr404 --output json get 00000000-0000-0000-0000-000000000000
check "cli --output json get of an unknown id writes one JSON error line with status 404" \
  json_error jerr404 '.status == 404'
cli_cap jerr404f --output json follow 00000000-0000-0000-0000-000000000000
check "cli --output json follow of an unknown id writes one JSON error line with status 404" \
  json_error jerr404f '.status == 404'
cli_cap jerrconn --output json --api-url "$dead" list
check "cli --output json with an unreachable API writes one JSON error line without status" \
  json_error jerrconn 'has("status") | not'

# --- scenario 5: cli run "<prompt>" --output json (US3-1, FR-009) ------------------------------
echo "== Scenario 5: cli run --output json"
answer5="Scenario five answer from the mock model, in eight parts, over about three seconds."
mock_reply "$answer5" 8 400
cli_cap s5 --output json run "e2e us3 scenario 5"
track_ids s5
check "cli run --output json exits 0" test "$(rc_of s5)" = 0
check "each stdout line is one JSON value (JSON lines)" all_json_lines s5
check "first line is the started run (type run, state running)" \
  jqt -s '.[0] | .type == "run" and (.id | length) > 0 and .state == "running"' "$tmp/s5.out"
check "last line is the final state completed" \
  jqt '.type == "state" and .state == "completed"' <<<"$(last_line s5)"
check "chunk lines have seq 1..n in order, each once" chunks_in_order s5
check "the answer arrives in more than one chunk" \
  test "$(jq -s '[.[] | select(.type == "chunk")] | length' "$tmp/s5.out")" -gt 1
check "chunk text is the whole answer" test "$(chunk_text s5)" = "$answer5"
s5_spread="$(spread_ms s5)"
check "chunks print as they arrive, not at the end (first chunk ${s5_spread} ms before the end)" \
  test "$s5_spread" -ge 1000
check "no error on stderr in JSON mode" test ! -s "$tmp/s5.err"
id5="$(jq -r -s '.[0].id' "$tmp/s5.out")"
check "API: state of the CLI run is completed" test "$(run_state "$id5")" = completed
check "API: stored output equals the CLI output" test "$(run_text "$id5")" = "$answer5"

# --- text mode: the answer on stdout, status on stderr (US3-1) ---------------------------------
echo "== cli run (text)"
answer_t="Text mode answer, streamed in five parts."
mock_reply "$answer_t" 5 200
cli_cap txt run "e2e us3 text"
idt="$(sed -n 's/^run \([^ ]*\) started$/\1/p' "$tmp/txt.err" | head -n 1)"
[ -n "$idt" ] && echo "$idt" >>"$tmp/run-ids"
check "cli run (text) exits 0" test "$(rc_of txt)" = 0
check "stdout is the answer text only" test "$(out_of txt)" = "$answer_t"
check "stderr names the started run" test -n "$idt"
check "stderr shows state: running (T145)" grep -qx 'state: running' "$tmp/txt.err"
check "stderr shows state: running once, before state: completed" \
  test "$(grep -x -e 'state: running' -e 'state: completed' "$tmp/txt.err" | tr '\n' ,)" = "state: running,state: completed,"
check "stderr shows state: completed" grep -qx 'state: completed' "$tmp/txt.err"
mock_reset

# --- list (FR-007a) ------------------------------------------------------------------------------
echo "== cli list"
cli_cap listj --output json list
check "cli list --output json exits 0" test "$(rc_of listj)" = 0
check "list JSON is one run page" jqt '.items | type == "array"' "$tmp/listj.out"
pos() { jq -r --arg id "$2" '[.items[].id] | index($id) // -1' "$tmp/$1.out"; }
p5="$(pos listj "$id5")"; pt="$(pos listj "${idt:-none}")"
check "both CLI runs are listed" test "$p5" -ge 0 -a "$pt" -ge 0
check "newest first: the text run is before the scenario 5 run" test "$pt" -lt "$p5"
check "list shows the state completed of the scenario 5 run" \
  jqt --arg id "$id5" '.items[] | select(.id == $id) | .state == "completed"' "$tmp/listj.out"
check "list JSON equals GET /v1/runs" \
  test "$(jq -c '.items[:2] | map(.id)' "$tmp/listj.out")" = "$(curl -fsS "$api/v1/runs" | jq -c '.items[:2] | map(.id)')"
cli_cap listt list
check "cli list (text) exits 0" test "$(rc_of listt)" = 0
check "text list has the header ID STATE CREATED" \
  grep -Eq '^ID +STATE +CREATED$' "$tmp/listt.out"
check "text list has the row of the scenario 5 run" \
  grep -Eq "^$id5 +completed +[0-9]{4}-" "$tmp/listt.out"
cli_cap page1 --output json list --limit 1
cursor="$(jq -r '.nextCursor // empty' "$tmp/page1.out")"
check "list --limit 1 returns one run and a next cursor" \
  test "$(jq '.items | length' "$tmp/page1.out")" = 1 -a -n "$cursor"
cli_cap page2 --output json list --limit 1 --cursor "$cursor"
check "list --cursor returns the next older run" \
  test "$(rc_of page2)" = 0 -a "$(jq -r '.items[0].id' "$tmp/page2.out")" = "$(jq -r '.items[1].id' "$tmp/listj.out")"
cli_cap badcur list --cursor not-a-run-id
check "list with a bad cursor exits 1 with a message" test "$(rc_of badcur)" = 1 -a -s "$tmp/badcur.err"

# --- get and follow of a completed run ----------------------------------------------------------
echo "== cli get and follow (completed run)"
cli_cap getj --output json get "$id5"
check "cli get --output json exits 0 for a completed run" test "$(rc_of getj)" = 0
check "get JSON shows state completed and the whole output" \
  jqt --arg a "$answer5" '.state == "completed" and .output == $a and (.endedAt | length) > 0' "$tmp/getj.out"
cli_cap gett get "$id5"
check "cli get (text) shows the state and the output" \
  test "$(rc_of gett)" = 0 -a "$(grep -c -x -F -e 'state: completed' -e "$answer5" "$tmp/gett.out")" = 2
cli_cap folj --output json follow "$id5"
check "cli follow of a completed run exits 0" test "$(rc_of folj)" = 0
check "follow replays the output from the start" test "$(chunk_text folj)" = "$answer5"
check "follow replays the chunks in order, each once" chunks_in_order folj
check "follow ends with state completed" jqt '.type == "state" and .state == "completed"' <<<"$(last_line folj)"

# --- unknown run: exit 1 with the API message -----------------------------------------------------
echo "== Unknown run"
for cmd in get follow stop; do
  cli_cap "unk-$cmd" "$cmd" 00000000-0000-0000-0000-000000000000
  check "cli $cmd of an unknown run exits 1 with a message" \
    test "$(rc_of "unk-$cmd")" = 1 -a -s "$tmp/unk-$cmd.err"
done

# --- failed run: exit 3 and the reason (US1 edge case from the CLI) ------------------------------
echo "== Failed run"
curl -fsS -X POST "$mock/_mock/fail" -H 'content-type: application/json' \
  --data '{"count":5,"status":401}' >/dev/null
cli_cap fail --output json run "e2e us3 failed"
track_ids fail
check "cli run of a failing run exits 3" test "$(rc_of fail)" = 3
check "last line is state failed with a failure reason" \
  jqt '.type == "state" and .state == "failed" and (.failureReason | length) > 0' <<<"$(last_line fail)"
idf="$(jq -r -s '.[0].id // empty' "$tmp/fail.out")"
cli_cap failget get "${idf:-none}"
check "cli get of the failed run exits 3 and shows the reason" \
  test "$(rc_of failget)" = 3 -a "$(grep -c '^failure reason: ' "$tmp/failget.out")" = 1
cli_cap failstop --output json stop "${idf:-none}"
check "cli stop of the failed run exits 3; the state stays failed" \
  test "$(rc_of failstop)" = 3 -a "$(jq -r .state "$tmp/failstop.out")" = failed
check "cli stop of the failed run says on stderr that the run already ended" \
  grep -qxF "$already_ended" "$tmp/failstop.err"
mock_reset

# --- stop a streaming run from the CLI (US2 from the CLI; FR-004, FR-008) -----------------------
echo "== Stop a streaming run from the CLI"
# About 2 minutes of answer: the run still streams when the stop arrives.
long="$(for i in $(seq 1 120); do printf 'word%d ' "$i"; done)"
mock_reply "$long" 120 1000
cli_cap bg --output json run "e2e us3 stop while streaming" &
bg_pid=$!
pids+=("$bg_pid")
if wait_file_line "$tmp/bg.ts" '"type":"chunk"'; then
  ids="$(jq -r 'select(.type == "run") | .id' <(cut -d' ' -f2- "$tmp/bg.ts") | head -n 1)"
  echo "$ids" >>"$tmp/run-ids"
  ok "cli run streams the first chunk of the long run"
  # A second client follows the same run (FR-007a): it also ends when the run stops.
  cli_cap fol --output json follow "$ids" &
  fol_pid=$!
  pids+=("$fol_pid")
  wait_file_line "$tmp/fol.ts" '"type":"chunk"' || true
  cli_cap stop --output json stop "$ids"
  at_stop="$(run_text "$ids")"
  check "cli stop exits 2" test "$(rc_of stop)" = 2
  check "cli stop prints the run with state stopped" jqt --arg id "$ids" '.state == "stopped" and .id == $id' "$tmp/stop.out"
  wait "$bg_pid" || true
  wait "$fol_pid" || true
  check "the running cli run exits 2" test "$(rc_of bg)" = 2
  check "cli run ends with state stopped" jqt '.type == "state" and .state == "stopped"' <<<"$(last_line bg)"
  check "cli follow of the same run exits 2" test "$(rc_of fol)" = 2
  check "cli follow --output json of a running run prints a running state line first (T147)" \
    jqt -s '[.[] | select(.type == "state")][0] == {"type":"state","state":"running"}' "$tmp/fol.out"
  check "cli follow ends with state stopped" jqt '.type == "state" and .state == "stopped"' <<<"$(last_line fol)"
  sleep "$quiet_s"
  after="$(run_text "$ids")"
  check "no new output after the stop ($quiet_s s)" test "$after" = "$at_stop"
  check "cli run printed no text after the stop (its text equals the stored output)" \
    test "$(chunk_text bg)" = "$after"
  check "cli follow printed no text after the stop (its text equals the stored output)" \
    test "$(chunk_text fol)" = "$after"
  check "output so far stays and is a prefix of the answer" \
    test -n "$after" -a "${long#"$after"}" != "$long"
  cli_cap stop2 stop "$ids"
  check "a second cli stop exits 2 and prints stopped" \
    test "$(rc_of stop2)" = 2 -a "$(out_of stop2)" = stopped
  check "cli stop of a stopped run does not say already ended" \
    test "$(grep -cxF "$already_ended" "$tmp/stop2.err")" = 0
  cli_cap stopget --output json get "$ids"
  check "cli get of the stopped run exits 2 with state stopped" \
    test "$(rc_of stopget)" = 2 -a "$(jq -r .state "$tmp/stopget.out")" = stopped
  check "sandbox pod of the stopped run is deleted" pod_gone "$ids"
else
  bad "cli run of the long run printed no chunk (rc file: $(cat "$tmp/bg.rc" 2>/dev/null || echo none); stderr: $(cat "$tmp/bg.err" 2>/dev/null))"
  kill "$bg_pid" 2>/dev/null || true
fi
mock_reset

# --- stop of a completed run from the CLI (scenario 4 from the CLI) ----------------------------
echo "== Stop a completed run from the CLI"
cli_cap stopc stop "$id5"
check "cli stop of a completed run exits 0 and prints completed" \
  test "$(rc_of stopc)" = 0 -a "$(out_of stopc)" = completed
check "cli stop of a completed run says on stderr that the run already ended" \
  grep -qxF "$already_ended" "$tmp/stopc.err"
check "API: the state stays completed" test "$(run_state "$id5")" = completed

# --- a run started by another client (the API, as the UI does) is followed from the CLI (US3-2) -
echo "== Follow a run started through the API"
answer_x="Answer of a run that another client started."
mock_reply "$answer_x" 6 300
code="$(curl -sS -o "$tmp/startx.json" -w '%{http_code}' -X POST "$api/v1/runs" \
  -H 'content-type: application/json' --data '{"prompt":"e2e us3 other client"}')"
if [ "$code" = 201 ]; then
  idx="$(jq -r .id "$tmp/startx.json")"
  echo "$idx" >>"$tmp/run-ids"
  cli_cap folx follow "$idx"
  check "cli follow of a run started elsewhere exits 0" test "$(rc_of folx)" = 0
  check "cli follow (text) of the running run shows state: running before state: completed (T147)" \
    test "$(grep -x -e 'state: running' -e 'state: completed' "$tmp/folx.err" | tr '\n' ,)" = "state: running,state: completed,"
  check "cli follow shows the same output as the API" test "$(out_of folx)" = "$(run_text "$idx")"
  check "cli follow shows the whole answer" test "$(out_of folx)" = "$answer_x"
  check "cli follow and the API show the same state (completed)" \
    grep -qx "state: $(run_state "$idx")" "$tmp/folx.err"
else
  bad "start through the API returned $code"
fi
mock_reset

# --- every run of this script left no sandbox pod (SC-008, constitution VI) ---------------------
echo "== Sandbox pods after the runs"
for id in $(sort -u "$tmp/run-ids" 2>/dev/null || true); do
  check "run $id reached a final state" test "$(wait_state "$id" completed failed stopped)" != timeout
done
left=0
for id in $(sort -u "$tmp/run-ids" 2>/dev/null || true); do pod_gone "$id" || left=$((left + 1)); done
check "no run-<id> sandbox pod remains for any run created by this script" test "$left" = 0

echo
echo "Result: $passed passed, $failed failed."
[ "$failed" = 0 ]
