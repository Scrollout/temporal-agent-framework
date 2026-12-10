#!/usr/bin/env python3
"""Parse the `debug` exporter output (verbosity: detailed) of the OpenTelemetry Collector and
check the telemetry of a set of runs (T083, FR-016, Constitution VII).

Usage: telemetry_parse.py <collector-log> --runs <id>[,<id>...] --services <s>[,<s>...]
                          [--secrets-file <file>] [--json]

Rules (each failure is one line on stdout, prefixed with FAIL; the exit code is 1 on a failure):
  1. No secret: no line of the collector output holds a value of the secrets file (one value per line).
  2. Traces: each run has spans with `run_id=<id>` from each service.
     Each span of a service either carries `run_id`, or is in a trace that has a span with `run_id`,
     or is a known background span (see BACKGROUND below).
  3. Logs: each run has log records of each service that correlate to it (attribute `run_id`, or the
     trace ID of a trace with `run_id`). Each log record of a service with a trace ID correlates to
     a run, or is a background record. A record without a trace ID is reported (count per scope),
     not failed: it is outside any request (start-up, pollers).
  4. Metrics: each service exports metrics. No data point carries a run ID: no `run_id` attribute
     and no attribute value that holds a UUID. ADR-0018 (accepted, T170): metrics are per activity
     or endpoint, without a run ID, so the series count stays bounded. Metrics correlate to runs
     only by service, time window and attributes; per-run correlation is through traces and logs
     (rules 2 and 3). This rule replaces the "each metric carries the run ID" wording of T083.
     No exemplars: opentelemetry_sdk 0.33.1 exports none (revisit trigger in ADR-0018).
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from collections import Counter, defaultdict
from dataclasses import dataclass, field

# Modules whose spans and logs are outside our run spans by design: the Temporal SDK (pollers,
# workflow task machinery and the workflow span itself run in the worker's own context, not in a
# `run_span`), the Kubernetes client set-up, and transport crates. Items of these modules are not
# checked for a run ID; they are still searched for secrets.
BACKGROUND = re.compile(
    r"^(temporalio_sdk|temporalio_client|kube_client::client::builder"
    r"|tower|hyper|h2|rustls|opentelemetry)"
)

UUID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")


@dataclass
class Item:
    kind: str  # span | log | point
    service: str
    scope: str
    trace_id: str = ""
    name: str = ""
    attrs: dict[str, str] = field(default_factory=dict)
    text: list[str] = field(default_factory=list)


def parse(lines: list[str]) -> list[Item]:
    items: list[Item] = []
    service = scope = metric = ""
    cur: Item | None = None
    in_attrs = False
    for raw in lines:
        line = raw.rstrip("\n")
        s = line.strip()
        # The first resource of a batch follows the collector's own log prefix on the same line.
        if re.search(r"(^|\t)Resource(Spans|Log|Metrics) #\d+$", line):
            service, cur, in_attrs = "", None, False
            continue
        m = re.match(r"^\s*-> service\.name: Str\((.*)\)$", line)
        if m and cur is None and not service:
            service = m.group(1)
            continue
        if line.startswith("InstrumentationScope "):
            scope = line.split(" ", 2)[1].strip()
            cur, in_attrs = None, False
            continue
        if re.match(r"^Span #\d+", line):
            cur = Item("span", service, scope)
            items.append(cur)
            in_attrs = False
            continue
        if re.match(r"^LogRecord #\d+", line):
            cur = Item("log", service, scope)
            items.append(cur)
            in_attrs = False
            continue
        m = re.match(r"^\s*-> Name: (.*)$", line)
        if line.startswith("Descriptor:"):
            cur, in_attrs = None, False
            continue
        if m and cur is None:
            metric = m.group(1)
            continue
        if re.match(r"^(Number|Histogram|ExponentialHistogram|Summary)DataPoints #\d+", line):
            cur = Item("point", service, scope, name=metric)
            items.append(cur)
            in_attrs = False
            continue
        if cur is None:
            continue
        cur.text.append(line)
        m = re.match(r"^\s*Trace ID\s*: ([0-9a-f]*)$", line)
        if m:
            cur.trace_id = m.group(1)
            continue
        m = re.match(r"^\s*Name\s*: (.*)$", line)
        if m and cur.kind == "span" and not cur.name:
            cur.name = m.group(1)
            continue
        if s in ("Attributes:", "Data point attributes:"):
            in_attrs = True
            continue
        if s.startswith("Events:") or s.startswith("SpanEvent #") or s.startswith("Links:"):
            in_attrs = False
            continue
        m = re.match(r"^     -> ([\w.]+): \w+\((.*)\)$", line)
        if m and in_attrs:
            cur.attrs[m.group(1)] = m.group(2)
    return items


def origin(i: Item) -> str:
    """The module that emitted the item: the `target` attribute (tracing), else the scope."""
    return i.attrs.get("target") or i.attrs.get("code.module.name") or i.scope


def check(items: list[Item], runs: list[str], services: list[str]) -> tuple[list[str], dict]:
    fails: list[str] = []
    ours = [i for i in items if i.service in services]
    run_traces: dict[str, str] = {}  # trace id -> run id
    for i in ours:
        if i.kind == "span" and i.attrs.get("run_id") in runs and i.trace_id:
            run_traces[i.trace_id] = i.attrs["run_id"]

    def run_of(i: Item) -> str | None:
        if i.attrs.get("run_id") in runs:
            return i.attrs["run_id"]
        return run_traces.get(i.trace_id)

    stats: dict = {"spans": Counter(), "logs": Counter(), "points": Counter(), "untraced_logs": Counter()}
    for i in ours:
        stats[{"span": "spans", "log": "logs", "point": "points"}[i.kind]][i.service] += 1

    # Rule 2: traces.
    for run in runs:
        for svc in services:
            if not any(i.kind == "span" and i.service == svc and i.attrs.get("run_id") == run for i in ours):
                fails.append(f"traces: no span of {svc} carries run_id={run}")
    orphan_spans = Counter()
    for i in ours:
        if i.kind == "span" and run_of(i) is None and not BACKGROUND.match(origin(i)):
            if "run_id" not in i.attrs:
                orphan_spans[(i.service, origin(i), i.name)] += 1
    for (svc, mod, name), n in sorted(orphan_spans.items()):
        fails.append(f"traces: {n} span(s) of {svc} ({mod} {name}) carry no run ID and are in no run trace")

    # Rule 3: logs.
    for run in runs:
        for svc in services:
            if not any(i.kind == "log" and i.service == svc and run_of(i) == run for i in ours):
                fails.append(f"logs: no log record of {svc} correlates to run {run}")
    orphan_logs = Counter()
    for i in ours:
        if i.kind != "log" or run_of(i) is not None or BACKGROUND.match(origin(i)):
            continue
        if i.trace_id and i.trace_id.strip("0"):
            orphan_logs[(i.service, origin(i))] += 1
        else:
            stats["untraced_logs"][f"{i.service} {origin(i)}"] += 1
    for (svc, scope), n in sorted(orphan_logs.items()):
        fails.append(f"logs: {n} record(s) of {svc} ({scope}) are in a trace without a run ID")

    # Rule 4: metrics (ADR-0018): no run ID on any metric data point.
    for svc in services:
        if not any(i.kind == "point" and i.service == svc for i in ours):
            fails.append(f"metrics: no metric data point from {svc}")
    for i in ours:
        if i.kind == "point":
            if "run_id" in i.attrs or any(UUID.search(v) for v in i.attrs.values()):
                fails.append(f"metrics: {i.service} {i.name} has a run ID attribute {i.attrs}")
    return fails, stats


def main() -> int:
    p = argparse.ArgumentParser()
    p.add_argument("log")
    p.add_argument("--runs", required=True)
    p.add_argument("--services", required=True)
    p.add_argument("--secrets-file")
    p.add_argument("--json", action="store_true")
    a = p.parse_args()
    with open(a.log, encoding="utf-8", errors="replace") as f:
        lines = f.readlines()
    runs = [r for r in a.runs.split(",") if r]
    services = [s for s in a.services.split(",") if s]
    fails: list[str] = []
    # Rule 1: no secret. Values are never printed, only where they were found.
    if a.secrets_file:
        with open(a.secrets_file, encoding="utf-8") as f:
            secrets = [s for s in f.read().splitlines() if len(s) >= 8]
        for n, line in enumerate(lines, 1):
            for k, sec in enumerate(secrets):
                if sec in line:
                    fails.append(f"secret: value #{k + 1} found in collector output line {n}")
    items = parse(lines)
    more, stats = check(items, runs, services)
    fails += more
    if a.json:
        print(json.dumps({k: dict(v) for k, v in stats.items()}))
    else:
        for k, v in stats.items():
            print(f"INFO  {k}: {dict(v)}")
    for f in fails:
        print(f"FAIL  {f}")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
