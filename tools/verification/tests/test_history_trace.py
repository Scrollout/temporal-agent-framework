"""Tests of the history checker (T032; research.md R3 "Second link"; data-model.md "Legacy variants").

The checker maps each RunWorkflow history to a sequence of run_workflow.qnt actions and checks it with
Quint. Tests that run Quint are skipped if Quint is not installed (task verify:setup).
"""

import base64
import json
import os
import shutil
from pathlib import Path

import pytest

import history_trace

TOOL_DIR = Path(__file__).resolve().parent.parent
ROOT = TOOL_DIR.parent.parent
HISTORIES = ROOT / "services/agent-runtime/tests/replay/histories"
BIN = Path(os.environ.get("VERIFY_BIN", Path.home() / ".cache/temporal-verify/bin"))
QUINT = shutil.which("quint") or (str(BIN / "quint") if (BIN / "quint").exists() else None)
needs_quint = pytest.mark.skipif(QUINT is None, reason="quint is not installed (task verify:setup)")


def load(name: str) -> dict:
    return json.loads((HISTORIES / f"{name}.json").read_text(encoding="utf-8"))


def write(tmp_path: Path, name: str, doc: dict) -> Path:
    path = tmp_path / f"{name}.json"
    path.write_text(json.dumps(doc), encoding="utf-8")
    return path


def kind(event: dict) -> str:
    return next(iter(event["attributes"]))


def check(paths, tmp_path) -> list[history_trace.Result]:
    return history_trace.check_files(list(paths), quint=QUINT, gen_dir=tmp_path / "gen")


def to_cli_json(doc: dict) -> dict:
    """A committed history in the shape of `temporal workflow show --output json`: camelCase keys,
    EVENT_TYPE_ names, and 64-bit ids as strings (protobuf JSON)."""
    import re

    def camel(k: str) -> str:
        return re.sub(r"_([a-z])", lambda m: m[1].upper(), k)

    def conv(v, key=""):
        if isinstance(v, dict):
            return {camel(k): conv(x, k) for k, x in v.items()}
        if isinstance(v, list):
            return [conv(x, key) for x in v]
        if isinstance(v, int) and not isinstance(v, bool) and key.endswith("_id"):
            return str(v)
        return v

    events = []
    for e in doc["events"]:
        key, attrs = next(iter(e["attributes"].items()))
        name = re.sub(r"(?<!^)(?=[A-Z])", "_", key.removesuffix("EventAttributes")).upper()
        events.append({"eventId": str(e["event_id"]), "eventType": f"EVENT_TYPE_{name}",
                       key[0].lower() + key[1:]: conv(attrs)})
    return {"events": events}


def test_cli_json_history_with_string_ids_maps_like_the_committed_one():
    for path in sorted(HISTORIES.glob("*.json")):
        doc = json.loads(path.read_text(encoding="utf-8"))
        assert history_trace.to_trace(to_cli_json(doc)) == history_trace.to_trace(doc), path.name


# ---- mapping (no Quint) ----


def test_history_without_delete_marker_uses_the_legacy_variant():
    trace = history_trace.to_trace(load("us1-happy"))
    assert trace.variant == "no-delete-sandbox-pod"
    assert trace.consts["DELETE_POD_PATCH"] == "false"
    assert "deleteOk" not in [s.action for s in trace.steps]


def test_history_with_all_markers_uses_the_current_variant():
    trace = history_trace.to_trace(load("us4-execute-time-bound"))
    assert trace.variant == "current"
    assert [s.action for s in trace.steps] == [
        "wfStart", "issueOk", "execStart", "runnerEnd", "attemptEnds", "deleteOk", "revokeOk", "reportOk",
    ]
    assert trace.outcome == "completed"


def test_stop_while_streaming_maps_to_cancel():
    actions = [s.action for s in history_trace.to_trace(load("us2-stop-while-streaming")).steps]
    assert actions[:6] == ["wfStart", "issueOk", "execStart", "signalStop", "stopSeen", "cancelAck"]


def test_retries_map_to_failed_attempts():
    actions = [s.action for s in history_trace.to_trace(load("us1-retries-exhausted")).steps]
    assert actions.count("execStart") == 3
    assert actions.count("sandboxError") == 2


def test_unknown_activity_is_rejected(tmp_path):
    doc = load("us1-happy")
    for e in doc["events"]:
        attrs = e["attributes"].get("ActivityTaskScheduledEventAttributes")
        if attrs and attrs["activity_type"]["name"] == "revokeRunToken":
            attrs["activity_type"]["name"] = "revokeAllTokens"
    with pytest.raises(history_trace.Unknown, match="revokeAllTokens"):
        history_trace.to_trace(doc)


def test_unknown_event_is_rejected():
    doc = load("us1-happy")
    doc["events"].insert(2, {"event_id": 99, "attributes": {"TimerStartedEventAttributes": {}}})
    with pytest.raises(history_trace.Unknown, match="timerstarted"):
        history_trace.to_trace(doc)


def test_history_with_a_token_fails_the_secret_guard(tmp_path, capsys):
    doc = load("us1-happy")
    payload = base64.b64encode(b'{"secretName":"rtk_canary"}').decode()
    for e in doc["events"]:
        attrs = e["attributes"].get("ActivityTaskCompletedEventAttributes")
        if attrs:
            attrs["result"]["payloads"][0]["data"] = payload
            break
    path = write(tmp_path, "leak", doc)
    [result] = check([path], tmp_path)
    assert not result.ok
    assert "secret marker" in result.reason
    out = capsys.readouterr().out
    assert "canary" not in out and "rtk_" not in result.reason


def test_not_a_history_fails(tmp_path):
    path = tmp_path / "x.json"
    path.write_text("[1, 2]", encoding="utf-8")
    [result] = check([path], tmp_path)
    assert not result.ok and "not a workflow history" in result.reason


def test_cli_exit_3_without_histories(tmp_path):
    assert history_trace.main(["check", str(tmp_path)]) == 3


# ---- Quint ----


@needs_quint
def test_each_committed_history_maps_to_an_accepted_trace(tmp_path):
    results = check(sorted(HISTORIES.glob("*.json")), tmp_path)
    assert results, "no committed histories"
    bad = [(r.name, r.step, r.reason) for r in results if not r.ok]
    assert bad == []


@needs_quint
def test_chunk_after_report_state_is_rejected(tmp_path):
    # An executeInSandbox attempt (it forwards chunks) after reportState: P-WF-02 forbids it.
    doc = load("us4-execute-time-bound")
    events = doc["events"]
    execute = [e for e in events if kind(e).startswith("ActivityTask")
               and json.dumps(e["attributes"]).find("executeInSandbox") >= 0]
    scheduled = execute[0]
    sid = scheduled["event_id"]
    tail = [e for e in events if e["attributes"].get(kind(e), {}).get("scheduled_event_id") == sid]
    end = next(i for i, e in enumerate(events) if kind(e) == "WorkflowExecutionCompletedEventAttributes")
    next_id = max(e["event_id"] for e in events) + 1
    copies = []
    for e in [scheduled, *tail]:
        c = json.loads(json.dumps(e))
        c["event_id"] = next_id
        attrs = c["attributes"][kind(c)]
        if "scheduled_event_id" in attrs:
            attrs["scheduled_event_id"] = copies[0]["event_id"]
        copies.append(c)
        next_id += 1
    doc["events"] = events[:end] + copies + events[end:]
    [result] = check([write(tmp_path, "edited", doc)], tmp_path)
    assert not result.ok
    assert result.step is not None and result.action == "execStart"


@needs_quint
def test_wrong_outcome_is_rejected(tmp_path):
    doc = load("us1-happy")
    for e in doc["events"]:
        attrs = e["attributes"].get("WorkflowExecutionCompletedEventAttributes")
        if attrs:
            attrs["result"]["payloads"][0]["data"] = base64.b64encode(b'{"state":"failed"}').decode()
    [result] = check([write(tmp_path, "wrong", doc)], tmp_path)
    assert not result.ok and "outcome" in result.reason


@needs_quint
def test_cli_prints_one_line_per_history(tmp_path, capsys):
    target = tmp_path / "in"
    target.mkdir()
    shutil.copy(HISTORIES / "us1-happy.json", target)
    code = history_trace.main(["check", str(target), "--gen-dir", str(tmp_path / "gen")] +
                              (["--quint", QUINT] if QUINT else []))
    out = capsys.readouterr().out
    assert code == 0
    assert out.startswith("us1-happy pass P-WF-01,P-WF-02,P-WF-03 variant=no-delete-sandbox-pod")
