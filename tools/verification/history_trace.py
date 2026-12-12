#!/usr/bin/env python3
"""History trace validation (T033; research.md R3 "Second link"; contracts/check-cli.md).

Maps each RunWorkflow history to a sequence of actions of the workflow model
(services/agent-runtime/verification/run_workflow.qnt) and checks the sequence with Quint:
each action must be enabled, each state must hold the model properties (inv: P-WF-01..03), and the
workflow result must be the model outcome. So a real execution is a path of the model.

Usage:
  history_trace.py check <dir or file>... [--quint PATH] [--gen-dir DIR]

Input: Temporal JSON histories, as the replay tests store them (tests/replay/histories) or as the
Temporal CLI exports them (runtime.py). The checker needs no Temporal server.

Output: one line per history: `<name> <pass|fail> P-WF-01,P-WF-02,P-WF-03 variant=<v> step=<n> <reason>`.
It never prints a payload. A history with `rtk_` or `sk-ant-` (raw or in a base64 payload) fails the
secret guard (FR-016a): only its name is printed.

Exit codes: 0 all pass, 1 a history fails, 3 no history or no Quint.

Mapping (one run "r1"; abstractions are in the model header "Scaled constants"):
- WorkflowExecutionStarted → wfStart; signal `stop` → signalStop (a repeated stop is no step).
- An activity attempt N that completes: N - 1 failed attempts, then the success.
  issueRunToken: issueFails, issueOk. deleteSandboxPod: deleteFails, deleteOk. revokeRunToken:
  revokeFails, revokeOk. reportState: failed attempts store nothing (no step), then reportOk; an answer
  `stopped` is a stop that control-api stored first (userStopStored).
- An activity that fails (non-retryable, or its attempts ended): its retries end. The model has no
  non-retryable failure of a short activity, so the checker adds failed attempts until the model gives
  up (MAX_ATTEMPTS). reportState: reportRejected.
- executeInSandbox: execStart when scheduled; a failed attempt before the last is a worker loss with
  the worker-loss-budget patch, else a sandbox error, each followed by execStart. The last attempt:
  completed → runnerEnd(done), attemptEnds; failed → runnerEnd(error), attemptEnds; timed out →
  timeBound (execute-time-bound patch) or sandbox errors until the model fails it.
  ActivityTaskCancelRequested → stopSeen; ActivityTaskCanceled → cancelAck.
- Variant: the patch markers (data-model.md "Legacy variants"). A constant is true if its marker is
  in the history.
- Constants: MAX_ATTEMPTS 5 (SHORT_ACTIVITY_MAX_ATTEMPTS), MAX_WORKER_LOSSES 20, MAX_SEQ 2: the real
  values, so a real history fits the model without scaling.
- Any other event type, activity, signal, or marker fails the history and names it (spec US2,
  scenario 3).
"""

from __future__ import annotations

import argparse
import base64
import binascii
import json
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass, field
from pathlib import Path

from secret_guard import find_markers

TOOL_DIR = Path(__file__).resolve().parent
ROOT = TOOL_DIR.parent.parent
MODEL = ROOT / "services/agent-runtime/verification/run_workflow.qnt"
GEN_DIR = TOOL_DIR / "results" / "gen" / "history"
PROPERTIES = "P-WF-01,P-WF-02,P-WF-03"
RUN = '"r1"'
MAX_ATTEMPTS = 5
MAX_WORKER_LOSSES = 20
PATCHES = {
    "delete-sandbox-pod": "DELETE_POD_PATCH",
    "worker-loss-budget": "WORKER_LOSS_PATCH",
    "execute-time-bound": "TIME_BOUND_PATCH",
}
ISSUE, EXECUTE, DELETE, REVOKE, REPORT = (
    "issueRunToken", "executeInSandbox", "deleteSandboxPod", "revokeRunToken", "reportState",
)
ACTIVITIES = {ISSUE, EXECUTE, DELETE, REVOKE, REPORT}
# Workflow task events carry no model step.
NEUTRAL = {"workflowtaskscheduled", "workflowtaskstarted", "workflowtaskcompleted", "workflowtaskfailed",
           "workflowtasktimedout", "activitytaskstarted",
           # The patch markers also set the search attribute TemporalChangeVersion.
           "upsertworkflowsearchattributes"}
CLOSE = {"activitytaskcompleted", "activitytaskfailed", "activitytasktimedout", "activitytaskcanceled"}
QUINT_TIMEOUT = 300


class Unknown(Exception):
    """The history has an event, activity, signal, or marker that the model does not have."""


@dataclass
class Step:
    action: str      # model action name, e.g. issueFails
    expr: str        # Quint expression of the action, e.g. issueFails("r1", false)
    event: int       # the history event that gave the step


@dataclass
class Trace:
    steps: list[Step]
    consts: dict[str, str]
    variant: str
    outcome: str | None  # the workflow result state; None if the run has not ended


@dataclass
class Result:
    name: str
    ok: bool
    reason: str
    variant: str = "-"
    step: int | None = None
    action: str | None = None
    event: int | None = None

    def line(self) -> str:
        where = f"step={self.step}" if self.step is not None else "step=-"
        if self.action:
            where += f" action={self.action} event={self.event}"
        return f"{self.name} {'pass' if self.ok else 'fail'} {PROPERTIES} variant={self.variant} {where} {self.reason}"


# ---- history parsing (Temporal JSON of the SDK, or of the Temporal CLI) ----


def _norm(name: str) -> str:
    name = name.removesuffix("EventAttributes")
    name = re.sub(r"^EVENT_TYPE_", "", name)
    return re.sub(r"[^a-z]", "", name.lower())


def events(doc) -> list[tuple[int, str, dict]]:
    """(event id, normalized type, attributes) of each event."""
    raw = doc.get("events") if isinstance(doc, dict) else None
    if not isinstance(raw, list) or not raw:
        raise ValueError("no events")
    out = []
    for e in raw:
        box = e.get("attributes")
        if isinstance(box, dict) and box:
            key, attrs = next(iter(box.items()))
            out.append((int(e["event_id"]), _norm(key), attrs or {}))
        else:
            attrs = next((v for k, v in e.items() if k.endswith("EventAttributes") and isinstance(v, dict)), {})
            out.append((int(e.get("eventId", e.get("event_id"))), _norm(str(e.get("eventType", ""))), attrs))
    return out


def _get(attrs: dict, snake: str):
    camel = re.sub(r"_([a-z])", lambda m: m[1].upper(), snake)
    return attrs.get(snake, attrs.get(camel))


def _id(attrs: dict, snake: str) -> int | None:
    """An event id attribute as int. The Temporal CLI writes 64-bit ids as strings (protobuf JSON)."""
    v = _get(attrs, snake)
    return int(v) if v is not None and str(v).lstrip("-").isdigit() else None


def _payload_json(payloads) -> dict | None:
    """The first JSON payload of a Payloads object, decoded; None if there is none."""
    items = (payloads or {}).get("payloads") or []
    if not items or "data" not in items[0]:
        return None
    try:
        return json.loads(base64.b64decode(items[0]["data"], validate=True))
    except (binascii.Error, ValueError):
        return None


def _patch_id(attrs: dict) -> str | None:
    if _get(attrs, "marker_name") != "core_patch":
        return None
    details = (attrs.get("details") or {}).get("patch-data")
    data = _payload_json(details)
    return data.get("id") if isinstance(data, dict) else None


# ---- mapping ----


def to_trace(doc) -> Trace:
    """Map a history to model steps. Raises Unknown for an element that the model does not have."""
    evs = events(doc)
    markers = {p for _, kind, a in evs if kind == "markerrecorded" for p in [_patch_id(a)] if p}
    for _, kind, a in evs:
        if kind == "markerrecorded":
            p = _patch_id(a)
            if p is None or p not in PATCHES:
                raise Unknown(f"unknown marker {p or _get(a, 'marker_name')!r}")
    consts = {
        "RUNS": f"Set({RUN})", "MAX_ATTEMPTS": str(MAX_ATTEMPTS), "MAX_WORKER_LOSSES": str(MAX_WORKER_LOSSES),
        "MAX_SEQ": "2",
    }
    for patch, const in PATCHES.items():
        consts[const] = "true" if patch in markers else "false"
    missing = [p for p in PATCHES if p not in markers]
    variant = "current" if not missing else "no-" + missing[0]
    loss_budget = "worker-loss-budget" in markers
    time_bound = "execute-time-bound" in markers

    steps: list[Step] = []
    scheduled: dict[int, str] = {}
    attempt: dict[int, int] = {}
    stop = False
    ended = False
    outcome: str | None = None

    def add(action: str, args: str, event: int) -> None:
        steps.append(Step(action, f"{action}({RUN}{', ' + args if args else ''})", event))

    for eid, kind, a in evs:
        if kind in NEUTRAL:
            if kind == "activitytaskstarted":
                attempt[_id(a, "scheduled_event_id")] = int(_get(a, "attempt") or 1)
            continue
        if kind == "markerrecorded":
            continue
        if kind == "workflowexecutionstarted":
            add("wfStart", "", eid)
        elif kind == "workflowexecutionsignaled":
            name = _get(a, "signal_name")
            if name != "stop":
                raise Unknown(f"unknown signal {name!r} (event {eid})")
            if not stop and not ended:
                add("signalStop", "", eid)
            stop = True
        elif kind == "activitytaskscheduled":
            name = (_get(a, "activity_type") or {}).get("name")
            if name not in ACTIVITIES:
                raise Unknown(f"unknown activity {name!r} (event {eid})")
            scheduled[eid] = name
            if name == EXECUTE:
                add("execStart", "", eid)
        elif kind == "activitytaskcancelrequested":
            if scheduled.get(_id(a, "scheduled_event_id")) != EXECUTE:
                raise Unknown(f"cancel of an activity other than {EXECUTE} (event {eid})")
            add("stopSeen", "", eid)
        elif kind in CLOSE:
            sid = _id(a, "scheduled_event_id")
            name = scheduled.get(sid)
            if name is None:
                raise Unknown(f"{kind} of an activity that was not scheduled (event {eid})")
            n = attempt.get(sid, 1)
            done = kind == "activitytaskcompleted"
            if name == EXECUTE:
                for _ in range(n - 1):
                    add("workerLoss" if loss_budget else "sandboxError", "", eid)
                    add("execStart", "", eid)
                if kind == "activitytaskcanceled":
                    add("cancelAck", "", eid)
                elif kind == "activitytasktimedout" and time_bound:
                    add("timeBound", "", eid)
                elif kind == "activitytasktimedout":
                    for _ in range(MAX_ATTEMPTS - (n - 1)):
                        add("sandboxError", "", eid)
                else:
                    add("runnerEnd", '"done"' if done else '"error"', eid)
                    add("attemptEnds", "", eid)
            elif name == REPORT:
                if done:
                    answer = _payload_json(_get(a, "result"))
                    if isinstance(answer, dict) and answer.get("state") == "stopped" and stop:
                        add("userStopStored", "", eid)
                    add("reportOk", "", eid)
                else:
                    add("reportRejected", "", eid)
            else:
                ok, fails = {ISSUE: ("issueOk", "issueFails"), DELETE: ("deleteOk", "deleteFails"),
                             REVOKE: ("revokeOk", "revokeFails")}[name]
                if kind == "activitytaskcanceled":
                    raise Unknown(f"cancel of {name} (event {eid})")
                for _ in range(n - 1 if done else max(n, MAX_ATTEMPTS)):
                    add(fails, "false", eid)
                if done:
                    add(ok, "", eid)
        elif kind == "workflowexecutioncompleted":
            result = _payload_json(_get(a, "result"))
            outcome = result.get("state") if isinstance(result, dict) else None
            if outcome not in ("completed", "stopped", "failed"):
                raise Unknown(f"workflow result {outcome!r} is not a final run state (event {eid})")
            ended = True
        else:
            # e.g. workflowexecutionfailed, ...terminated, ...continuedasnew, timerstarted
            raise Unknown(f"unknown event {kind} (event {eid})")
    return Trace(steps, consts, variant, outcome)


# ---- Quint ----


def _module(name: str, trace: Trace, model: Path, gen_dir: Path, prefixes: bool) -> str:
    rel = os.path.relpath(model.with_suffix(""), gen_dir)
    consts = ", ".join(f"{k} = {v}" for k, v in trace.consts.items())
    lines = [
        "// Generated by tools/verification/history_trace.py. Do not edit.",
        f"module {name} {{",
        f'  import run_workflow({consts}).* from "{rel}"',
        "  action s(a: bool, n: str): bool = all { a, lastAction' = n, ghost }",
    ]

    def chain(steps: list[Step], final: bool) -> str:
        text = "init.expect(inv)"
        for st in steps:
            text += f'.then(s({st.expr}, "{st.action}")).expect(inv)'
        if final and trace.outcome is not None:
            text += f'.expect(wf.get({RUN}).pc == "done" and wf.get({RUN}).outcome == "{trace.outcome}")'
        return text

    if prefixes:
        for k in range(1, len(trace.steps) + 1):
            lines.append(f"  run h_{k} = {chain(trace.steps[:k], False)}")
        lines.append(f"  run h_{len(trace.steps) + 1} = {chain(trace.steps, True)}")
    else:
        lines.append(f"  run h_all = {chain(trace.steps, True)}")
    lines.append("}")
    return "\n".join(lines) + "\n"


def _quint_test(quint: str, path: Path, module: str) -> tuple[bool, str]:
    env = dict(os.environ)
    proc = subprocess.run(
        [quint, "test", str(path), "--main", module, "--match", "^h_"],
        capture_output=True, text=True, timeout=QUINT_TIMEOUT, env=env,
    )
    return proc.returncode == 0, proc.stdout + proc.stderr


def _failing_runs(output: str) -> list[int]:
    return sorted(int(m) for m in re.findall(r"^\s+\d+\) h_(\d+):", output, re.MULTILINE))


def _first_error(output: str, run: str) -> str:
    m = re.search(rf"^\s+\d+\) {run}:\n\s+(.*)$", output, re.MULTILINE)
    return m[1].strip() if m else "quint test failed"


def check_trace(name: str, trace: Trace, quint: str, gen_dir: Path, model: Path = MODEL) -> Result:
    gen_dir.mkdir(parents=True, exist_ok=True)
    module = "h_" + re.sub(r"[^A-Za-z0-9]", "_", name)
    path = gen_dir / f"{module}.qnt"
    path.write_text(_module(module, trace, model, gen_dir, prefixes=False), encoding="utf-8")
    ok, out = _quint_test(quint, path, module)
    if ok:
        return Result(name, True, f"accepted ({len(trace.steps)} steps)", trace.variant, len(trace.steps))
    if "h_all" not in out:
        # Quint did not run the test (e.g. the model does not parse).
        raise RuntimeError(f"quint test did not run: {out.strip().splitlines()[-1] if out.strip() else ''}")
    # Find the first failing prefix: its last step is the step that the model does not allow.
    path.write_text(_module(module, trace, model, gen_dir, prefixes=True), encoding="utf-8")
    _, out = _quint_test(quint, path, module)
    failing = _failing_runs(out)
    k = failing[0] if failing else len(trace.steps) + 1
    if k > len(trace.steps):
        return Result(name, False, f"the model outcome differs from the workflow outcome {trace.outcome!r}",
                      trace.variant, k)
    st = trace.steps[k - 1]
    error = _first_error(out, f"h_{k}")
    what = "not allowed by the model" if "Cannot continue" in error else f"model property violated: {error}"
    return Result(name, False, what, trace.variant, k, st.action, st.event)


def check_files(paths: list[Path], quint: str | None, gen_dir: Path = GEN_DIR) -> list[Result]:
    results = []
    for path in paths:
        name = path.stem
        data = path.read_bytes()
        if find_markers(data):
            # FR-016a: never print or keep the content; the name only.
            results.append(Result(name, False, "secret marker in the history (FR-016a); content not shown"))
            continue
        try:
            trace = to_trace(json.loads(data))
        except Unknown as e:
            results.append(Result(name, False, f"not in the model: {e}"))
            continue
        except (ValueError, TypeError, KeyError, AttributeError):
            results.append(Result(name, False, "not a workflow history"))
            continue
        if quint is None:
            raise RuntimeError("quint is not installed (task verify:setup)")
        results.append(check_trace(name, trace, quint, gen_dir))
    return results


def _find_quint(given: str | None) -> str | None:
    if given:
        return given
    bin_dir = os.environ.get("VERIFY_BIN")
    if bin_dir and (Path(bin_dir) / "quint").exists():
        return str(Path(bin_dir) / "quint")
    return shutil.which("quint")


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="Check RunWorkflow histories against the workflow model.")
    sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("check")
    c.add_argument("paths", nargs="+", type=Path)
    c.add_argument("--quint")
    c.add_argument("--gen-dir", type=Path, default=GEN_DIR)
    args = ap.parse_args(argv)
    files: list[Path] = []
    for p in args.paths:
        files += sorted(p.glob("*.json")) if p.is_dir() else [p]
    if not files:
        print("history_trace: no history (*.json) in " + " ".join(map(str, args.paths)))
        return 3
    try:
        results = check_files(files, _find_quint(args.quint), args.gen_dir)
    except (RuntimeError, OSError, subprocess.TimeoutExpired) as e:
        print(f"history_trace: error: {e}")
        return 3
    for r in results:
        print(r.line(), flush=True)
    bad = sum(1 for r in results if not r.ok)
    print(f"history_trace: {len(results) - bad} of {len(results)} histories accepted")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
