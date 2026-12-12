#!/usr/bin/env python3
"""Run one verification check (T011; contracts/check-cli.md "Output", "Exit codes").

It wraps one tool call. It enforces the time budget, passes the seed and the bounds to the check,
and writes one result: tools/verification/results/<check-id>.json (data-model.md "Check").

Usage:
  run_check.py --id <check-id> --kind <kind> --task "<task>" --profile <pr|full|runtime>
               [--seed N] [--budget 2m] [--memory 4GiB] [--rlimit-as] [--counterexample PATH]
               -- <command> [args...]
  run_check.py --id <check-id> --kind <kind> --task "<task>" --profile <profile> --not-run "<reason>"

stdout: one line `<check-id> <status> <duration> <bounds> seed=<seed>`.
On a failure, the check output follows (e.g. the readable counterexample).

The check gets these environment variables:
  QUINT_SEED      the seed (from --seed, else QUINT_SEED, else random)
  VERIFY_PROFILE  pr, full, or runtime
  VERIFY_BOUNDS   the bound profile from bounds.yaml as JSON ({} for runtime)
  CARGO_NET_OFFLINE  true, unless set (FR-016: `task verify:setup` fetched the crates)
  PATH            with $VERIFY_BIN first, if set (the cache bin of setup.sh; the Taskfile sets it)
  VERIFY_APPLIED  a path. A check that applies other constants than the profile (e.g. a proof at 1 run) writes
                  them there as JSON: a list of {part, engine, exhaustive, bounds, constants}. `bounds` uses the
                  profile keys (runs, run_limit, worker_restarts, retries_per_step). The result records the list
                  in applied_bounds, and each exhaustive part below the profile in below_profile (FR-012a). The
                  <bounds> field of the line then shows each part, e.g. pr:proof{runs=1,...}+simulation{runs=3,...}.
                  A file that does not parse fails a passed check.

Memory budget (bounds.yaml memory_budget; --memory overrides it):
  A watchdog sums the resident memory (RSS) of all processes of the check session every 0.1 s.
  If the sum exceeds the budget: the watchdog kills the session. Subprocesses (e.g. JVM, CBMC) count too.
  It needs no cgroup. The result records the peak in peak_memory_bytes.
  If the available memory (MemAvailable) is below the budget: the check does not start (not_run, exit 3).
  --rlimit-as also sets RLIMIT_AS (address space) to the budget. Subprocesses inherit it.
  Use it only for native tools, e.g. CBMC. Node (Quint) and the JVM reserve far more address space than
  they use: Quint does not start below 64 GiB of address space (measured 2026-12-11).
  If the check output ends with an allocation failure (e.g. MemoryError, std::bad_alloc, OutOfMemoryError):
  the result is a memory result too.

Result status and exit code:
  pass     0  the check exited 0
  fail     1  the check exited non-zero (not 3), or its output has a secret marker (FR-016a)
  timeout  2  the check exceeded its time budget (limit "time") or its memory budget (limit "memory");
              an environment result (FR-014)
  not_run  3  --not-run, the check exited 3, its command is missing, or the available memory is below the
              memory budget (an environment result)
Usage errors (e.g. an unknown kind, a bad bounds.yaml) exit 3 and write no result.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import random
import re
import resource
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
WATCH_INTERVAL = 0.1  # seconds between two memory samples
PAGE_SIZE = os.sysconf("SC_PAGE_SIZE")
OOM_MARKERS = re.compile(
    rb"MemoryError|std::bad_alloc|OutOfMemoryError|out of memory|Out of memory|Cannot allocate memory"
)
OOM_TAIL_BYTES = 8192
EXIT = {"pass": 0, "fail": 1, "timeout": 2, "not_run": 3}


class UsageError(Exception):
    """Bad arguments or a bad bounds file (exit 3)."""


def parse_duration(text: str) -> int:
    """'90s', '2m', '1h' -> seconds."""
    m = re.fullmatch(r"(\d+)([smh])", str(text).strip())
    if not m:
        raise ValueError(f"bad duration {text!r}; use <n>s, <n>m, or <n>h")
    return int(m[1]) * {"s": 1, "m": 60, "h": 3600}[m[2]]


def parse_size(text: str) -> int:
    """'512MiB', '4GiB' -> bytes."""
    m = re.fullmatch(r"(\d+)(MiB|GiB)", str(text).strip())
    if not m:
        raise ValueError(f"bad size {text!r}; use <n>MiB or <n>GiB")
    return int(m[1]) * {"MiB": 1024**2, "GiB": 1024**3}[m[2]]


def available_memory() -> int | None:
    """MemAvailable of /proc/meminfo in bytes (None if unknown)."""
    try:
        with open("/proc/meminfo", encoding="ascii") as f:
            for line in f:
                if line.startswith("MemAvailable:"):
                    return int(line.split()[1]) * 1024
    except OSError:
        pass
    return None


def session_processes(sid: int) -> list[tuple[int, int]]:
    """(pid, resident memory in bytes) of each process of session sid."""
    found = []
    for entry in os.scandir("/proc"):
        if not entry.name.isdigit():
            continue
        try:
            with open(f"/proc/{entry.name}/stat", "rb") as f:
                fields = f.read().rsplit(b")", 1)[1].split()
        except OSError:
            continue
        # After the command name: state ppid pgrp session ... rss is the 22nd field.
        if int(fields[3]) == sid:
            found.append((int(entry.name), int(fields[21]) * PAGE_SIZE))
    return found


def session_rss(sid: int) -> int:
    """The resident memory in bytes of all processes of session sid."""
    return sum(rss for _, rss in session_processes(sid))


def kill_session(sid: int) -> None:
    """SIGKILL each process of session sid. A tool can start its children in their own process group
    (e.g. cargo-mutants), so killing the process group of the check alone can leave them running."""
    for pid, _ in [(sid, 0), *session_processes(sid)]:
        try:
            os.kill(pid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            pass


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
    # Bounded exhaustive tests (exhaustive_check.py): the bound of full is at least that of pr.
    for name, length_pr in (pr.get("exhaustive_length") or {}).items():
        length_full = (full.get("exhaustive_length") or {}).get(name)
        if not isinstance(length_pr, int) or length_pr < 1:
            errors.append(f"pr.exhaustive_length.{name} must be a positive integer")
        elif not isinstance(length_full, int) or length_full < length_pr:
            errors.append(f"full.exhaustive_length.{name} must be at least pr ({length_pr})")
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
        # Parts (one CI job each; pr: ci.yml job `verify`, T099; full: verify-weekly.yml): each part budget and
        # each check budget is at most time_budget.total (SC-004, per job).
        try:
            limit = parse_duration(budget.get("total", "0s"))
            if not isinstance(profile.get("part_budget"), dict) or not profile["part_budget"]:
                errors.append(f"{name} needs part_budget (one budget per part, SC-004)")
            for part, value in (profile.get("part_budget") or {}).items():
                if parse_duration(value) > limit:
                    errors.append(f"{name}.part_budget.{part} is above time_budget.total (SC-004)")
            for check_id, value in budget.items():
                if parse_duration(value) > limit:
                    errors.append(f"{name}.time_budget.{check_id} is above time_budget.total (SC-004)")
        except ValueError as e:
            errors.append(f"{name}.part_budget: {e}")
        memory = profile.get("memory_budget") or {}
        try:
            for value in memory.values():
                parse_size(value)
            if "default" not in memory:
                errors.append(f"{name}.memory_budget needs default")
        except ValueError as e:
            errors.append(f"{name}.memory_budget: {e}")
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


def bounds_label(profile: str, bounds: dict, applied: list | None = None) -> str:
    if profile == "runtime":
        return "runtime"
    if applied:
        parts = [
            f"{p.get('part', '?')}{{" + ",".join(f"{k}={p['bounds'][k]}" for k in MODEL_BOUNDS if k in p["bounds"]) + "}"
            for p in applied
        ]
        return f"{profile}:" + "+".join(parts).replace(" ", "")
    return f"{profile}:" + ",".join(f"{k}={bounds[k]}" for k in MODEL_BOUNDS if k in bounds)


def read_applied(path: Path) -> list:
    """The applied constants that the check wrote to VERIFY_APPLIED. ValueError if the file breaks the format."""
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as e:
        raise ValueError(f"cannot read {path.name}: {e}") from e
    if not isinstance(data, list) or not all(
        isinstance(p, dict) and isinstance(p.get("part"), str) and isinstance(p.get("bounds"), dict)
        and isinstance(p.get("exhaustive"), bool) for p in data
    ):
        raise ValueError(f"{path.name}: expected a list of {{part, exhaustive, bounds, ...}}")
    return data


def below_profile(applied: list | None, bounds: dict) -> list[str]:
    """Each bound of an exhaustive part (a proof) below the profile bound, e.g. `proof: runs 1 < 3`."""
    out = []
    for p in applied or []:
        if not p["exhaustive"]:
            continue
        for k in MODEL_BOUNDS:
            if k in p["bounds"] and k in bounds and p["bounds"][k] < bounds[k]:
                out.append(f"{p['part']}: {k} {p['bounds'][k]} < {bounds[k]}")
    return out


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
    p.add_argument("--memory", help="memory budget, e.g. 512MiB, 4GiB; default from bounds.yaml")
    p.add_argument("--rlimit-as", dest="rlimit_as", action="store_true",
                   help="also limit the address space to the memory budget (native tools only)")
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
    if args.profile == "runtime" and args.rlimit_as and args.memory is None:
        raise UsageError("--rlimit-as with --profile runtime needs --memory")
    return args, command


def run_command(
    command: list[str], env: dict, budget: int, memory: int | None, rlimit_as: bool, log_path: Path
) -> tuple[str, int | None, str | None, str | None, int]:
    """Run the command with its output in the log.

    Return (status, child exit code, reason, limit, peak memory in bytes).
    """

    def limit_address_space():
        resource.setrlimit(resource.RLIMIT_AS, (memory, memory))

    peak = 0
    with log_path.open("wb") as log:
        try:
            proc = subprocess.Popen(
                command, stdout=log, stderr=subprocess.STDOUT, env=env, start_new_session=True,
                preexec_fn=limit_address_space if rlimit_as and memory else None,
            )
        except (FileNotFoundError, PermissionError) as e:
            return "not_run", None, f"command not found or not executable: {command[0]} ({e.strerror})", None, 0
        deadline = time.monotonic() + budget if budget else None
        while True:
            try:
                code = proc.wait(timeout=WATCH_INTERVAL)
                break
            except subprocess.TimeoutExpired:
                pass
            rss = session_rss(proc.pid)
            peak = max(peak, rss)
            over_memory = memory is not None and rss > memory
            if over_memory or (deadline is not None and time.monotonic() > deadline):
                kill_session(proc.pid)
                proc.wait()
                if over_memory:
                    reason = f"exceeded the memory budget of {memory // 1024**2} MiB (RSS {rss // 1024**2} MiB)"
                    return "timeout", None, reason, "memory", peak
                return "timeout", None, f"exceeded the time budget of {budget} s (FR-013)", "time", peak
    # A short check can end before the first sample: take the largest single process too (ru_maxrss is in KiB).
    peak = max(peak, resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss * 1024)
    # Kill what the check left behind in its session (e.g. a JVM server of Quint).
    kill_session(proc.pid)
    if code == 0:
        return "pass", code, None, None, peak
    if code == 3:
        return "not_run", code, "the check exited 3 (exit 3: usage or environment error, e.g. a missing tool)", None, peak
    with log_path.open("rb") as f:
        f.seek(max(0, log_path.stat().st_size - OOM_TAIL_BYTES))
        if OOM_MARKERS.search(f.read()):
            return "timeout", code, "the check ran out of memory (allocation failure in its output)", "memory", peak
    return "fail", code, None, None, peak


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
        if args.memory is not None:
            memory = parse_size(args.memory)
        elif args.profile != "runtime":
            table = bounds["memory_budget"]
            memory = parse_size(table.get(args.id, table["default"]))
        else:
            memory = None
    except (UsageError, ValueError, KeyError) as e:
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
    limit = None
    peak = 0
    log: Path | None = None
    applied: list | None = None
    applied_path = args.results_dir / f"{args.id}.applied.json"
    applied_path.unlink(missing_ok=True)
    available = available_memory() if memory is not None and args.not_run is None else None
    if args.not_run is not None:
        status, reason = "not_run", args.not_run
        log_path.unlink(missing_ok=True)
    elif available is not None and available < memory:
        # Do not start a check that can push the machine out of memory (e.g. another heavy job runs).
        status = "not_run"
        reason = f"available memory {available // 1024**2} MiB is below the memory budget {memory // 1024**2} MiB"
        log_path.unlink(missing_ok=True)
    else:
        env = dict(os.environ, QUINT_SEED=str(seed), VERIFY_PROFILE=args.profile, VERIFY_BOUNDS=json.dumps(bounds),
                   VERIFY_APPLIED=str(applied_path))
        # FR-016 (T100): the checks build offline; `task verify:setup` fetched the crates. Set here, not in the global
        # env of Taskfile.yml: Task merges that env into each task of the root Taskfile (e.g. cargo-deny needs the network).
        env.setdefault("CARGO_NET_OFFLINE", "true")
        if env.get("VERIFY_BIN"):
            # The pinned tools of setup.sh come first. Task ignores PATH in `env:`, so it sets VERIFY_BIN.
            env["PATH"] = env["VERIFY_BIN"] + os.pathsep + env.get("PATH", "")
        status, child_code, reason, limit, peak = run_command(command, env, budget, memory, args.rlimit_as, log_path)
        log = log_path
        if applied_path.exists():
            try:
                applied = read_applied(applied_path)
            except ValueError as e:
                if status == "pass":
                    status, reason = "fail", f"the check wrote bad applied bounds: {e}"
            applied_path.unlink(missing_ok=True)
        leaked = find_markers(log_path.read_bytes())
        if args.counterexample and args.counterexample.exists():
            leaked += find_markers(args.counterexample.read_bytes())
        if leaked:
            # FR-016a: never keep or show output with a secret marker.
            log_path.unlink()
            log = None
            if args.counterexample and args.counterexample.exists():
                args.counterexample.unlink()
            status, reason, limit = "fail", "secret marker in the check output; output deleted (FR-016a)", None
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
        "limit": limit,
        "memory_budget_bytes": memory,
        "peak_memory_bytes": peak,
        "bounds": bounds,
        "applied_bounds": applied,
        "below_profile": below_profile(applied, bounds),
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

    line = f"{args.id} {status} {duration:.1f}s {bounds_label(args.profile, bounds, applied)} seed={seed}"
    if status == "timeout" or status == "not_run":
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
