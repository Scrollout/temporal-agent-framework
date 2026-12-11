"""Tests of runtime.py: verify:probe and verify:runtime (T056; contracts/check-cli.md, contracts/invariant-probe.md).

No cluster: a fake `kubectl` on PATH. Its `port-forward` starts a local HTTP server with the fixture
responses; its `exec ... temporal workflow show` prints a fixture history. A fake e2e script and a fake
history checker replace tools/e2e/us1_start_stream.sh and `task verify:history`.
"""

from __future__ import annotations

import json
import os
import shutil
import stat
import subprocess
import sys
import textwrap
import time
from pathlib import Path

import pytest

import runtime

TOOL_DIR = Path(__file__).resolve().parent.parent
REPO = TOOL_DIR.parent.parent
REPLAY = REPO / "services/agent-runtime/tests/replay/histories"
RUN_A = "0b6f5c1e-1111-4a5b-8c9d-000000000001"
RUN_B = "0b6f5c1e-2222-4a5b-8c9d-000000000002"

FAKE_KUBECTL = r'''#!/usr/bin/env python3
import http.server, json, os, sys
from pathlib import Path
fake = Path(os.environ["FAKE_KUBE"])
args = sys.argv[1:]
with open(fake / "calls.log", "a") as f:
    f.write(" ".join(args) + "\n")
if (fake / "no-context").exists():
    sys.exit('error: context "' + args[args.index("--context") + 1] + '" does not exist')
if "get" in args and "svc" in args:
    name = args[args.index("svc") + 1]
    p = fake / "svc" / f"{name}.json"
    if not p.exists():
        sys.exit(f'Error from server (NotFound): services "{name}" not found')
    print(p.read_text())
    sys.exit(0)
if "port-forward" in args:
    name = next(a for a in args if a.startswith("svc/"))[4:]
    lport = int(next(a for a in args if ":" in a and a.split(":")[0].isdigit()).split(":")[0])
    if (fake / f"pf-fail-{name}").exists():
        sys.exit("error: unable to forward port")
    root = fake / "http" / name

    class H(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            endpoint = self.path.rsplit("/", 1)[-1]
            body = root / f"{endpoint}.json"
            status = root / f"{endpoint}.status"
            if not body.exists():
                self.send_response(404); self.end_headers(); return
            self.send_response(int(status.read_text()) if status.exists() else 200)
            self.send_header("content-type", "application/json")
            self.end_headers()
            self.wfile.write(body.read_bytes())

        def log_message(self, *a):
            pass

    http.server.HTTPServer(("127.0.0.1", lport), H).serve_forever()
if "exec" in args and "workflow" in args:
    wid = args[args.index("--workflow-id") + 1]
    p = fake / "histories" / f"{wid}.json"
    if not p.exists():
        sys.exit(f"Error: workflow {wid} not found")
    sys.stdout.write(p.read_text())
    sys.exit(0)
sys.exit("fake kubectl: unexpected: " + " ".join(args))
'''

FAKE_E2E = """#!/usr/bin/env bash
echo "fake e2e $*"
printf '%s\\n' $FAKE_E2E_IDS >> "$E2E_RUN_IDS_FILE"
exit "${FAKE_E2E_RC:-0}"
"""

FAKE_HISTORY = """#!/usr/bin/env bash
echo "$1" >> "$FAKE_KUBE/history-dirs"
ls "$1" >> "$FAKE_KUBE/history-files"
exit "${FAKE_HISTORY_RC:-0}"
"""

INVARIANTS = {
    "control-api": ["P-LIMIT-01", "P-CHUNK-01", "P-CHUNK-02", "P-REC-01"],
    "credential-broker": ["P-TOKEN-02", "P-AUDIT-03"],
}
DEPENDENCIES = {"control-api": ["database", "temporal", "worker"], "credential-broker": ["database"]}
CHECKED_AT = "2026-12-11T10:00:00.000000Z"


def write_exec(path: Path, text: str) -> None:
    path.write_text(text, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IEXEC)


@pytest.fixture
def kube(tmp_path, monkeypatch):
    """A fake cluster: dev deployed, each count 0, each dependency ok."""
    fake = tmp_path / "kube"
    (fake / "svc").mkdir(parents=True)
    (fake / "histories").mkdir()
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    write_exec(bin_dir / "kubectl", FAKE_KUBECTL)
    write_exec(tmp_path / "e2e.sh", FAKE_E2E)
    write_exec(tmp_path / "history.sh", FAKE_HISTORY)
    for svc in INVARIANTS:
        set_owner(fake, svc, f"{svc}-dev")
        set_invariants(fake, svc, {p: 0 for p in INVARIANTS[svc]})
        set_health(fake, svc, {d: "ok" for d in DEPENDENCIES[svc]})
    monkeypatch.setenv("PATH", f"{bin_dir}{os.pathsep}{os.environ['PATH']}")
    monkeypatch.setenv("FAKE_KUBE", str(fake))
    monkeypatch.setenv("VERIFY_E2E_SCRIPT", str(tmp_path / "e2e.sh"))
    monkeypatch.setenv("VERIFY_HISTORY_CMD", f"{tmp_path / 'history.sh'} {{dir}}")
    monkeypatch.setenv("FAKE_E2E_IDS", f"{RUN_A} {RUN_B}")
    monkeypatch.setenv("TMPDIR", str(tmp_path / "tmp"))
    (tmp_path / "tmp").mkdir()
    for run_id in (RUN_A, RUN_B):
        shutil.copy(REPLAY / "us1-happy.json", fake / "histories" / f"run-{run_id}.json")
    return fake


def set_owner(fake: Path, svc: str, app: str | None, how: str = "label") -> None:
    meta: dict = {"name": svc, "namespace": "agents", "labels": {}, "annotations": {}}
    if app and how == "label":
        meta["labels"]["app.kubernetes.io/instance"] = app
    elif app:
        meta["annotations"]["argocd.argoproj.io/tracking-id"] = f"{app}:/Service:agents/{svc}"
    (fake / "svc" / f"{svc}.json").write_text(json.dumps({"kind": "Service", "metadata": meta}))


def set_invariants(fake: Path, svc: str, counts: dict | None, status: int = 200, reason: str | None = None) -> None:
    d = fake / "http" / svc
    d.mkdir(parents=True, exist_ok=True)
    if status == 200:
        body = {"service": svc, "checkedAt": CHECKED_AT,
                "violations": [{"property": p, "count": c} for p, c in counts.items()]}
    else:
        body = {"service": svc, "reason": reason}
    (d / "invariants.json").write_text(json.dumps(body))
    (d / "invariants.status").write_text(str(status))


def set_health(fake: Path, svc: str, deps: dict | None, status: int | None = None, reason: str | None = None) -> None:
    d = fake / "http" / svc
    d.mkdir(parents=True, exist_ok=True)
    if deps is None:
        body = {"service": svc, "reason": reason}
        code = status or 503
    else:
        body = {"service": svc, "checkedAt": CHECKED_AT,
                "dependencies": [{"name": n, "status": s} for n, s in deps.items()]}
        code = status or (200 if all(s == "ok" for s in deps.values()) else 503)
    (d / "health.json").write_text(json.dumps(body))
    (d / "health.status").write_text(str(code))


def cli(tmp_path, *args, env=None, timeout=120):
    e = dict(os.environ, **(env or {}))
    return subprocess.run(
        [sys.executable, str(TOOL_DIR / "runtime.py"), *args, "--results-dir", str(tmp_path / "results")],
        capture_output=True, text=True, env=e, check=False, timeout=timeout,
    )


def result(tmp_path, check_id):
    return json.loads((tmp_path / "results" / f"{check_id}.json").read_text())


def calls(fake: Path) -> str:
    p = fake / "calls.log"
    return p.read_text() if p.exists() else ""


PROBE_CHECKS = ("probe-control-api", "health-control-api", "probe-credential-broker", "health-credential-broker")


# --- verify:probe -------------------------------------------------------------------------------


def test_probe_all_zero_and_ok_exits_0(tmp_path, kube):
    t0 = time.monotonic()
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 0, p.stdout + p.stderr
    assert time.monotonic() - t0 < 60  # SC-008
    for check_id in PROBE_CHECKS:
        r = result(tmp_path, check_id)
        assert r["status"] == "pass"
        assert r["profile"] == "runtime"
        assert r["task"] == "task verify:probe"
    assert result(tmp_path, "probe-control-api")["kind"] == "invariant_probe"
    assert result(tmp_path, "health-credential-broker")["kind"] == "dependency_health"
    assert "--context k3s-apps" in calls(kube)
    assert "port-forward" in calls(kube) and "127.0.0.1" in calls(kube)


def test_probe_count_above_zero_exits_1_and_names_the_property(tmp_path, kube):
    set_invariants(kube, "credential-broker", {"P-TOKEN-02": 0, "P-AUDIT-03": 2})
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 1
    assert result(tmp_path, "probe-credential-broker")["status"] == "fail"
    assert "P-AUDIT-03" in p.stdout and "2" in p.stdout
    assert result(tmp_path, "probe-control-api")["status"] == "pass"


def test_probe_dependency_not_ok_exits_1(tmp_path, kube):
    set_health(kube, "control-api", {"database": "ok", "temporal": "ok", "worker": "unreachable"})
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 1
    assert result(tmp_path, "health-control-api")["status"] == "fail"
    assert "worker" in p.stdout


@pytest.mark.parametrize("reason", ["database_unavailable", "permission_denied", "stale"])
def test_probe_503_with_a_failure_reason_exits_1(tmp_path, kube, reason):
    set_invariants(kube, "control-api", None, status=503, reason=reason)
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 1
    assert reason in p.stdout


def test_probe_no_probe_yet_is_not_run(tmp_path, kube):
    set_invariants(kube, "control-api", None, status=503, reason="no_probe_yet")
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 3
    assert result(tmp_path, "probe-control-api")["status"] == "not_run"


def test_probe_missing_property_or_dependency_fails(tmp_path, kube):
    set_invariants(kube, "control-api", {"P-LIMIT-01": 0, "P-CHUNK-01": 0, "P-CHUNK-02": 0})
    set_health(kube, "credential-broker", {})
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 1
    assert "P-REC-01" in p.stdout
    assert result(tmp_path, "health-credential-broker")["status"] == "fail"


def test_probe_record_value_in_response_fails(tmp_path, kube):
    d = kube / "http" / "control-api"
    body = json.loads((d / "invariants.json").read_text())
    body["violations"][0]["runId"] = RUN_A
    (d / "invariants.json").write_text(json.dumps(body))
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 1
    assert RUN_A not in p.stdout


def test_probe_secret_marker_in_response_fails_and_is_not_printed(tmp_path, kube):
    d = kube / "http" / "credential-broker"
    body = json.loads((d / "health.json").read_text())
    body["service"] = "rtk_" + "a" * 20
    (d / "health.json").write_text(json.dumps(body))
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 1
    assert "rtk_" not in p.stdout + p.stderr
    assert "rtk_" not in (tmp_path / "results" / "health-credential-broker.json").read_text()


def test_probe_unreachable_endpoint_exits_3(tmp_path, kube):
    (kube / "pf-fail-credential-broker").touch()
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 3
    for check_id in ("probe-credential-broker", "health-credential-broker"):
        r = result(tmp_path, check_id)
        assert r["status"] == "not_run" and "port-forward" in r["reason"]
    assert result(tmp_path, "probe-control-api")["status"] == "pass"


def test_probe_count_above_zero_wins_over_unreachable(tmp_path, kube):
    (kube / "pf-fail-credential-broker").touch()
    set_invariants(kube, "control-api", {"P-LIMIT-01": 1, "P-CHUNK-01": 0, "P-CHUNK-02": 0, "P-REC-01": 0})
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 1


def test_probe_undeployed_environment_is_not_run(tmp_path, kube):
    (kube / "svc" / "control-api.json").unlink()
    (kube / "svc" / "credential-broker.json").unlink()
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "prod")
    assert p.returncode == 3
    for check_id in PROBE_CHECKS:
        r = result(tmp_path, check_id)
        assert r["status"] == "not_run" and "undeployed" in r["reason"]
    assert "port-forward" not in calls(kube)


def test_probe_refuses_another_environment_in_the_same_namespace(tmp_path, kube):
    # dev and prod share the namespace agents on k3s-apps: never read dev data as prod.
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "prod")
    assert p.returncode == 3
    r = result(tmp_path, "probe-control-api")
    assert r["status"] == "not_run" and "control-api-dev" in r["reason"]
    assert "port-forward" not in calls(kube)


def test_probe_accepts_annotation_tracking(tmp_path, kube):
    for svc in INVARIANTS:
        set_owner(kube, svc, f"{svc}-prod", how="annotation")
    p = cli(tmp_path, "probe", "--context", "k3s-apps", "--environment", "prod")
    assert p.returncode == 0, p.stdout + p.stderr


def test_probe_missing_context_is_not_run(tmp_path, kube):
    (kube / "no-context").touch()
    p = cli(tmp_path, "probe", "--context", "nowhere", "--environment", "dev")
    assert p.returncode == 3
    assert result(tmp_path, "probe-control-api")["status"] == "not_run"


@pytest.mark.parametrize("args", [
    ["--environment", "dev"],
    ["--context", "k3s-apps"],
    ["--context", "k3s-apps", "--environment", "staging"],
])
def test_probe_usage_errors_exit_3(tmp_path, kube, args):
    p = cli(tmp_path, "probe", *args)
    assert p.returncode == 3
    assert calls(kube) == ""


# --- verify:runtime -----------------------------------------------------------------------------


def test_runtime_refuses_prod_and_runs_nothing(tmp_path, kube):
    for svc in INVARIANTS:
        set_owner(kube, svc, f"{svc}-prod")
    p = cli(tmp_path, "runtime", "--context", "k3s-apps", "--environment", "prod")
    assert p.returncode == 3
    assert "prod" in p.stderr
    assert calls(kube) == ""
    assert not (tmp_path / "results").exists() or not any((tmp_path / "results").iterdir())


def test_runtime_dev_passes(tmp_path, kube):
    p = cli(tmp_path, "runtime", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 0, p.stdout + p.stderr
    for check_id in (*PROBE_CHECKS, "history-export", "history-trace-runtime", "token-revoked"):
        assert result(tmp_path, check_id)["status"] == "pass", check_id
    assert result(tmp_path, "token-revoked")["kind"] == "history_trace"
    # The e2e script ran against the given context; both histories reached the checker.
    log = (tmp_path / "results" / "history-export.log").read_text()
    assert "fake e2e --context k3s-apps" in log
    files = (kube / "history-files").read_text().split()
    assert sorted(files) == sorted([f"run-{RUN_A}.json", f"run-{RUN_B}.json"])
    # FR-022a: the exported histories are deleted; nothing of them is in the results.
    history_dir = Path((kube / "history-dirs").read_text().strip())
    assert not history_dir.exists()
    assert not history_dir.parent.exists()
    assert not list((tmp_path / "results").glob("run-*.json"))
    assert "workflow show --workflow-id run-" in calls(kube)
    assert "deploy/temporal-admintools" in calls(kube)


def test_runtime_unrevoked_token_fails(tmp_path, kube):
    doc = json.loads((REPLAY / "us1-happy.json").read_text())
    revoke_ids = {
        e["event_id"] for e in doc["events"]
        if e["attributes"].get("ActivityTaskScheduledEventAttributes", {}).get("activity_type", {}).get("name")
        == "revokeRunToken"
    }
    doc["events"] = [
        e for e in doc["events"]
        if e["attributes"].get("ActivityTaskCompletedEventAttributes", {}).get("scheduled_event_id") not in revoke_ids
    ]
    (kube / "histories" / f"run-{RUN_B}.json").write_text(json.dumps(doc))
    p = cli(tmp_path, "runtime", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 1
    assert result(tmp_path, "token-revoked")["status"] == "fail"
    assert RUN_B in p.stdout and "revokeRunToken" in p.stdout
    assert not (Path((kube / "history-dirs").read_text().strip())).exists()


def test_runtime_history_check_failure_exits_1_and_deletes_the_histories(tmp_path, kube):
    p = cli(tmp_path, "runtime", "--context", "k3s-apps", "--environment", "dev", env={"FAKE_HISTORY_RC": "1"})
    assert p.returncode == 1
    assert result(tmp_path, "history-trace-runtime")["status"] == "fail"
    assert not Path((kube / "history-dirs").read_text().strip()).exists()


def test_runtime_e2e_failure_fails_and_skips_the_history_checks(tmp_path, kube):
    p = cli(tmp_path, "runtime", "--context", "k3s-apps", "--environment", "dev", env={"FAKE_E2E_RC": "1"})
    assert p.returncode == 1
    assert result(tmp_path, "history-export")["status"] == "fail"
    for check_id in ("history-trace-runtime", "token-revoked"):
        r = result(tmp_path, check_id)
        assert r["status"] == "not_run" and "history-export" in r["reason"]
    assert not (kube / "history-dirs").exists()


def test_runtime_secret_marker_in_a_history_fails_and_is_not_kept(tmp_path, kube):
    doc = json.loads((REPLAY / "us1-happy.json").read_text())
    doc["events"][0]["leak"] = "sk-ant-" + "x" * 20
    (kube / "histories" / f"run-{RUN_A}.json").write_text(json.dumps(doc))
    p = cli(tmp_path, "runtime", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 1
    assert "sk-ant-" not in p.stdout + p.stderr
    for f in (tmp_path / "results").iterdir():
        assert "sk-ant-" not in f.read_text(errors="replace")


def test_runtime_unreadable_history_is_not_run(tmp_path, kube):
    (kube / "histories" / f"run-{RUN_A}.json").unlink()
    p = cli(tmp_path, "runtime", "--context", "k3s-apps", "--environment", "dev",
            env={"VERIFY_HISTORY_WAIT_SECONDS": "0"})
    assert p.returncode == 3
    assert result(tmp_path, "history-export")["status"] == "not_run"


def test_runtime_test_checks_only_the_runs_of_the_gate(tmp_path, kube):
    for svc in INVARIANTS:
        set_owner(kube, svc, f"{svc}-test")
    ids = tmp_path / "gate-run-ids"
    ids.write_text(f"{RUN_B}\n")
    p = cli(tmp_path, "runtime", "--context", "k3s-ci", "--environment", "test", "--run-ids-file", str(ids))
    assert p.returncode == 0, p.stdout + p.stderr
    assert (kube / "history-files").read_text().split() == [f"run-{RUN_B}.json"]
    assert RUN_A not in calls(kube)
    log = (tmp_path / "results" / "history-export.log").read_text()
    assert "fake e2e" not in log  # no synthetic runs of its own in test: the gate started the runs


def test_runtime_test_without_the_gate_runs_is_a_usage_error(tmp_path, kube):
    p = cli(tmp_path, "runtime", "--context", "k3s-ci", "--environment", "test")
    assert p.returncode == 3
    assert "--run-ids-file" in p.stderr
    assert calls(kube) == ""


def test_runtime_bad_run_id_is_refused(tmp_path, kube):
    ids = tmp_path / "gate-run-ids"
    ids.write_text("run; rm -rf /\n")
    p = cli(tmp_path, "runtime", "--context", "k3s-apps", "--environment", "dev", "--run-ids-file", str(ids))
    assert p.returncode == 3
    assert result(tmp_path, "history-export")["status"] == "not_run"
    assert "rm -rf" not in calls(kube)


def test_runtime_undeployed_environment_is_not_run(tmp_path, kube):
    (kube / "svc" / "control-api.json").unlink()
    (kube / "svc" / "credential-broker.json").unlink()
    p = cli(tmp_path, "runtime", "--context", "k3s-apps", "--environment", "dev")
    assert p.returncode == 3
    for check_id in (*PROBE_CHECKS, "history-export", "history-trace-runtime", "token-revoked"):
        r = result(tmp_path, check_id)
        assert r["status"] == "not_run" and "undeployed" in r["reason"], check_id
    assert not (kube / "history-dirs").exists()


def test_runtime_budget_is_15_minutes():
    assert runtime.RUNTIME_BUDGET_SECONDS == 15 * 60
    assert runtime.PROBE_BUDGET_SECONDS <= 60


# --- the cross-slice token check on its own -----------------------------------------------------


def test_token_check_accepts_each_committed_history():
    for path in sorted(REPLAY.glob("*.json")):
        ok, reason, _ = runtime.token_revoked(json.loads(path.read_text()))
        assert ok, f"{path.name}: {reason}"


def test_token_check_reads_the_temporal_cli_format():
    doc = {"events": [
        {"eventId": "1", "eventType": "EVENT_TYPE_WORKFLOW_EXECUTION_STARTED",
         "workflowExecutionStartedEventAttributes": {}},
        {"eventId": "5", "eventType": "EVENT_TYPE_ACTIVITY_TASK_SCHEDULED",
         "activityTaskScheduledEventAttributes": {"activityType": {"name": "issueRunToken"}}},
        {"eventId": "7", "eventType": "EVENT_TYPE_ACTIVITY_TASK_COMPLETED",
         "activityTaskCompletedEventAttributes": {"scheduledEventId": "5"}},
        {"eventId": "11", "eventType": "EVENT_TYPE_ACTIVITY_TASK_SCHEDULED",
         "activityTaskScheduledEventAttributes": {"activityType": {"name": "revokeRunToken"}}},
        {"eventId": "13", "eventType": "EVENT_TYPE_ACTIVITY_TASK_COMPLETED",
         "activityTaskCompletedEventAttributes": {"scheduledEventId": "11"}},
        {"eventId": "20", "eventType": "EVENT_TYPE_WORKFLOW_EXECUTION_COMPLETED",
         "workflowExecutionCompletedEventAttributes": {}},
    ]}
    assert runtime.token_revoked(doc)[0]
    no_revoke = {"events": [e for e in doc["events"] if e["eventId"] not in ("11", "13")]}
    ok, reason, event = runtime.token_revoked(no_revoke)
    assert not ok and "revokeRunToken" in reason and event == 20
    failed_revoke = json.loads(json.dumps(doc))
    failed_revoke["events"][4] = {"eventId": "13", "eventType": "EVENT_TYPE_ACTIVITY_TASK_FAILED",
                                  "activityTaskFailedEventAttributes": {"scheduledEventId": "11"}}
    assert not runtime.token_revoked(failed_revoke)[0]
    still_open = {"events": doc["events"][:-1]}
    ok, reason, _ = runtime.token_revoked(still_open)
    assert not ok and "did not end" in reason


def test_token_check_without_an_issued_token_passes():
    doc = {"events": [
        {"eventId": "1", "eventType": "WorkflowExecutionStarted"},
        {"eventId": "2", "eventType": "WorkflowExecutionTerminated"},
    ]}
    assert runtime.token_revoked(doc)[0]


def test_worst_exit_code():
    assert runtime.worst([]) == 0
    assert runtime.worst([0, 0]) == 0
    assert runtime.worst([0, 3]) == 3
    assert runtime.worst([3, 2]) == 2
    assert runtime.worst([2, 1, 3]) == 1


def test_taskfile_wires_probe_and_runtime():
    text = (TOOL_DIR / "Taskfile.yml").read_text()
    assert "runtime.py probe {{.CLI_ARGS}}" in text
    assert "runtime.py runtime {{.CLI_ARGS}}" in text


def test_help_text_mentions_the_contract():
    assert "check-cli.md" in textwrap.dedent(runtime.__doc__)
