#!/usr/bin/env python3
"""Run one verification check (T011; contracts/check-cli.md "Output", "Exit codes").

It wraps one tool call. It enforces the time budget, passes the seed and the bounds to the check,
and writes one result: tools/verification/results/<check-id>.json (data-model.md "Check").

Usage:
  run_check.py --id <check-id> --kind <kind> --task "<task>" --profile <pr|full|runtime>
               [--seed N] [--budget 2m] [--counterexample PATH] -- <command> [args...]
  run_check.py --id <check-id> --kind <kind> --task "<task>" --profile <profile> --not-run "<reason>"

stdout: one line `<check-id> <status> <duration> <bounds> seed=<seed>`.
On a failure, the check output follows (e.g. the readable counterexample).

The check gets these environment variables:
  QUINT_SEED      the seed (from --seed, else QUINT_SEED, else random)
  VERIFY_PROFILE  pr, full, or runtime
  VERIFY_BOUNDS   the bound profile from bounds.yaml as JSON ({} for runtime)
  PATH            with $VERIFY_BIN first, if set (the cache bin of setup.sh; the Taskfile sets it)

Result status and exit code:
  pass     0  the check exited 0
  fail     1  the check exited non-zero (not 3), or its output has a secret marker (FR-016a)
  timeout  2  the check exceeded its budget (an environment result, FR-014)
  not_run  3  --not-run, the check exited 3, or its command is missing (an environment result)
Usage errors (e.g. an unknown kind, a bad bounds.yaml) exit 3 and write no result.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import random
import re
import signal
import subprocess
import sys
import time
from pathlib import Path

import yaml

from coverage import CHECK_KINDS
from secret_guard import find_markers

TOOL_DIR = Path(__file__).resolve().parent
ROOT = TOOL_DIR.parent.parent
PROFILES = ("pr", "full", "runtime")
TOOL_PINS = (
    "QUINT_VERSION", "QUINT_EVALUATOR_VERSION", "APALACHE_VERSION", "JDK_VERSION",
    "KANI_VERSION", "CARGO_MUTANTS_VERSION",
)
MODEL_BOUNDS = ("runs", "run_limit", "worker_restarts", "retries_per_step")
FR_012A_MINIMUM = {"runs": 3, "run_limit": 2, "worker_restarts": 2, "retries_per_step": 2}
MIN_TRACES = {"pr": 1000, "full": 10000}  # SC-003
MAX_TOTAL = {"pr": 600, "full": 7200}  # SC-004
OUTPUT_TAIL_LINES = 200
EXIT = {"pass": 0, "fail": 1, "timeout": 2, "not_run": 3}


class UsageError(Exception):
    """Bad arguments or a bad bounds file (exit 3)."""


def parse_duration(text: str) -> int:
    """'90s', '2m', '1h' -> seconds."""
    m = re.fullmatch(r"(\d+)([smh])", str(text).strip())
    if not m:
        raise ValueError(f"bad duration {text!r}; use <n>s, <n>m, or <n>h")
    return int(m[1]) * {"s": 1, "m": 60, "h": 3600}[m[2]]


def load_bounds(path: Path) -> dict:
    """The profiles of bounds.yaml, checked against FR-012a, SC-003, and SC-004."""
    try:
        data = yaml.safe_load(path.read_text(encoding="utf-8"))
        profiles = data["profiles"]
        pr, full = profiles["pr"], profiles["full"]
    except (OSError, yaml.YAMLError, KeyError, TypeError) as e:
        raise UsageError(f"bounds file {path}: {e}") from e
    errors = []
    for key in MODEL_BOUNDS:
        if not isinstance(pr.get(key), int) or not isinstance(full.get(key), int):
            errors.append(f"{key}: must be an integer in pr and full")
            continue
        if pr[key] < FR_012A_MINIMUM[key]:
            errors.append(f"pr.{key} = {pr[key]} is below the FR-012a minimum {FR_012A_MINIMUM[key]}")
        if full[key] < 2 * pr[key]:
            errors.append(f"full.{key} = {full[key]} is below double pr.{key} (FR-012a)")
    for name, harness_pr in (pr.get("kani_input_bytes") or {}).items():
        harness_full = (full.get("kani_input_bytes") or {}).get(name)
        if not isinstance(harness_full, int) or harness_full < harness_pr:
            errors.append(f"full.kani_input_bytes.{name} must be at least pr ({harness_pr})")
    for name, profile in (("pr", pr), ("full", full)):
        if not isinstance(profile.get("conformance_traces"), int) or profile["conformance_traces"] < MIN_TRACES[name]:
            errors.append(f"{name}.conformance_traces must be at least {MIN_TRACES[name]} (SC-003)")
        budget = profile.get("time_budget") or {}
        try:
            for check_id, value in budget.items():
                parse_duration(value)
            if "total" not in budget or "default" not in budget:
                errors.append(f"{name}.time_budget needs total and default")
            elif parse_duration(budget["total"]) > MAX_TOTAL[name]:
                errors.append(f"{name}.time_budget.total is above {MAX_TOTAL[name]} s (SC-004)")
        except ValueError as e:
            errors.append(f"{name}.time_budget: {e}")
    if errors:
        raise UsageError(f"bounds file {path}: " + "; ".join(errors))
    return profiles


def tool_versions(ci_yml: Path) -> dict[str, str]:
    """The verification tool pins of the env block of ci.yml (empty if the file is missing)."""
    try:
        text = ci_yml.read_text(encoding="utf-8")
    except OSError:
        return {}
    pins = {}
    for name in TOOL_PINS:
        m = re.search(rf"^\s+{name}:\s*([^\s#]+)", text, re.MULTILINE)
        if m:
            pins[name] = m[1]
    return pins


def bounds_label(profile: str, bounds: dict) -> str:
    if profile == "runtime":
        return "runtime"
    return f"{profile}:" + ",".join(f"{k}={bounds[k]}" for k in MODEL_BOUNDS if k in bounds)


class Parser(argparse.ArgumentParser):
    def error(self, message):
        raise UsageError(message)


def parse_args(argv: list[str]) -> tuple[argparse.Namespace, list[str]]:
    command: list[str] = []
    if "--" in argv:
        i = argv.index("--")
        argv, command = argv[:i], argv[i + 1:]
    p = Parser(description="Run one verification check.")
    p.add_argument("--id", required=True)
    p.add_argument("--kind", required=True)
    p.add_argument("--task", required=True)
    p.add_argument("--profile", required=True)
    p.add_argument("--seed", type=int)
    p.add_argument("--budget", help="time budget, e.g. 90s, 2m; default from bounds.yaml")
    p.add_argument("--counterexample", type=Path, help="path where the check writes its counterexample")
    p.add_argument("--not-run", dest="not_run", help="write a not_run result with this reason; run nothing")
    p.add_argument("--bounds-file", type=Path, default=TOOL_DIR / "bounds.yaml")
    p.add_argument("--results-dir", type=Path, default=TOOL_DIR / "results")
    p.add_argument("--ci-yml", type=Path, default=ROOT / ".github/workflows/ci.yml")
    args = p.parse_args(argv)
    if not re.fullmatch(r"[a-z0-9][a-z0-9-]*", args.id):
        raise UsageError(f"--id {args.id!r}: use lowercase letters, digits, and '-'")
    if find_markers(args.id.encode()):
        raise UsageError("--id contains a secret marker (FR-016a)")
    if args.kind not in CHECK_KINDS:
        raise UsageError(f"--kind {args.kind!r} is not one of {', '.join(CHECK_KINDS)}")
    if args.profile not in PROFILES:
        raise UsageError(f"--profile {args.profile!r} is not one of {', '.join(PROFILES)}")
    if not command and args.not_run is None:
        raise UsageError("give a command after `--`, or --not-run <reason>")
    if args.profile == "runtime" and args.budget is None and args.not_run is None:
        raise UsageError("--profile runtime needs --budget")
    return args, command


def run_command(command: list[str], env: dict, budget: int, log_path: Path) -> tuple[str, int | None, str | None]:
    """Run the command with its output in the log. Return (status, child exit code, reason)."""
    with log_path.open("wb") as log:
        try:
            proc = subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT, env=env, start_new_session=True)
        except (FileNotFoundError, PermissionError) as e:
            return "not_run", None, f"command not found or not executable: {command[0]} ({e.strerror})"
        try:
            code = proc.wait(timeout=budget)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait()
            return "timeout", None, f"exceeded the time budget of {budget} s (FR-013)"
    if code == 0:
        return "pass", code, None
    if code == 3:
        return "not_run", code, "the check exited 3 (exit 3: usage or environment error, e.g. a missing tool)"
    return "fail", code, None


def main(argv: list[str]) -> int:
    try:
        args, command = parse_args(argv)
        profiles = load_bounds(args.bounds_file)
        bounds = profiles.get(args.profile, {}) if args.profile != "runtime" else {}
        if args.budget is not None:
            budget = parse_duration(args.budget)
        elif args.profile != "runtime":
            table = bounds["time_budget"]
            budget = parse_duration(table.get(args.id, table["default"]))
        else:
            budget = 0
    except (UsageError, ValueError) as e:
        print(f"run_check: error: {e}", file=sys.stderr)
        return 3

    seed = args.seed
    if seed is None and os.environ.get("QUINT_SEED", "").isdigit():
        seed = int(os.environ["QUINT_SEED"])
    if seed is None:
        seed = random.SystemRandom().randrange(2**31)

    args.results_dir.mkdir(parents=True, exist_ok=True)
    log_path = args.results_dir / f"{args.id}.log"
    started = dt.datetime.now(dt.timezone.utc)
    t0 = time.monotonic()
    child_code = None
    log: Path | None = None
    if args.not_run is not None:
        status, reason = "not_run", args.not_run
        log_path.unlink(missing_ok=True)
    else:
        env = dict(os.environ, QUINT_SEED=str(seed), VERIFY_PROFILE=args.profile, VERIFY_BOUNDS=json.dumps(bounds))
        if env.get("VERIFY_BIN"):
            # The pinned tools of setup.sh come first. Task ignores PATH in `env:`, so it sets VERIFY_BIN.
            env["PATH"] = env["VERIFY_BIN"] + os.pathsep + env.get("PATH", "")
        status, child_code, reason = run_command(command, env, budget, log_path)
        log = log_path
        leaked = find_markers(log_path.read_bytes())
        if args.counterexample and args.counterexample.exists():
            leaked += find_markers(args.counterexample.read_bytes())
        if leaked:
            # FR-016a: never keep or show output with a secret marker.
            log_path.unlink()
            log = None
            if args.counterexample and args.counterexample.exists():
                args.counterexample.unlink()
            status, reason = "fail", "secret marker in the check output; output deleted (FR-016a)"
    duration = time.monotonic() - t0

    result = {
        "id": args.id,
        "kind": args.kind,
        "task": args.task,
        "profile": args.profile,
        "status": status,
        "category": "property" if status in ("pass", "fail") else "environment",
        "reason": reason,
        "exit_code": EXIT[status],
        "child_exit_code": child_code,
        "seed": seed,
        "started_at": started.isoformat(timespec="seconds"),
        "duration_seconds": round(duration, 3),
        "budget_seconds": budget,
        "bounds": bounds,
        "tool_versions": tool_versions(args.ci_yml),
        "command": command,
        "log": str(log) if log else None,
        "counterexample": str(args.counterexample) if args.counterexample and args.counterexample.exists() else None,
    }
    if find_markers(json.dumps(result).encode()):
        # FR-016a: the result itself must hold no marker, e.g. from a command argument.
        status = "fail"
        reason = "secret marker in the check command or result; fields removed (FR-016a)"
        result.update(status=status, category="property", reason=reason, exit_code=EXIT[status], command=None)
        if find_markers(json.dumps(result).encode()):
            result = {k: result[k] for k in ("id", "kind", "profile", "status", "category", "reason", "exit_code", "seed")}
    (args.results_dir / f"{args.id}.json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")

    line = f"{args.id} {status} {duration:.1f}s {bounds_label(args.profile, bounds)} seed={seed}"
    if status == "not_run":
        line += f" reason={json.dumps(reason)}"
    print(line, flush=True)
    if status in ("fail", "timeout") and log is not None:
        lines = log.read_text(encoding="utf-8", errors="replace").splitlines()
        if len(lines) > OUTPUT_TAIL_LINES:
            print(f"... ({len(lines) - OUTPUT_TAIL_LINES} lines before; full output: {log})")
        print("\n".join(lines[-OUTPUT_TAIL_LINES:]))
    elif reason and status == "fail":
        print(f"{args.id}: {reason}")
    return EXIT[status]


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
