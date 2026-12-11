#!/usr/bin/env python3
"""Eval harness for the budgets (research R13, T081, T082).

Commands:
  measure  Measure a deployed stack with the mock model; write a results JSON file.
  budgets  Apply the rubric (RUBRIC.md) to a baseline results file; write the budgets into
           each service.yaml.
  check    Compare the result of each environment with the budgets of the same environment.
           Exit 1 on a regression beyond the tolerance (the CI gate).
  wait-deployed  Wait until the Deployments of an environment run the image digests of its
           overlays (after a promotion and the ArgoCD sync).
  gate     measure, then check, for one environment.

Per environment: `measure` writes results/<env>-latest.json. `check` compares it with the budgets
from results/<env>-baseline.json (rubric, RUBRIC.md). The reference environment (dev) writes its
budgets into each service.yaml (`budgets`); its check also fails if service.yaml differs.

Measures (all with the mock model, never with a real model):
  - idle CPU and memory per service (metrics-server, no running run);
  - memory per running run, with the microVM (node memory with K running runs minus the idle
    node memory, divided by K; optional: the sum of the VM process RSS on the node);
  - time to first output (POST /v1/runs until the first `chunk` event of the event stream);
  - stop latency (POST /v1/runs/{id}/stop until the `stopped` state event).

The context of the cluster and the environment are always given explicitly (--context,
--environment). The current kubectl context is never used, so the harness cannot measure the
wrong cluster. The mock model is test-only: the harness refuses the environment prod.

Standard library only (Python 3.11+), except `budgets` and `check`, which read service.yaml
with PyYAML (tools/knowledge-requirements.txt).
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import math
import os
import re
import socket
import statistics
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
RESULTS_DIR = Path(__file__).resolve().parent / "results"
# The environment whose baseline sets the budgets in each service.yaml (RUBRIC.md).
REFERENCE_ENVIRONMENT = "dev"
# The mock model is test-only: never measure these environments.
NEVER_MEASURE = {"prod"}
SERVICES = {
    "control-api": REPO / "services/control-api/service.yaml",
    "agent-runtime": REPO / "services/agent-runtime/service.yaml",
    "credential-broker": REPO / "services/credential-broker/service.yaml",
}

# Which budget each service owns. The end-to-end latencies belong to control-api (the public
# API measures them); the memory per run belongs to agent-runtime (it creates the sandbox pod).
OWNED = {
    "control-api": [
        "idle_memory_mib",
        "idle_cpu_millicores",
        "time_to_first_output_ms",
        "stop_latency_ms",
    ],
    "agent-runtime": ["idle_memory_mib", "idle_cpu_millicores", "run_memory_mib"],
    "credential-broker": ["idle_memory_mib", "idle_cpu_millicores"],
}


# --- rubric (RUBRIC.md) ---------------------------------------------------------------------

# kind -> (headroom factor, rounding step, floor)
RUBRIC = {
    "memory": (1.25, 8, 16),
    "cpu": (2.0, 5, 10),
    "latency": (1.5, 100, 500),
}
KIND = {
    "idle_memory_mib": "memory",
    "run_memory_mib": "memory",
    "idle_cpu_millicores": "cpu",
    "time_to_first_output_ms": "latency",
    "stop_latency_ms": "latency",
}


def budget_for(key: str, measured: float) -> int:
    """Budget = measured x headroom, rounded up to the step, not below the floor."""
    factor, step, floor = RUBRIC[KIND[key]]
    value = math.ceil(measured * factor / step) * step
    return int(max(value, floor))


def measured_values(results: dict) -> dict[str, dict[str, float]]:
    """The value that the rubric and the gate use, per service and budget key."""
    out: dict[str, dict[str, float]] = {}
    idle = results["idle"]
    for svc, keys in OWNED.items():
        vals: dict[str, float] = {}
        for key in keys:
            if key == "idle_memory_mib":
                vals[key] = idle[svc]["memory_mib_max"]
            elif key == "idle_cpu_millicores":
                vals[key] = idle[svc]["cpu_millicores_max"]
            elif key == "time_to_first_output_ms":
                vals[key] = results["time_to_first_output_ms"]["p90"]
            elif key == "stop_latency_ms":
                vals[key] = results["stop_latency_ms"]["p90"]
            elif key == "run_memory_mib":
                # The larger of the node delta and the microVM process RSS (if measured).
                mem = results["run_memory"]
                vals[key] = max(mem["per_run_mib"], mem.get("vm_rss_per_run_mib", 0))
        out[svc] = vals
    return out


def percentile(values: list[float], p: float) -> float:
    """Nearest-rank percentile (p in 0..100)."""
    if not values:
        raise ValueError("no values")
    s = sorted(values)
    rank = max(1, math.ceil(p / 100 * len(s)))
    return s[rank - 1]


def summary(values: list[float]) -> dict:
    return {
        "n": len(values),
        "samples": [round(v, 1) for v in values],
        "p50": round(percentile(values, 50), 1),
        "p90": round(percentile(values, 90), 1),
        "max": round(max(values), 1),
        "mean": round(statistics.fmean(values), 1),
    }


# --- service.yaml -----------------------------------------------------------------------------

BUDGET_HEADER = (
    "  # From the evals (tools/evals, rubric tools/evals/RUBRIC.md). Do not set by hand:\n"
    "  # run `task evals:budgets`. CI fails if a result exceeds a budget (`task evals:check`).\n"
)


def render_budgets(svc: str, budgets: dict[str, int], source: str) -> str:
    lines = ["budgets:\n", BUDGET_HEADER, f"  # Baseline: {source}\n"]
    for key in OWNED[svc]:
        lines.append(f"  {key}: {budgets[key]}\n")
    return "".join(lines)


def replace_budgets_block(text: str, block: str) -> str:
    """Replace the top-level `budgets:` block (up to the next top-level key) with `block`."""
    m = re.search(r"^budgets:.*?(?=^\S|\Z)", text, flags=re.S | re.M)
    if not m:
        raise ValueError("no top-level `budgets:` key")
    return text[: m.start()] + block + text[m.end() :]


def read_budgets(path: Path) -> dict:
    import yaml  # PyYAML: tools/knowledge-requirements.txt

    data = yaml.safe_load(path.read_text())
    return data.get("budgets") or {}


# --- commands: budgets, check ------------------------------------------------------------------


def cmd_budgets(args: argparse.Namespace) -> int:
    results = json.loads(Path(args.results).read_text())
    if results["meta"]["environment"] != REFERENCE_ENVIRONMENT:
        print(f"service.yaml holds the budgets of {REFERENCE_ENVIRONMENT} only (RUBRIC.md).",
              file=sys.stderr)
        return 2
    vals = measured_values(results)
    path = Path(args.results).resolve()
    shown = path.relative_to(REPO) if path.is_relative_to(REPO) else path
    source = (
        f"{shown} ({results['meta']['environment']}, {results['meta']['date']},"
        f" commit {results['meta']['commit']})"
    )
    for svc, path in SERVICES.items():
        budgets = {k: budget_for(k, v) for k, v in vals[svc].items()}
        text = replace_budgets_block(path.read_text(), render_budgets(svc, budgets, source))
        path.write_text(text)
        print(f"{svc}: {budgets}")
    return 0


def check(results: dict, budgets: dict[str, dict]) -> list[str]:
    """Return one line per regression (measured value above its budget)."""
    failures = []
    vals = measured_values(results)
    for svc, keys in OWNED.items():
        for key in keys:
            budget = budgets.get(svc, {}).get(key)
            if not isinstance(budget, (int, float)):
                failures.append(f"{svc}.{key}: no budget in service.yaml")
                continue
            measured = vals[svc][key]
            if measured > budget:
                failures.append(f"{svc}.{key}: measured {measured} > budget {budget}")
    return failures


def results_path(env: str, kind: str) -> Path:
    """results/<env>-<kind>.json; kind is `latest` (last result) or `baseline`."""
    return RESULTS_DIR / f"{env}-{kind}.json"


def rubric_budgets(results: dict) -> dict[str, dict[str, int]]:
    """The budgets that the rubric gives for a baseline result, per service."""
    return {
        svc: {k: budget_for(k, v) for k, v in vals.items()}
        for svc, vals in measured_values(results).items()
    }


def uses_node_exec(results: dict) -> bool:
    return "vm_rss_per_run_mib" in results["run_memory"]


def check_environment(
    env: str, results: dict, baseline: dict | None, service_budgets: dict[str, dict]
) -> list[str]:
    """Compare a result of `env` with the budgets from the baseline of `env` (RUBRIC.md, Gate).

    For the reference environment, the budgets in service.yaml must equal the rubric of its
    baseline. For the other environments, service.yaml does not apply."""
    failures = []
    got = results["meta"].get("environment")
    if got != env:
        failures.append(f"{env}: the result is of environment {got!r}")
    if baseline is None:
        return [*failures, f"{env}: no baseline; review a result, then copy it to"
                f" {results_path(env, 'baseline').relative_to(REPO)}"]
    got = baseline["meta"].get("environment")
    if got != env:
        failures.append(f"{env}: the baseline is of environment {got!r}")
    if uses_node_exec(results) != uses_node_exec(baseline):
        failures.append(f"{env}: the result and the baseline differ in the --node-exec choice")
    budgets = rubric_budgets(baseline)
    if env == REFERENCE_ENVIRONMENT:
        for svc, keys in OWNED.items():
            declared = {k: service_budgets.get(svc, {}).get(k) for k in keys}
            if declared != budgets[svc]:
                failures.append(f"{svc}: service.yaml budgets {declared} differ from the rubric"
                                f" of the {env} baseline {budgets[svc]}; run `task evals:budgets`")
    return failures + [f"{env}: {f}" for f in check(results, budgets)]


def read_json(path: Path) -> dict | None:
    return json.loads(path.read_text()) if path.exists() else None


def check_and_report(env: str, results: dict, baseline: dict | None) -> int:
    service_budgets = {svc: read_budgets(path) for svc, path in SERVICES.items()}
    failures = check_environment(env, results, baseline, service_budgets)
    vals = measured_values(results)
    budgets = rubric_budgets(baseline) if baseline else {}
    for svc, keys in OWNED.items():
        for key in keys:
            print(f"{env} {svc}.{key}: measured {vals[svc][key]},"
                  f" budget {budgets.get(svc, {}).get(key)}")
    for f in failures:
        print(f"FAIL  {f}", file=sys.stderr)
    if failures:
        print(f"{env}: {len(failures)} failure(s).", file=sys.stderr)
        return 1
    print(f"{env}: all results are within the budgets.")
    return 0


def cmd_check(args: argparse.Namespace) -> int:
    envs = args.environment or sorted(
        p.name.removesuffix("-latest.json") for p in RESULTS_DIR.glob("*-latest.json")
    )
    if not envs:
        print(f"No result in {RESULTS_DIR}.", file=sys.stderr)
        return 1
    if (args.results or args.baseline) and len(envs) != 1:
        print("--results and --baseline need exactly one --environment.", file=sys.stderr)
        return 2
    status = 0
    for env in envs:
        results = read_json(Path(args.results) if args.results else results_path(env, "latest"))
        if results is None:
            print(f"FAIL  {env}: no result", file=sys.stderr)
            status = 1
            continue
        baseline = read_json(Path(args.baseline) if args.baseline else results_path(env, "baseline"))
        status |= check_and_report(env, results, baseline)
    return status


# --- measurement helpers ---------------------------------------------------------------------


class Kube:
    def __init__(self, context: str, namespace: str, sandbox_ns: str):
        self.base = ["kubectl", "--context", context]
        self.ns = namespace
        self.sandbox_ns = sandbox_ns

    def run(self, *args: str, check: bool = True) -> str:
        p = subprocess.run([*self.base, *args], capture_output=True, text=True, check=False)
        if check and p.returncode != 0:
            raise RuntimeError(f"kubectl {' '.join(args)}: {p.stderr.strip()}")
        return p.stdout

    def raw(self, path: str) -> dict:
        return json.loads(self.run("get", "--raw", path))

    def pod_metrics(self) -> dict[str, tuple[float, float]]:
        """Pod name -> (cpu millicores, memory MiB), summed over containers."""
        data = self.raw(f"/apis/metrics.k8s.io/v1beta1/namespaces/{self.ns}/pods")
        out = {}
        for item in data["items"]:
            cpu = sum(parse_cpu(c["usage"]["cpu"]) for c in item["containers"])
            mem = sum(parse_mem(c["usage"]["memory"]) for c in item["containers"])
            out[item["metadata"]["name"]] = (cpu, mem)
        return out

    def node_metrics(self) -> dict[str, tuple[float, float, str]]:
        """Node name -> (cpu millicores, memory MiB, sample timestamp)."""
        data = self.raw("/apis/metrics.k8s.io/v1beta1/nodes")
        return {
            i["metadata"]["name"]: (
                parse_cpu(i["usage"]["cpu"]),
                parse_mem(i["usage"]["memory"]),
                i["timestamp"],
            )
            for i in data["items"]
        }

    def sandbox_pods(self) -> list[str]:
        out = self.run("-n", self.sandbox_ns, "get", "pods", "-o", "name", check=False)
        return [line for line in out.split() if line.startswith("pod/run-")]

    def service_of(self, pod: str) -> str | None:
        for svc in SERVICES:
            if pod.startswith(svc + "-"):
                return svc
        return None


def parse_cpu(q: str) -> float:
    """Kubernetes CPU quantity -> millicores."""
    if q.endswith("n"):
        return int(q[:-1]) / 1e6
    if q.endswith("u"):
        return int(q[:-1]) / 1e3
    if q.endswith("m"):
        return float(q[:-1])
    return float(q) * 1000


def parse_mem(q: str) -> float:
    """Kubernetes memory quantity -> MiB."""
    units = {"Ki": 1 / 1024, "Mi": 1, "Gi": 1024, "K": 1e3 / 2**20, "M": 1e6 / 2**20, "G": 1e9 / 2**20}
    for suffix, f in units.items():
        if q.endswith(suffix):
            return float(q[: -len(suffix)]) * f
    return float(q) / 2**20


class PortForward:
    """`kubectl port-forward` to a service on a free local port, bound to 127.0.0.1."""

    def __init__(self, kube: Kube, svc: str, port: int):
        s = socket.socket()
        s.bind(("127.0.0.1", 0))
        self.lport = s.getsockname()[1]
        s.close()
        self.proc = subprocess.Popen(
            [*kube.base, "-n", kube.ns, "port-forward", "--address", "127.0.0.1",
             f"svc/{svc}", f"{self.lport}:{port}"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        self.url = f"http://127.0.0.1:{self.lport}"
        for _ in range(50):
            try:
                with socket.create_connection(("127.0.0.1", self.lport), timeout=0.2):
                    return
            except OSError:
                time.sleep(0.2)
        raise RuntimeError(f"port-forward to svc/{svc} did not open")

    def close(self) -> None:
        self.proc.terminate()
        try:
            self.proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            self.proc.kill()


def http_url(url: str) -> str:
    """Return url if its scheme is http or https; urllib also opens file: and ftp: URLs."""
    if urllib.parse.urlsplit(url).scheme not in ("http", "https"):
        raise ValueError(f"not an http(s) URL: {url}")
    return url


def http(method: str, url: str, body: dict | None = None, timeout: float = 30) -> tuple[int, dict]:
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(http_url(url), data=data, method=method)
    if data is not None:
        req.add_header("content-type", "application/json")
    try:
        # nosemgrep: python.lang.security.audit.dynamic-urllib-use-detected.dynamic-urllib-use-detected (http_url allows only http and https)
        with urllib.request.urlopen(req, timeout=timeout) as r:
            raw = r.read()
            return r.status, (json.loads(raw) if raw else {})
    except urllib.error.HTTPError as e:
        raw = e.read()
        try:
            return e.code, json.loads(raw)
        except ValueError:
            return e.code, {}


class EventStream(threading.Thread):
    """Reads GET /v1/runs/{id}/events; records the arrival time of the first chunk and of each
    state event (time.monotonic())."""

    def __init__(self, api: str, run_id: str, timeout: float):
        super().__init__(daemon=True)
        self.url = f"{api}/v1/runs/{run_id}/events"
        self.timeout = timeout
        self.first_chunk: float | None = None
        self.last_chunk: float | None = None
        self.states: list[tuple[str, float]] = []
        self.error: str | None = None
        self.opened = threading.Event()

    def run(self) -> None:
        try:
            req = urllib.request.Request(http_url(self.url), headers={"accept": "text/event-stream"})
            # nosemgrep: python.lang.security.audit.dynamic-urllib-use-detected.dynamic-urllib-use-detected (http_url allows only http and https)
            with urllib.request.urlopen(req, timeout=self.timeout) as r:
                self.opened.set()
                event = None
                for raw in r:
                    line = raw.decode().rstrip("\r\n")
                    if line.startswith("event:"):
                        event = line[6:].strip()
                    elif line.startswith("data:") and event is not None:
                        now = time.monotonic()
                        if event == "chunk":
                            self.first_chunk = self.first_chunk or now
                            self.last_chunk = now
                        elif event == "state":
                            self.states.append((json.loads(line[5:])["state"], now))
                    elif line == "":
                        event = None
        except Exception as e:  # noqa: BLE001 - recorded; the caller decides
            self.error = str(e)
        finally:
            self.opened.set()


class Stack:
    def __init__(self, args: argparse.Namespace):
        self.kube = Kube(args.context, args.namespace, args.sandbox_namespace)
        self.forwards: list[PortForward] = []
        self.api = args.api_url or self._forward("control-api", 8080)
        self.mock = args.mock_url or self._forward("mock-model", 8089)
        self.run_ids: list[str] = []
        self.timeout = args.run_timeout

    def _forward(self, svc: str, port: int) -> str:
        pf = PortForward(self.kube, svc, port)
        self.forwards.append(pf)
        return pf.url

    def mock_reply(self, text: str, chunks: int, delay_ms: int) -> None:
        status, _ = http("POST", f"{self.mock}/_mock/reply",
                         {"text": text, "chunks": chunks, "chunkDelayMs": delay_ms})
        if status != 200:
            raise RuntimeError(f"mock reply: HTTP {status}")

    def mock_reset(self) -> None:
        http("DELETE", f"{self.mock}/_mock/behavior")

    def start(self, prompt: str) -> str:
        status, body = http("POST", f"{self.api}/v1/runs", {"prompt": prompt})
        if status not in (200, 201, 202):
            raise RuntimeError(f"start: HTTP {status} {body}")
        self.run_ids.append(body["id"])
        return body["id"]

    def stop(self, run_id: str) -> int:
        status, _ = http("POST", f"{self.api}/v1/runs/{run_id}/stop")
        return status

    def state(self, run_id: str) -> str:
        _, body = http("GET", f"{self.api}/v1/runs/{run_id}")
        return body.get("state", "")

    def wait_final(self, run_id: str) -> str:
        end = time.monotonic() + self.timeout
        while time.monotonic() < end:
            s = self.state(run_id)
            if s in ("completed", "failed", "stopped"):
                return s
            time.sleep(0.25)
        raise RuntimeError(f"run {run_id} did not end in {self.timeout} s")

    def wait_no_sandbox(self, limit: float = 120) -> None:
        end = time.monotonic() + limit
        while self.kube.sandbox_pods():
            if time.monotonic() > end:
                raise RuntimeError("sandbox pods remain")
            time.sleep(1)

    def close(self) -> None:
        self.mock_reset()
        for run_id in self.run_ids:
            if self.state(run_id) == "running":
                self.stop(run_id)
        for pf in self.forwards:
            pf.close()


def log(msg: str) -> None:
    print(f"[{dt.datetime.now().strftime('%H:%M:%S')}] {msg}", file=sys.stderr, flush=True)


def wait_metrics_refresh(kube: Kube, after: str | None, limit: float = 90) -> None:
    """Wait until metrics-server has a node sample newer than `after` (a timestamp)."""
    end = time.monotonic() + limit
    while time.monotonic() < end:
        stamps = {v[2] for v in kube.node_metrics().values()}
        if after is None or all(s > after for s in stamps):
            return
        time.sleep(2)
    raise RuntimeError("metrics-server gave no new sample")


def settle(kube: Kube, rounds: int) -> None:
    """Wait for `rounds` new metrics-server samples."""
    stamp = max(v[2] for v in kube.node_metrics().values())
    for _ in range(rounds):
        wait_metrics_refresh(kube, stamp)
        stamp = max(v[2] for v in kube.node_metrics().values())


# --- measurements ----------------------------------------------------------------------------


def measure_idle(stack: Stack, samples: int) -> dict:
    kube = stack.kube
    if kube.sandbox_pods():
        raise RuntimeError("sandbox pods exist: the stack is not idle")
    per_svc: dict[str, dict[str, list[float]]] = {s: {"cpu": [], "mem": []} for s in SERVICES}
    stamp = None
    for i in range(samples):
        wait_metrics_refresh(kube, stamp)
        stamp = max(v[2] for v in kube.node_metrics().values())
        pods = kube.pod_metrics()
        for pod, (cpu, mem) in pods.items():
            svc = kube.service_of(pod)
            if svc:
                per_svc[svc]["cpu"].append(cpu)
                per_svc[svc]["mem"].append(mem)
        log(f"idle sample {i + 1}/{samples}")
    out = {}
    for svc, v in per_svc.items():
        if not v["mem"]:
            raise RuntimeError(f"no metrics for {svc}")
        out[svc] = {
            "memory_mib_max": round(max(v["mem"]), 1),
            "memory_mib_mean": round(statistics.fmean(v["mem"]), 1),
            "cpu_millicores_max": round(max(v["cpu"]), 1),
            "cpu_millicores_mean": round(statistics.fmean(v["cpu"]), 1),
            "samples": len(v["mem"]),
        }
    return out


def measure_ttfo(stack: Stack, n: int, warmup: int = 1) -> dict:
    """p90 of n runs. The first `warmup` runs are not counted: after a promotion the node pulls
    the new runner image on the first run (about 18 s on k3s-ci), which is not the run start."""
    stack.mock_reply("eval: first output.", 5, 20)
    values = []
    for i in range(warmup + n):
        t0 = time.monotonic()
        run_id = stack.start(f"eval ttfo {i}")
        es = EventStream(stack.api, run_id, stack.timeout)
        es.start()
        es.join(stack.timeout)
        if es.first_chunk is None:
            raise RuntimeError(f"run {run_id}: no chunk ({es.error or es.states})")
        values.append((es.first_chunk - t0) * 1000)
        if stack.wait_final(run_id) != "completed":
            raise RuntimeError(f"run {run_id} did not complete")
        if i < warmup:
            log(f"time to first output, warm-up {i + 1}/{warmup}: {values.pop():.0f} ms (not counted)")
        else:
            log(f"time to first output {i - warmup + 1}/{n}: {values[-1]:.0f} ms")
        stack.wait_no_sandbox()
    return summary(values)


def measure_stop(stack: Stack, n: int) -> dict:
    # A long answer: 600 parts x 100 ms = 60 s, so the stop always hits a streaming run.
    stack.mock_reply("eval stop. " * 60, 600, 100)
    values, quiet_ok, pod_gone = [], 0, []
    for i in range(n):
        run_id = stack.start(f"eval stop {i}")
        es = EventStream(stack.api, run_id, stack.timeout)
        es.start()
        end = time.monotonic() + stack.timeout
        while es.first_chunk is None and time.monotonic() < end and es.is_alive():
            time.sleep(0.05)
        if es.first_chunk is None:
            raise RuntimeError(f"run {run_id}: no chunk before the stop")
        time.sleep(1)  # let some text stream
        t0 = time.monotonic()
        status = stack.stop(run_id)
        if status not in (200, 202):
            raise RuntimeError(f"stop {run_id}: HTTP {status}")
        es.join(stack.timeout)
        stopped = [t for s, t in es.states if s == "stopped"]
        if not stopped:
            raise RuntimeError(f"run {run_id}: no `stopped` event ({es.error or es.states})")
        values.append((stopped[0] - t0) * 1000)
        if es.last_chunk is None or es.last_chunk <= stopped[0]:
            quiet_ok += 1
        stack.wait_no_sandbox()
        pod_gone.append((time.monotonic() - t0) * 1000)
        log(f"stop latency {i + 1}/{n}: {values[-1]:.0f} ms (pod gone {pod_gone[-1]:.0f} ms)")
    out = summary(values)
    out["no_text_after_stopped"] = f"{quiet_ok}/{n}"
    out["sandbox_pod_gone_ms"] = summary(pod_gone)
    return out


def node_exec_rss(cmd: str | None, pattern: str) -> float | None:
    """Sum of RSS (MiB) of node processes whose command matches `pattern`, via `cmd` (a prefix
    that runs a command on the node, e.g. `wsl.exe -d k3s-dev -u root --`)."""
    if not cmd:
        return None
    p = subprocess.run(
        [*cmd.split(), "ps", "-eo", "rss=,args="], capture_output=True, text=True, check=False
    )
    total = 0
    for line in p.stdout.replace("\0", "").splitlines():
        parts = line.strip().split(None, 1)
        if len(parts) == 2 and re.search(pattern, parts[1]):
            total += int(parts[0])
    return round(total / 1024, 1)


def measure_run_memory(stack: Stack, k: int, node_exec: str | None, vm_pattern: str) -> dict:
    kube = stack.kube
    stack.wait_no_sandbox()
    settle(kube, 2)
    idle_node = {n: v[1] for n, v in kube.node_metrics().items()}
    idle_vm = node_exec_rss(node_exec, vm_pattern)
    # Long enough to outlast the settle below: 900 parts x 100 ms = 90 s.
    stack.mock_reply("eval memory. " * 60, 900, 100)
    ids, streams = [], []
    for i in range(k):
        run_id = stack.start(f"eval memory {i}")
        es = EventStream(stack.api, run_id, stack.timeout)
        es.start()
        ids.append(run_id)
        streams.append(es)
    end = time.monotonic() + stack.timeout
    while any(es.first_chunk is None for es in streams) and time.monotonic() < end:
        time.sleep(0.2)
    if any(es.first_chunk is None for es in streams):
        raise RuntimeError("not all runs streamed")
    log(f"{k} runs are streaming; waiting for two metrics samples")
    settle(kube, 2)
    busy_node = {n: v[1] for n, v in kube.node_metrics().items()}
    busy_vm = node_exec_rss(node_exec, vm_pattern)
    running = sum(1 for r in ids if stack.state(r) == "running")
    for r in ids:
        stack.stop(r)
    for r in ids:
        stack.wait_final(r)
    if running != k:
        raise RuntimeError(f"only {running} of {k} runs ran through the sample")
    delta = sum(busy_node.values()) - sum(idle_node.values())
    out = {
        "runs": k,
        "node_idle_mib": round(sum(idle_node.values()), 1),
        "node_busy_mib": round(sum(busy_node.values()), 1),
        "per_run_mib": round(delta / k, 1),
    }
    if idle_vm is not None and busy_vm is not None:
        out["vm_process_pattern"] = vm_pattern
        out["vm_rss_per_run_mib"] = round((busy_vm - idle_vm) / k, 1)
    stack.wait_no_sandbox()
    return out


def git_commit() -> str:
    p = subprocess.run(["git", "-C", str(REPO), "rev-parse", "--short", "HEAD"],
                       capture_output=True, text=True, check=False)
    dirty = subprocess.run(["git", "-C", str(REPO), "status", "--porcelain"],
                           capture_output=True, text=True, check=False).stdout.strip()
    return p.stdout.strip() + ("+dirty" if dirty else "")


def target_error(args: argparse.Namespace) -> str | None:
    """Why the harness must not touch the target cluster, or None."""
    if not args.context:
        return "Give the kube context: --context <ctx> or EVAL_KUBE_CONTEXT."
    if not args.environment:
        return "Give the environment: --environment <env> or EVAL_ENVIRONMENT."
    if args.environment in NEVER_MEASURE:
        return f"Never measure {args.environment}: the harness uses the test-only mock model."
    return None


def write_run_ids(path: Path, run_ids: list[str]) -> None:
    """The IDs of the runs this measure started, one per line: `task verify:runtime --run-ids-file`
    checks only these runs (spec 002 FR-022a). Run IDs only: no prompt, no output."""
    path.write_text("".join(f"{r}\n" for r in run_ids), encoding="utf-8")


def cmd_measure(args: argparse.Namespace) -> int:
    if error := target_error(args):
        print(error, file=sys.stderr)
        return 2
    stack = Stack(args)
    started = time.monotonic()
    try:
        stack.mock_reset()
        log("idle")
        idle = measure_idle(stack, args.idle_samples)
        log("time to first output")
        ttfo = measure_ttfo(stack, args.runs, args.warmup_runs)
        log("stop latency")
        stop = measure_stop(stack, args.runs)
        log("memory per run")
        mem = measure_run_memory(stack, args.concurrent, args.node_exec, args.vm_pattern)
    finally:
        stack.close()
        if args.run_ids_out:
            write_run_ids(Path(args.run_ids_out), stack.run_ids)
    nodes = stack.kube.raw("/api/v1/nodes")["items"]
    results = {
        "meta": {
            "environment": args.environment,
            "context": args.context,
            "date": dt.date.today().isoformat(),
            "commit": git_commit(),
            "duration_s": round(time.monotonic() - started),
            "nodes": [
                {
                    "name": n["metadata"]["name"],
                    "cpu": n["status"]["capacity"]["cpu"],
                    "memory": n["status"]["capacity"]["memory"],
                    "kubelet": n["status"]["nodeInfo"]["kubeletVersion"],
                }
                for n in nodes
            ],
            "model": "mock-model",
        },
        "idle": idle,
        "time_to_first_output_ms": ttfo,
        "stop_latency_ms": stop,
        "run_memory": mem,
    }
    text = json.dumps(results, indent=2) + "\n"
    if args.out == "-":
        sys.stdout.write(text)
    else:
        out = Path(args.out) if args.out else results_path(args.environment, "latest")
        out.write_text(text)
        log(f"results: {out}")
    return 0


def cmd_gate(args: argparse.Namespace) -> int:
    """Measure one environment, then check the result against the baseline of that environment."""
    if args.out == "-":
        print("gate needs a results file: leave out --out or give a path.", file=sys.stderr)
        return 2
    status = cmd_measure(args)
    if status != 0:
        return status
    out = Path(args.out) if args.out else results_path(args.environment, "latest")
    results = json.loads(out.read_text())
    return check_and_report(args.environment, results, read_json(results_path(args.environment, "baseline")))


# --- wait-deployed: the promoted digests run --------------------------------------------------

# Deployment (namespace of the stack) -> (overlay file, image name in the overlay `images:`).
# Keep in step with tools/promote.sh.
DEPLOYED = {
    "control-api": ("services/control-api/deploy/overlays/{env}/kustomization.yaml", "control-api"),
    "agent-runtime": ("services/agent-runtime/deploy/overlays/{env}/kustomization.yaml", "agent-runtime"),
    "credential-broker": ("services/credential-broker/deploy/overlays/{env}/kustomization.yaml",
                          "credential-broker"),
    "ui": ("apps/ui/deploy/overlays/{env}/kustomization.yaml", "ui"),
    # The shared base renames `mock-model` to its placeholder, so the overlay matches that name.
    "mock-model": ("deploy/environments/{env}/agents/kustomization.yaml", "registry.invalid/mock-model"),
}
RUNNER_KEY = "AGENT_RUNTIME_SANDBOX_IMAGE"   # agent-runtime ConfigMap: the sandbox (runner) image


def expected_images(env: str) -> dict[str, str]:
    """Deployment name (and `agent-runner`) -> `repo@sha256:...` from the overlays of `env`."""
    import yaml  # PyYAML: tools/knowledge-requirements.txt

    out = {}
    for dep, (rel, image) in DEPLOYED.items():
        doc = yaml.safe_load((REPO / rel.format(env=env)).read_text())
        pins = [i for i in doc.get("images", []) if i.get("name") == image]
        if len(pins) != 1 or not pins[0].get("digest"):
            raise ValueError(f"{rel.format(env=env)}: no single digest pin for {image}")
        out[dep] = f"{pins[0]['newName']}@{pins[0]['digest']}"
        if dep == "agent-runtime":
            literals = [lit for g in doc.get("configMapGenerator", []) for lit in g.get("literals", [])]
            runner = [lit.split("=", 1)[1] for lit in literals if lit.startswith(RUNNER_KEY + "=")]
            if len(runner) != 1:
                raise ValueError(f"{rel.format(env=env)}: no single {RUNNER_KEY}")
            out["agent-runner"] = runner[0]
    return out


def rollout_pending(dep: dict, ref: str) -> str | None:
    """Why the Deployment does not yet run only `ref`, or None when the rollout is complete."""
    images = [c["image"] for c in dep["spec"]["template"]["spec"]["containers"]]
    if ref not in images:
        return f"image {images}, expected {ref}"
    st, want = dep.get("status", {}), dep["spec"].get("replicas", 1)
    if st.get("observedGeneration", 0) < dep["metadata"].get("generation", 0):
        return "rollout not observed yet"
    if st.get("updatedReplicas", 0) != want or st.get("availableReplicas", 0) != want:
        return f"{st.get('availableReplicas', 0)}/{want} new pods available"
    if st.get("replicas", 0) != want:
        return "old pods still run"
    return None


def runner_image(kube: Kube, dep: dict) -> str | None:
    """The runner image in the ConfigMaps that the agent-runtime container reads (envFrom)."""
    for c in dep["spec"]["template"]["spec"]["containers"]:
        for src in c.get("envFrom", []):
            name = src.get("configMapRef", {}).get("name")
            if name:
                cm = json.loads(kube.run("-n", kube.ns, "get", "configmap", name, "-o", "json"))
                if RUNNER_KEY in cm.get("data", {}):
                    return cm["data"][RUNNER_KEY]
    return None


def deployed_pending(kube: Kube, expected: dict[str, str]) -> list[str]:
    pending = []
    for name in DEPLOYED:
        out = kube.run("-n", kube.ns, "get", "deployment", name, "-o", "json", check=False)
        if not out:
            pending.append(f"{name}: no Deployment (or no read access)")
            continue
        dep = json.loads(out)
        if reason := rollout_pending(dep, expected[name]):
            pending.append(f"{name}: {reason}")
        elif name == "agent-runtime" and runner_image(kube, dep) != expected["agent-runner"]:
            pending.append(f"agent-runner: {RUNNER_KEY} is not {expected['agent-runner']}")
    return pending


def cmd_wait_deployed(args: argparse.Namespace) -> int:
    if error := target_error(args):
        print(error, file=sys.stderr)
        return 2
    expected = expected_images(args.environment)
    kube = Kube(args.context, args.namespace, args.sandbox_namespace)
    end = time.monotonic() + args.timeout
    while pending := deployed_pending(kube, expected):
        if time.monotonic() > end:
            for p in pending:
                print(f"FAIL  {p}", file=sys.stderr)
            print(f"The overlay digests do not run after {args.timeout:.0f} s.", file=sys.stderr)
            return 1
        log(f"waiting: {'; '.join(pending)}")
        time.sleep(10)
    log(f"all Deployments run the {args.environment} overlay digests; settling {args.settle:.0f} s")
    time.sleep(args.settle)
    return 0


def target_args(parser: argparse.ArgumentParser) -> None:
    """The cluster and the environment; both explicit (never the current kubectl context)."""
    parser.add_argument("--context", default=os.environ.get("EVAL_KUBE_CONTEXT"))
    parser.add_argument("--environment", default=os.environ.get("EVAL_ENVIRONMENT") or None,
                        help="e.g. dev, test; selects results/<env>-*.json (never prod)")
    parser.add_argument("--namespace", default=os.environ.get("EVAL_NAMESPACE", "agents"))
    parser.add_argument("--sandbox-namespace",
                        default=os.environ.get("EVAL_SANDBOX_NS", "agents-sandbox"))


def measure_args(m: argparse.ArgumentParser) -> None:
    target_args(m)
    m.add_argument("--api-url", default=os.environ.get("EVAL_API_URL"))
    m.add_argument("--mock-url", default=os.environ.get("EVAL_MOCK_URL"))
    m.add_argument("--runs", type=int, default=int(os.environ.get("EVAL_RUNS", "5")),
                   help="runs per latency measure (default 5)")
    m.add_argument("--warmup-runs", type=int, default=int(os.environ.get("EVAL_WARMUP_RUNS", "1")),
                   help="runs before the time to first output that are not counted (default 1)")
    m.add_argument("--concurrent", type=int, default=int(os.environ.get("EVAL_CONCURRENT", "3")),
                   help="running runs for the memory measure; at most the configured maximum")
    m.add_argument("--idle-samples", type=int, default=int(os.environ.get("EVAL_IDLE_SAMPLES", "4")))
    m.add_argument("--run-timeout", type=float, default=float(os.environ.get("EVAL_RUN_TIMEOUT_S", "120")))
    m.add_argument("--node-exec", default=os.environ.get("EVAL_NODE_EXEC"),
                   help="command prefix that runs a command on the node (optional)")
    m.add_argument("--vm-pattern", default=os.environ.get("EVAL_VM_PATTERN", r"qemu-system|virtiofsd"),
                   help="regex of the microVM processes on the node")
    m.add_argument("--out", help="default: results/<env>-latest.json; `-` for stdout")
    m.add_argument("--run-ids-out", default=os.environ.get("EVAL_RUN_IDS_FILE"),
                   help="write the IDs of the started runs to this file (for task verify:runtime)")


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)

    m = sub.add_parser("measure", help="measure a deployed stack (mock model)")
    measure_args(m)
    m.set_defaults(func=cmd_measure)

    g = sub.add_parser("gate", help="measure, then check, one environment")
    measure_args(g)
    g.set_defaults(func=cmd_gate)

    w = sub.add_parser("wait-deployed", help="wait until the overlay digests run")
    target_args(w)
    w.add_argument("--timeout", type=float, default=900, help="seconds (default 900)")
    w.add_argument("--settle", type=float, default=60,
                   help="seconds to wait after the rollout, before a measure (default 60)")
    w.set_defaults(func=cmd_wait_deployed)

    b = sub.add_parser("budgets", help="write budgets into each service.yaml from a baseline")
    b.add_argument("--results", required=True)
    b.set_defaults(func=cmd_budgets)

    c = sub.add_parser("check", help="fail if a result exceeds a budget of its environment")
    c.add_argument("--environment", action="append",
                   help="repeatable; default: each environment with results/<env>-latest.json")
    c.add_argument("--results", help="default: results/<env>-latest.json")
    c.add_argument("--baseline", help="default: results/<env>-baseline.json")
    c.set_defaults(func=cmd_check)

    args = p.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main())
