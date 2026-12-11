#!/usr/bin/env python3
"""Runtime checks of the environments: verify:probe and verify:runtime (T056).

Contracts: specs/002-formal-verification/contracts/check-cli.md and contracts/invariant-probe.md.
Spec: FR-021 to FR-022b, SC-008.

Commands:
  probe    --context <ctx> --environment <dev|test|prod>
           Reads GET /internal/v1/invariants and GET /internal/v1/health of control-api and
           credential-broker through `kubectl port-forward` (port 8081). Light and read-only: the only
           verification command that runs in prod. Finishes in under 1 minute (SC-008).
  runtime  --context <ctx> --environment <dev|test> [--run-ids-file <file>]
           dev and test only; prod is refused with exit 3 before any kubectl call (FR-022).
           1. probe;
           2. synthetic runs: dev runs tools/e2e/us1_start_stream.sh; test takes the run ids of the
              evals gate (--run-ids-file, required in test: FR-022a checks only the runs of the gate);
           3. exports the workflow history of each run to a temporary directory (temporal-admintools);
           4. `task verify:history DIR=<dir>` (history trace validation);
           5. cross-slice token check: each ended run that scheduled issueRunToken has a completed
              revokeRunToken (P-WF-01);
           6. deletes the directory. Only the results leave the runner (FR-022a). Under 15 minutes.

Each check runs through run_check.py (profile runtime) and writes results/<check-id>.json:
  probe-control-api, probe-credential-broker          kind invariant_probe
  health-control-api, health-credential-broker        kind dependency_health
  history-export, history-trace-runtime, token-revoked   kind history_trace (the results stay per runner)
An undeployed environment (no Service, or the Service belongs to another environment, e.g. dev and prod
share the namespaces on k3s-apps) gives `not_run` with the reason, exit 3.

Exit codes: 0 pass; 1 a count above 0, a dependency not ok, or a failed check; 2 a time budget exceeded;
3 usage or environment error (e.g. an endpoint cannot be reached). The worst code wins: 1, then 2, then 3.

Internal commands (run by run_check.py): read, export, tokens.
Test hooks: VERIFY_KUBECTL (default kubectl), VERIFY_E2E_SCRIPT, VERIFY_HISTORY_CMD ({dir} is replaced),
VERIFY_HISTORY_WAIT_SECONDS (default 120).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

from secret_guard import find_markers

TOOL_DIR = Path(__file__).resolve().parent
ROOT = TOOL_DIR.parent.parent
RUN_CHECK = TOOL_DIR / "run_check.py"

ENVIRONMENTS = ("dev", "test", "prod")
RUNTIME_ENVIRONMENTS = ("dev", "test")  # FR-022: prod runs light checks only
INTERNAL_PORT = 8081  # Service port `ingest` (control-api) and `token-api` (credential-broker)
# Service -> the properties of its probe and the dependencies of its health check (data-model.md).
SERVICES = {
    "control-api": (("P-LIMIT-01", "P-CHUNK-01", "P-CHUNK-02", "P-REC-01"), ("database", "temporal", "worker")),
    "credential-broker": (("P-TOKEN-02", "P-AUDIT-03"), ("database",)),
}
HEALTH_STATUSES = ("ok", "unreachable", "timeout", "stale")
FAILURE_REASONS = ("database_unavailable", "permission_denied", "stale")  # 503 reason codes that mean exit 1
NOT_RUN_REASONS = ("no_probe_yet",)
PROPERTY_RE = re.compile(r"^P-[A-Z]+-\d{2}$")
RUN_ID_RE = re.compile(r"^[0-9A-Za-z][0-9A-Za-z-]{0,63}$")

PROBE_BUDGET_SECONDS = 60  # SC-008
PROBE_CHECK_SECONDS = 15
RUNTIME_BUDGET_SECONDS = 15 * 60  # SC-008, FR-022a
EXPORT_SECONDS = 10 * 60
HISTORY_SECONDS = 3 * 60
TOKENS_SECONDS = 60
PORT_FORWARD_SECONDS = 10
HTTP_TIMEOUT = 5

ISSUE, REVOKE = "issueRunToken", "revokeRunToken"
CLOSED = {
    "workflowexecutioncompleted", "workflowexecutionfailed", "workflowexecutioncanceled",
    "workflowexecutionterminated", "workflowexecutiontimedout", "workflowexecutioncontinuedasnew",
}


class Usage(Exception):
    """Bad arguments (exit 3)."""


def log(msg: str) -> None:
    print(f"runtime: {msg}", file=sys.stderr, flush=True)


def worst(codes) -> int:
    """The worst exit code: 1 (property), then 2 (budget), then 3 (environment), then 0."""
    codes = set(codes)
    for code in (1, 2, 3):
        if code in codes:
            return code
    return 0


def kubectl(context: str) -> list[str]:
    return [os.environ.get("VERIFY_KUBECTL", "kubectl"), "--context", context]


def safe(text: str, limit: int = 200) -> str:
    """One line of tool output for a reason: no secret marker, bounded length."""
    line = (text.strip().splitlines() or [""])[-1][:limit]
    return "(output withheld: secret marker)" if find_markers(line.encode()) else line


# --- results through run_check.py ---------------------------------------------------------------


class Checks:
    def __init__(self, results_dir: Path | None, task: str):
        self.results_dir = results_dir
        self.task = task
        self.codes: list[int] = []

    def _base(self, check_id: str, kind: str) -> list[str]:
        cmd = [sys.executable, str(RUN_CHECK), "--id", check_id, "--kind", kind, "--task", self.task,
               "--profile", "runtime"]
        if self.results_dir is not None:
            cmd += ["--results-dir", str(self.results_dir)]
        return cmd

    def run(self, check_id: str, kind: str, budget: float, command: list[str]) -> int:
        seconds = max(1, int(budget))
        p = subprocess.run([*self._base(check_id, kind), "--budget", f"{seconds}s", "--", *command], check=False)
        self.codes.append(p.returncode)
        return p.returncode

    def not_run(self, check_id: str, kind: str, reason: str) -> int:
        p = subprocess.run([*self._base(check_id, kind), "--not-run", reason], check=False)
        self.codes.append(p.returncode)
        return p.returncode


def this(*args: str) -> list[str]:
    return [sys.executable, str(Path(__file__).resolve()), *args]


# --- environment ---------------------------------------------------------------------------------


def owner_app(meta: dict) -> str | None:
    """The ArgoCD Application of a resource: label tracking or annotation tracking."""
    app = (meta.get("labels") or {}).get("app.kubernetes.io/instance")
    if app:
        return app
    tracking = (meta.get("annotations") or {}).get("argocd.argoproj.io/tracking-id")
    return tracking.split(":", 1)[0] if tracking else None


def deployed(context: str, namespace: str, env: str, svc: str) -> str | None:
    """None if svc runs for env in the cluster; else the not_run reason."""
    p = subprocess.run([*kubectl(context), "-n", namespace, "get", "svc", svc, "-o", "json"],
                       capture_output=True, text=True, check=False, timeout=20)
    if p.returncode != 0:
        if "NotFound" in p.stderr or "not found" in p.stderr:
            return f"environment {env} undeployed: no svc/{svc} in namespace {namespace} of context {context}"
        return f"environment {env} undeployed or unreachable: kubectl: {safe(p.stderr)}"
    try:
        app = owner_app(json.loads(p.stdout).get("metadata") or {})
    except ValueError:
        return f"environment {env} undeployed or unreachable: kubectl printed no JSON for svc/{svc}"
    if app != f"{svc}-{env}":
        return (f"environment {env} undeployed in context {context}: svc/{svc} belongs to "
                f"{app or 'no ArgoCD Application'}, not {svc}-{env}")
    return None


class PortForward:
    """`kubectl port-forward` to a Service on a free local port, bound to 127.0.0.1."""

    def __init__(self, context: str, namespace: str, svc: str, port: int):
        s = socket.socket()
        s.bind(("127.0.0.1", 0))
        lport = s.getsockname()[1]
        s.close()
        self.proc = subprocess.Popen(
            [*kubectl(context), "-n", namespace, "port-forward", "--address", "127.0.0.1",
             f"svc/{svc}", f"{lport}:{port}"],
            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True,
        )
        self.url = f"http://127.0.0.1:{lport}"
        end = time.monotonic() + PORT_FORWARD_SECONDS
        while time.monotonic() < end:
            if self.proc.poll() is not None:
                err = self.proc.stderr.read() if self.proc.stderr else ""
                raise OSError(f"port-forward to svc/{svc} failed: {safe(err)}")
            try:
                with socket.create_connection(("127.0.0.1", lport), timeout=0.2):
                    return
            except OSError:
                time.sleep(0.1)
        self.close()
        raise OSError(f"port-forward to svc/{svc} did not open in {PORT_FORWARD_SECONDS} s")

    def close(self) -> None:
        self.proc.terminate()
        try:
            self.proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait()


# --- read: one endpoint (run by run_check.py) ----------------------------------------------------


def get_json(url: str) -> tuple[int, dict]:
    if not url.startswith("http://127.0.0.1:"):
        raise Usage(f"only a local port-forward URL is read, not {url!r}")
    req = urllib.request.Request(url, headers={"accept": "application/json"})
    try:
        # nosemgrep: python.lang.security.audit.dynamic-urllib-use-detected.dynamic-urllib-use-detected (127.0.0.1 only)
        with urllib.request.urlopen(req, timeout=HTTP_TIMEOUT) as r:
            raw, status = r.read(), r.status
    except urllib.error.HTTPError as e:
        raw, status = e.read(), e.code
    if find_markers(raw):
        raise ValueError("secret marker in the response (FR-016a); response withheld")
    body = json.loads(raw)
    if not isinstance(body, dict):
        raise ValueError("response is not a JSON object")
    return status, body


def check_reason(svc: str, endpoint: str, body: dict) -> int:
    reason = body.get("reason")
    if reason in NOT_RUN_REASONS:
        print(f"{svc} {endpoint}: 503 {reason} (no result yet)")
        return 3
    if reason in FAILURE_REASONS:
        print(f"{svc} {endpoint}: 503 {reason}")
        return 1
    print(f"{svc} {endpoint}: 503 with an unknown reason code (contract: invariant-probe.md)")
    return 1


def read_invariants(svc: str, status: int, body: dict) -> int:
    if status == 503 and "violations" not in body:
        return check_reason(svc, "invariants", body)
    errors = []
    if status != 200:
        errors.append(f"HTTP {status}")
    if body.get("service") != svc:
        errors.append("service field differs")
    if set(body) - {"service", "checkedAt", "violations"}:
        errors.append("unexpected field in the response (contract: counts only)")
    seen, rc = [], 0
    for v in body.get("violations") if isinstance(body.get("violations"), list) else []:
        if not isinstance(v, dict) or set(v) != {"property", "count"}:
            errors.append("a violation entry has other fields than property and count")
            continue
        prop, count = v["property"], v["count"]
        if not isinstance(prop, str) or not PROPERTY_RE.match(prop) or not isinstance(count, int) or count < 0:
            errors.append("a violation entry is not a property id with a count >= 0")
            continue
        seen.append(prop)
        print(f"{svc} {prop} count={count}")
        if count > 0:
            rc = 1
    for prop in SERVICES[svc][0]:
        if prop not in seen:
            errors.append(f"no count for {prop}")
    for e in errors:
        print(f"{svc} invariants: {e}")
    return 1 if errors else rc


def read_health(svc: str, status: int, body: dict) -> int:
    if status == 503 and "dependencies" not in body:
        return check_reason(svc, "health", body)
    errors = []
    if body.get("service") != svc:
        errors.append("service field differs")
    deps = body.get("dependencies") if isinstance(body.get("dependencies"), list) else []
    seen, rc = [], 0
    for d in deps:
        if not isinstance(d, dict) or set(d) - {"name", "status", "checkedAt"} or d.get("status") not in HEALTH_STATUSES:
            errors.append("a dependency entry is not a name with a known status")
            continue
        seen.append(d.get("name"))
        print(f"{svc} {d.get('name')} {d['status']}")
        if d["status"] != "ok":
            rc = 1
    for name in SERVICES[svc][1]:
        if name not in seen:
            errors.append(f"no status for {name}")
    if status == 200 and rc:
        errors.append("HTTP 200 with a dependency that is not ok")
    for e in errors:
        print(f"{svc} health: {e}")
    return 1 if errors else rc


def cmd_read(args) -> int:
    if args.service not in SERVICES:
        raise Usage(f"unknown service {args.service}")
    try:
        status, body = get_json(f"{args.url}/internal/v1/{args.endpoint}")
    except (OSError, urllib.error.URLError) as e:
        print(f"{args.service} {args.endpoint}: not reachable: {safe(str(e))}")
        return 3
    except ValueError as e:
        print(f"{args.service} {args.endpoint}: {e}")
        return 1
    reader = read_invariants if args.endpoint == "invariants" else read_health
    return reader(args.service, status, body)


# --- probe ---------------------------------------------------------------------------------------


def probe(checks: Checks, context: str, namespace: str, env: str) -> list[str]:
    """Run the four probe checks. Return the reasons of the services that are not deployed for env."""
    deadline = time.monotonic() + PROBE_BUDGET_SECONDS
    undeployed = []
    for svc in SERVICES:
        ids = (("probe-" + svc, "invariant_probe", "invariants"), ("health-" + svc, "dependency_health", "health"))
        reason = deployed(context, namespace, env, svc)
        if reason is None:
            try:
                pf = PortForward(context, namespace, svc, INTERNAL_PORT)
            except OSError as e:
                reason = str(e)
            else:
                try:
                    for check_id, kind, endpoint in ids:
                        budget = min(PROBE_CHECK_SECONDS, deadline - time.monotonic())
                        checks.run(check_id, kind, budget,
                                   this("read", "--service", svc, "--endpoint", endpoint, "--url", pf.url))
                finally:
                    pf.close()
                continue
            for check_id, kind, _ in ids:
                checks.not_run(check_id, kind, f"endpoint not reachable: {reason}")
            continue
        undeployed.append(reason)
        for check_id, kind, _ in ids:
            checks.not_run(check_id, kind, reason)
    return undeployed


# --- export: synthetic runs and their histories (run by run_check.py) ---------------------------


def read_run_ids(path: Path) -> list[str]:
    ids = []
    for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = line.strip()
        if not line:
            continue
        if not RUN_ID_RE.match(line):
            raise Usage(f"{path.name} line {n}: not a run id")
        if line not in ids:
            ids.append(line)
    return ids


def show_history(context: str, platform_ns: str, run_id: str) -> tuple[bytes | None, str]:
    p = subprocess.run(
        [*kubectl(context), "-n", platform_ns, "exec", "deploy/temporal-admintools", "--",
         "temporal", "workflow", "show", "--workflow-id", f"run-{run_id}", "--output", "json"],
        capture_output=True, check=False, timeout=60,
    )
    if p.returncode != 0 or not p.stdout.strip():
        return None, safe(p.stderr.decode(errors="replace"))
    return p.stdout, ""


def cmd_export(args) -> int:
    out = Path(args.dir)
    out.mkdir(parents=True, exist_ok=True)
    if args.run_ids_file:
        ids_file = Path(args.run_ids_file)
    else:
        ids_file = Path(args.ids_out)
        ids_file.write_text("", encoding="utf-8")
        script = os.environ.get("VERIFY_E2E_SCRIPT", str(ROOT / "tools/e2e/us1_start_stream.sh"))
        print(f"synthetic runs: {Path(script).name} --context {args.context}", flush=True)
        p = subprocess.run([script, "--context", args.context, "--namespace", args.namespace],
                           env=dict(os.environ, E2E_RUN_IDS_FILE=str(ids_file)), check=False)
        if p.returncode != 0:
            print(f"synthetic runs: {Path(script).name} exited {p.returncode}")
            return 3 if p.returncode == 2 else 1
    try:
        ids = read_run_ids(ids_file)
    except (OSError, Usage) as e:
        print(f"run ids: {e}")
        return 3
    if not ids:
        print("run ids: none; no run to check")
        return 3
    wait = float(os.environ.get("VERIFY_HISTORY_WAIT_SECONDS", "120"))
    pending = list(ids)
    errors: dict[str, str] = {}
    leaked = 0
    end = time.monotonic() + wait
    while pending:
        for run_id in list(pending):
            raw, err = show_history(args.context, args.platform_namespace, run_id)
            if raw is None:
                errors[run_id] = err
                continue
            errors.pop(run_id, None)
            if find_markers(raw):
                # FR-016a: never keep a history with a secret marker; do not print it.
                print(f"run-{run_id}: secret marker in the history (FR-016a); not kept")
                leaked += 1
                pending.remove(run_id)
                continue
            try:
                closed = any(kind in CLOSED for _, kind, _ in events(json.loads(raw)))
            except (ValueError, TypeError, KeyError):
                closed = True  # the history checker reports the bad file
            if closed or time.monotonic() >= end:
                (out / f"run-{run_id}.json").write_bytes(raw)
                pending.remove(run_id)
        if pending and time.monotonic() >= end:
            break
        if pending:
            time.sleep(2)
    for run_id in pending:
        print(f"run-{run_id}: history not readable: {errors.get(run_id, 'unknown')}")
    print(f"exported {len(list(out.glob('*.json')))} of {len(ids)} histories")
    if leaked:
        return 1
    return 3 if pending else 0


# --- the cross-slice token check ----------------------------------------------------------------


def _norm(name: str) -> str:
    name = name.removesuffix("EventAttributes")
    name = re.sub(r"^EVENT_TYPE_", "", name)
    return re.sub(r"[^a-z]", "", name.lower())


def events(doc) -> list[tuple[int, str, dict]]:
    """(event id, normalized type, attributes) of a history: Temporal CLI JSON or the SDK JSON of the replay tests."""
    raw = doc.get("events") if isinstance(doc, dict) else doc
    out = []
    for e in raw:
        attrs_box = e.get("attributes")
        if isinstance(attrs_box, dict) and attrs_box:
            key, attrs = next(iter(attrs_box.items()))
            out.append((int(e["event_id"]), _norm(key), attrs or {}))
        else:
            attrs = next((v for k, v in e.items() if k.endswith("EventAttributes") and isinstance(v, dict)), {})
            out.append((int(e.get("eventId", e.get("event_id"))), _norm(str(e.get("eventType", ""))), attrs))
    return out


def _activity_name(attrs: dict) -> str | None:
    t = attrs.get("activityType") or attrs.get("activity_type") or {}
    return t.get("name") if isinstance(t, dict) else None


def _scheduled_id(attrs: dict) -> int | None:
    v = attrs.get("scheduledEventId", attrs.get("scheduled_event_id"))
    return int(v) if v is not None else None


def token_revoked(doc) -> tuple[bool, str, int | None]:
    """P-WF-01, cross-slice: an ended run that scheduled issueRunToken has a completed revokeRunToken."""
    evs = events(doc)
    scheduled = {eid: _activity_name(a) for eid, kind, a in evs if kind == "activitytaskscheduled"}
    closing = next(((eid, kind) for eid, kind, _ in evs if kind in CLOSED), None)
    if closing is None:
        return False, "the run did not end", evs[-1][0] if evs else None
    if ISSUE not in scheduled.values():
        return True, "no token issued", closing[0]
    revoked = any(
        kind == "activitytaskcompleted" and scheduled.get(_scheduled_id(a)) == REVOKE for _, kind, a in evs
    )
    if not revoked:
        return False, f"token not revoked: {ISSUE} scheduled, no completed {REVOKE}", closing[0]
    return True, "token revoked", closing[0]


def cmd_tokens(args) -> int:
    files = sorted(Path(args.dir).glob("*.json"))
    if not files:
        print("no exported history")
        return 3
    rc = 0
    for f in files:
        try:
            ok, reason, event = token_revoked(json.loads(f.read_bytes()))
        except (ValueError, TypeError, KeyError, AttributeError):
            ok, reason, event = False, "not a workflow history", None
        print(f"{f.stem} {'pass' if ok else 'fail'} P-WF-01 step={event} {reason}")
        if not ok:
            rc = 1
    return rc


# --- runtime -------------------------------------------------------------------------------------


def cmd_probe(args) -> int:
    checks = Checks(args.results_dir, "task verify:probe")
    probe(checks, args.context, args.namespace, args.environment)
    return worst(checks.codes)


def cmd_runtime(args) -> int:
    if args.environment not in RUNTIME_ENVIRONMENTS:
        raise Usage(f"verify:runtime runs in {' and '.join(RUNTIME_ENVIRONMENTS)} only, not {args.environment}; "
                    "prod runs only the light checks: task verify:probe (FR-022)")
    if args.environment == "test" and not args.run_ids_file:
        raise Usage("test checks only the runs of the evals gate: give --run-ids-file (FR-022a)")
    if args.run_ids_file and not Path(args.run_ids_file).is_file():
        raise Usage(f"--run-ids-file {args.run_ids_file}: no such file")
    deadline = time.monotonic() + RUNTIME_BUDGET_SECONDS
    env = args.environment
    checks = Checks(args.results_dir, "task verify:runtime")
    export_id, history_id, tokens_id = "history-export", "history-trace-runtime", "token-revoked"

    undeployed = probe(checks, args.context, args.namespace, env)
    if undeployed:
        for check_id in (export_id, history_id, tokens_id):
            checks.not_run(check_id, "history_trace", undeployed[0])
        return worst(checks.codes)

    tmp = Path(tempfile.mkdtemp(prefix="verify-runtime-"))
    hist = tmp / "histories"
    try:
        command = this("export", "--context", args.context, "--namespace", args.namespace,
                       "--platform-namespace", args.platform_namespace, "--dir", str(hist),
                       "--ids-out", str(tmp / "run-ids"))
        if args.run_ids_file:
            command += ["--run-ids-file", str(Path(args.run_ids_file).resolve())]
        code = checks.run(export_id, "history_trace", min(EXPORT_SECONDS, deadline - time.monotonic()), command)
        if code != 0:
            for check_id in (history_id, tokens_id):
                checks.not_run(check_id, "history_trace", f"no exported histories: {export_id} exited {code}")
        else:
            history_cmd = os.environ.get(
                "VERIFY_HISTORY_CMD", f"task --exit-code --taskfile {ROOT / 'Taskfile.yml'} verify:history DIR={{dir}}"
            )
            checks.run(history_id, "history_trace", min(HISTORY_SECONDS, deadline - time.monotonic()),
                       [part.replace("{dir}", str(hist)) for part in shlex.split(history_cmd)])
            checks.run(tokens_id, "history_trace", min(TOKENS_SECONDS, deadline - time.monotonic()),
                       this("tokens", "--dir", str(hist)))
    finally:
        # FR-022a: the exported histories stay on this runner and are deleted here.
        shutil.rmtree(tmp, ignore_errors=True)
    if tmp.exists():
        log(f"could not delete {tmp}; delete it by hand (it holds workflow histories)")
        return worst([*checks.codes, 3])
    return worst(checks.codes)


class Parser(argparse.ArgumentParser):
    def error(self, message):
        raise Usage(message)


def parse(argv: list[str]) -> argparse.Namespace:
    p = Parser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True, parser_class=Parser)

    def target(s):
        s.add_argument("--context", required=True, help="kube context; the current context is never used")
        s.add_argument("--environment", required=True, choices=ENVIRONMENTS)
        s.add_argument("--namespace", default="agents", help="namespace of the services (default agents)")
        s.add_argument("--results-dir", type=Path, help="default: tools/verification/results")

    s = sub.add_parser("probe", help="read the invariant and health endpoints (dev, test, prod)")
    target(s)
    s.set_defaults(func=cmd_probe)

    s = sub.add_parser("runtime", help="probe, synthetic runs, history validation, token check (dev, test)")
    target(s)
    s.add_argument("--platform-namespace", default="platform", help="namespace of Temporal (default platform)")
    s.add_argument("--run-ids-file", help="run ids, one per line, e.g. of the evals gate; required in test")
    s.set_defaults(func=cmd_runtime)

    s = sub.add_parser("read", help="internal: read one endpoint")
    s.add_argument("--service", required=True)
    s.add_argument("--endpoint", required=True, choices=("invariants", "health"))
    s.add_argument("--url", required=True)
    s.set_defaults(func=cmd_read)

    s = sub.add_parser("export", help="internal: synthetic runs and history export")
    s.add_argument("--context", required=True)
    s.add_argument("--namespace", default="agents")
    s.add_argument("--platform-namespace", default="platform")
    s.add_argument("--dir", required=True)
    s.add_argument("--ids-out", required=True)
    s.add_argument("--run-ids-file")
    s.set_defaults(func=cmd_export)

    s = sub.add_parser("tokens", help="internal: cross-slice token check over exported histories")
    s.add_argument("--dir", required=True)
    s.set_defaults(func=cmd_tokens)
    return p.parse_args(argv)


def main(argv: list[str]) -> int:
    try:
        args = parse(argv)
        return args.func(args)
    except Usage as e:
        log(f"error: {e}")
        return 3


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
