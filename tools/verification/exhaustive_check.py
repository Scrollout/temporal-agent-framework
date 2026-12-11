#!/usr/bin/env python3
"""Bounded exhaustive tests and their seeded defects (spec 002, User Story 3; FR-007, FR-015, FR-016a).

Kani cannot check redact, sanitize_reason, and format_token within the pr budget (kani.yaml `blocked`).
A unit test in each slice checks the same property for every input up to a bound over a small alphabet.
This tool runs these tests and their mutants. The property status is `bounded`, not `proved`.

Reads tools/verification/exhaustive.yaml (the checks: slice, test, bound) and
tools/verification/mutants/exhaustive.yaml (the mutants).

Usage:
  exhaustive_check.py check <check-id>    run the test of one check; exit 0 pass, 1 fail
  exhaustive_check.py mutant <mutant-id>  build with the mutant; exit 0 if the test fails (mutant killed),
                                          1 if it passes (mutant survived)
  exhaustive_check.py mutants             each mutant in turn; exit 1 if one survived
  exhaustive_check.py list                print the check ids and the mutant ids

run_check.py calls `check` and `mutants` (see Taskfile.yml). The bound of each test comes from VERIFY_BOUNDS
(set by run_check.py), else from profile `pr` of bounds.yaml (`exhaustive_length`). The test reads it at run
time as EXHAUSTIVE_LENGTH_<BOUND> (e.g. EXHAUSTIVE_LENGTH_REDACT).

A mutant builds with `cargo rustc --lib --profile test -- --cfg kani_mutant="<id>"`: the cfg reaches only the
slice crate, so the dependencies stay cached. Then the tool runs the test binary of that build.

FR-016a: each test prints a failing input as escaped hex only. This tool shows only the summary line, the
panic message, and the test result of the test output.

Exit codes: 0 pass, 1 property failure or surviving mutant, 2 a mutant not killed by a failed assertion,
3 usage or environment error (e.g. no cargo).
"""

from __future__ import annotations

import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

import yaml

TOOL_DIR = Path(__file__).resolve().parent
ROOT = TOOL_DIR.parent.parent
CHECKS_FILE = TOOL_DIR / "exhaustive.yaml"
MUTANTS_FILE = TOOL_DIR / "mutants" / "exhaustive.yaml"
BOUNDS_FILE = TOOL_DIR / "bounds.yaml"
ID_RE = re.compile(r"^[a-z0-9][a-z0-9-]*$")
TEST_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*(::[A-Za-z_][A-Za-z0-9_]*)*$")
# The lines of the test output that the tool shows: the summary, a panic and its message, the result.
SHOWN_RE = re.compile(r"^(exhaustive |thread '.*' (\(\d+\) )?panicked|test result|error(\[|:))")


class UsageError(Exception):
    """Bad configuration or arguments (exit 3)."""


def load_yaml(path: Path) -> dict:
    try:
        data = yaml.safe_load(path.read_text(encoding="utf-8"))
    except (OSError, yaml.YAMLError) as e:
        raise UsageError(f"cannot read {path}: {e}") from e
    if not isinstance(data, dict):
        raise UsageError(f"{path}: top level must be a map")
    return data


def load_checks() -> dict[str, dict]:
    checks = {}
    for check in load_yaml(CHECKS_FILE).get("checks") or []:
        cid = check.get("id", "")
        if not ID_RE.match(cid) or cid in checks:
            raise UsageError(f"exhaustive.yaml: bad or duplicate check id {cid!r}")
        if not (ROOT / check.get("slice", "") / "Cargo.toml").exists():
            raise UsageError(f"exhaustive.yaml: check {cid}: slice {check.get('slice')!r} has no Cargo.toml")
        if not TEST_RE.match(str(check.get("test", ""))):
            raise UsageError(f"exhaustive.yaml: check {cid}: bad test name {check.get('test')!r}")
        if not check.get("bound") or not check.get("alphabet"):
            raise UsageError(f"exhaustive.yaml: check {cid}: needs bound and alphabet")
        checks[cid] = check
    return checks


def load_mutants(checks: dict[str, dict]) -> dict[str, dict]:
    mutants = {}
    for m in load_yaml(MUTANTS_FILE).get("mutants") or []:
        mid = m.get("id", "")
        if not ID_RE.match(mid) or mid in mutants:
            raise UsageError(f"mutants/exhaustive.yaml: bad or duplicate mutant id {mid!r}")
        if m.get("check") not in checks:
            raise UsageError(f"mutants/exhaustive.yaml: mutant {mid}: unknown check {m.get('check')!r}")
        source = ROOT / str(m.get("file", ""))
        if not source.is_file() or f'kani_mutant = "{mid}"' not in source.read_text(encoding="utf-8"):
            raise UsageError(f"mutants/exhaustive.yaml: mutant {mid}: no `kani_mutant = \"{mid}\"` in {m.get('file')!r}")
        mutants[mid] = m
    return mutants


def lengths() -> dict[str, int]:
    """exhaustive_length of the active profile: VERIFY_BOUNDS, else profile pr of bounds.yaml."""
    raw = os.environ.get("VERIFY_BOUNDS")
    if raw:
        try:
            bounds = json.loads(raw)
        except ValueError as e:
            raise UsageError(f"VERIFY_BOUNDS is not JSON: {e}") from e
    else:
        bounds = load_yaml(BOUNDS_FILE)["profiles"]["pr"]
    values = bounds.get("exhaustive_length") or {}
    if not all(isinstance(v, int) and v > 0 for v in values.values()):
        raise UsageError("exhaustive_length: each bound must be a positive integer")
    return values


def build_env(bounds: dict[str, int]) -> dict:
    # credential-broker: sqlx macros read the offline data in .sqlx/ (as its Taskfile sets).
    env = dict(os.environ, SQLX_OFFLINE="true")
    for name, value in bounds.items():
        env[f"EXHAUSTIVE_LENGTH_{name.upper()}"] = str(value)
    return env


def mutant_build_command(mutant_id: str) -> list[str]:
    """Build the unit test binary of the slice crate with the mutant cfg; the dependencies stay as they are."""
    return ["cargo", "rustc", "--lib", "--profile", "test", "--message-format", "json-render-diagnostics",
            "--", "--cfg", f'kani_mutant="{mutant_id}"']


def mutant_result(built: bool, code: int, output: str) -> str:
    """killed: the test failed an assertion. survived: it passed. does-not-apply: the mutant does not build.
    not-killed: the test ended without a failed assertion (e.g. a signal or the memory limit)."""
    if not built:
        return "does-not-apply"
    if code == 0:
        return "survived"
    return "killed" if "panicked" in output else "not-killed"


def shown(text: str) -> list[str]:
    """The shown lines, and the line after a panic: its message (each test prints inputs as escaped hex)."""
    lines = text.splitlines()
    keep = []
    for i, line in enumerate(lines):
        if SHOWN_RE.match(line):
            keep.append(line)
            if "panicked" in line and i + 1 < len(lines):
                keep.append(lines[i + 1])
    return keep


def bound_of(check: dict, bounds: dict[str, int]) -> int:
    n = bounds.get(check["bound"])
    if n is None:
        raise UsageError(f"bounds: no exhaustive_length.{check['bound']} for check {check['id']}")
    return n


def cmd_check(check: dict) -> int:
    if shutil.which("cargo") is None:
        raise FileNotFoundError("cargo")
    bounds = lengths()
    n = bound_of(check, bounds)
    t0 = time.monotonic()
    proc = subprocess.run(
        ["cargo", "test", "--lib", "--", check["test"], "--exact", "--nocapture"],
        cwd=ROOT / check["slice"], env=build_env(bounds), stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        check=False,
    )
    seconds = time.monotonic() - t0
    text = proc.stdout.decode("utf-8", errors="replace")
    ok = proc.returncode == 0 and "1 passed" in text
    print(f"{check['id']} {check['test']} {'passed' if ok else 'FAILED'} {seconds:.1f}s bound={n}", flush=True)
    print("\n".join(f"  {s}" for s in shown(text)), flush=True)
    return 0 if ok else 1


def cmd_mutant(mutant: dict, check: dict) -> int:
    if shutil.which("cargo") is None:
        raise FileNotFoundError("cargo")
    bounds = lengths()
    n = bound_of(check, bounds)
    slice_dir = ROOT / check["slice"]
    env = build_env(bounds)
    t0 = time.monotonic()
    build = subprocess.run(mutant_build_command(mutant["id"]), cwd=slice_dir, env=env,
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False)
    executable = None
    for line in build.stdout.decode("utf-8", errors="replace").splitlines():
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if msg.get("reason") == "compiler-artifact" and msg.get("executable"):
            executable = msg["executable"]
    built = build.returncode == 0 and executable is not None
    code, text = 1, build.stdout.decode("utf-8", errors="replace")
    if built:
        run = subprocess.run([executable, check["test"], "--exact"], cwd=slice_dir, env=env,
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False)
        code, text = run.returncode, run.stdout.decode("utf-8", errors="replace")
    seconds = time.monotonic() - t0
    status = mutant_result(built, code, text)
    print(f"{mutant['id']} {status} {seconds:.1f}s test={check['test']} bound={n}", flush=True)
    lines = shown(text)
    if status != "killed" and not built:
        lines = [line for line in text.splitlines() if line.startswith("error")][-20:]
    print("\n".join(f"  {s}" for s in lines), flush=True)
    return {"killed": 0, "survived": 1, "does-not-apply": 1, "not-killed": 2}[status]


def main(argv: list[str]) -> int:
    try:
        checks = load_checks()
        mutants = load_mutants(checks)
        if argv == ["list"]:
            print("checks: " + " ".join(checks))
            print("mutants: " + " ".join(mutants))
            return 0
        if len(argv) == 2 and argv[0] == "check":
            if argv[1] not in checks:
                raise UsageError(f"unknown check {argv[1]!r}")
            return cmd_check(checks[argv[1]])
        if len(argv) == 2 and argv[0] == "mutant":
            if argv[1] not in mutants:
                raise UsageError(f"unknown mutant {argv[1]!r}")
            m = mutants[argv[1]]
            return cmd_mutant(m, checks[m["check"]])
        if argv == ["mutants"]:
            codes = [cmd_mutant(m, checks[m["check"]]) for m in mutants.values()]
            print(f"exhaustive mutants: {codes.count(0)} killed, {codes.count(1)} survived or do not apply,"
                  f" {codes.count(2)} not killed")
            return 1 if 1 in codes else (2 if 2 in codes else 0)
        raise UsageError(__doc__.split("Usage:", 1)[1].split("run_check.py", 1)[0].rstrip())
    except FileNotFoundError as e:
        print(f"exhaustive_check: {e} not found", file=sys.stderr)
        return 3
    except UsageError as e:
        print(f"exhaustive_check: error: {e}", file=sys.stderr)
        return 3


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
