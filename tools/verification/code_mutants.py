#!/usr/bin/env python3
"""Code mutants of the conformance tests (T061; research.md R5; spec FR-015; contracts/check-cli.md).

Weekly (task verify:code-mutants, profile full). For each slice of mutants/code.yaml, this tool runs
cargo-mutants on the listed files, one mutant at a time (--jobs 1), with the conformance test of the slice
as the test command (`cargo test --test <test> -- --ignored`). TMPDIR: scratch_dir(). A slice with `database` runs inside
tools/with-postgres.sh: one throwaway PostgreSQL for the whole run.

Scope: each Rust file in the `code` lists of properties.yaml must be mutated (a slice's `files`) or
excluded with a reason (`excluded`). Else exit 3: a new code file needs a decision in mutants/code.yaml.

Each surviving (missed) mutant fails the check, unless an `allow` entry of its slice matches it with a
reason. A timeout counts as killed (the test did not pass). Unviable mutants (no build) are counted only.

Output: one line per surviving mutant; the cargo-mutants log in results/code-mutants-<slice>.log; its
outcome files in results/code-mutants/<slice>/mutants.out/; the report results/code-mutants-report.json
(counts, failing and allowed survivors per slice); with --only: results/code-mutants-report-<slice>.json.

Usage:
  code_mutants.py [--only <slice>] [--config mutants/code.yaml] [--results-dir results]

Environment: CODE_MUTANTS_TMPDIR (default: <verify cache>/code-mutants-tmp), CONFORMANCE_TRACES (default: code_mutant_traces of VERIFY_BOUNDS, else conformance_traces,
else 1000), QUINT_SEED, VERIFY_BIN (cargo-mutants and quint; run_check.py puts it first on PATH).
Exit codes: 0 each mutant killed or allowed, 1 a mutant survived, 3 usage or environment error
(e.g. a scope gap, a missing tool, or a failing baseline: then the unmutated conformance test fails).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

import yaml

TOOL_DIR = Path(__file__).resolve().parent
ROOT = TOOL_DIR.parent.parent
CONFIG = TOOL_DIR / "mutants" / "code.yaml"
PROPERTIES = TOOL_DIR / "properties.yaml"
WITH_POSTGRES = ROOT / "tools" / "with-postgres.sh"
OUTCOMES = ("caught", "missed", "timeout", "unviable")
LOCATION = re.compile(r"^([^:]+):\d+:\d+: ")
# cargo-mutants exit codes: 0 all killed, 2 a mutant missed, 3 a mutant timed out, 4 the baseline failed.
CARGO_MUTANTS_RESULTS = (0, 2, 3)
CARGO_MUTANTS_BASELINE_FAILED = 4


class ConfigError(Exception):
    pass


def _regex(value: str, where: str) -> None:
    try:
        re.compile(value)
    except re.error as e:
        raise ConfigError(f"{where}: bad regex {value!r}: {e}") from e


def load_config(path: Path) -> dict:
    """mutants/code.yaml, checked: each slice has a test and files, each regex compiles, each entry a reason."""
    try:
        data = yaml.safe_load(path.read_text(encoding="utf-8")) or {}
    except (OSError, yaml.YAMLError) as e:
        raise ConfigError(f"{path}: {e}") from e
    slices, excluded = data.get("slices") or [], data.get("excluded") or []
    for s in slices:
        name = s.get("slice") or "?"
        for key in ("slice", "test", "files"):
            if not s.get(key):
                raise ConfigError(f"slice {name}: field {key} missing")
        for key in ("examine", "exclude"):
            if s.get(key):
                _regex(s[key], f"slice {name}: {key}")
        for entry in s.get("allow") or []:
            if not entry.get("mutant") or not str(entry.get("reason") or "").strip():
                raise ConfigError(f"slice {name}: each allow entry needs mutant and reason")
            _regex(entry["mutant"], f"slice {name}: allow")
    for entry in excluded:
        if not entry.get("file") or not str(entry.get("reason") or "").strip():
            raise ConfigError(f"excluded {entry.get('file', '?')}: each entry needs file and reason")
    return {"slices": slices, "excluded": excluded}


def rust_code_files(properties: Path) -> set[str]:
    """The Rust files (.rs) of the `code` lists of properties.yaml."""
    data = yaml.safe_load(properties.read_text(encoding="utf-8"))
    return {f for p in data.get("properties", []) for f in p.get("code") or [] if f.endswith(".rs")}


def scope_errors(cfg: dict, code_files: set[str]) -> list[str]:
    mutated = {f"services/{s['slice']}/{f}" for s in cfg["slices"] for f in s["files"]}
    excluded = {e["file"] for e in cfg["excluded"]}
    errors = [f"{f}: in both a slice and excluded" for f in sorted(mutated & excluded)]
    errors += [f"{f}: a code file of properties.yaml with no decision: add it to a slice or to excluded "
               "(mutants/code.yaml)" for f in sorted(code_files - mutated - excluded)]
    errors += [f"{f}: mutated, but not a code file of properties.yaml" for f in sorted(mutated - code_files)]
    return errors


def traces() -> str:
    if os.environ.get("CONFORMANCE_TRACES"):
        return os.environ["CONFORMANCE_TRACES"]
    try:
        bounds = json.loads(os.environ.get("VERIFY_BOUNDS", "{}"))
    except ValueError:
        bounds = {}
    return str(bounds.get("code_mutant_traces") or bounds.get("conformance_traces") or 1000)


def command(s: dict, out_dir: Path) -> list[str]:
    cmd = ["cargo", "mutants", "--jobs", "1", "--no-shuffle", "--cap-lints", "true"]
    for f in s["files"]:
        cmd += ["--file", f]
    if s.get("examine"):
        cmd += ["--re", s["examine"]]
    if s.get("exclude"):
        cmd += ["--exclude-re", s["exclude"]]
    # --cargo-arg reaches the build and the test (the trailing args reach only the test, so the build would
    # build every test target). The second `--` passes --ignored to the test binary (measured 2026-12-11).
    cmd += ["--output", str(out_dir), f"--cargo-arg=--test={s['test']}", "--", "--", "--ignored"]
    if s.get("database"):
        cmd = [str(WITH_POSTGRES), s["database"], *cmd]
    return cmd


def scratch_dir() -> Path:
    """TMPDIR of cargo-mutants: its copy of the slice and the build. On disk, outside the slice (a TMPDIR inside
    the copied tree makes cargo-mutants copy its own copy), and not /tmp: a tmpfs /tmp holds the build in memory."""
    if os.environ.get("CODE_MUTANTS_TMPDIR"):
        return Path(os.environ["CODE_MUTANTS_TMPDIR"])
    cache = os.environ.get("VERIFY_CACHE") or os.path.join(
        os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache"), "temporal-verify")
    return Path(cache) / "code-mutants-tmp"


def run_slice(s: dict, out_dir: Path, env: dict, log) -> int:
    cmd = command(s, out_dir)
    log.write(f"$ {' '.join(cmd)}\n")
    log.flush()
    return subprocess.run(cmd, cwd=ROOT / "services" / s["slice"], env=env, stdout=log,
                          stderr=subprocess.STDOUT).returncode


def outcomes(out_dir: Path) -> dict[str, list[str]]:
    got = {}
    for name in OUTCOMES:
        path = out_dir / "mutants.out" / f"{name}.txt"
        text = path.read_text(encoding="utf-8") if path.exists() else ""
        got[name] = [line for line in text.splitlines() if line.strip()]
    return got


def without_location(mutant: str) -> str:
    return LOCATION.sub(r"\1: ", mutant, count=1)


def judge(missed: list[str], allow: list[dict]) -> tuple[list[str], list[tuple[str, str]]]:
    """(failing survivors, [(allowed survivor, reason)])."""
    failing, allowed = [], []
    for m in missed:
        entry = next((a for a in allow if re.search(a["mutant"], without_location(m))), None)
        if entry is None:
            failing.append(m)
        else:
            allowed.append((m, entry["reason"]))
    return failing, allowed


def unused_allow(missed: list[str], allow: list[dict]) -> list[str]:
    return [a["mutant"] for a in allow if not any(re.search(a["mutant"], without_location(m)) for m in missed)]


def slice_report(name: str, got: dict[str, list[str]], failing: list[str], allowed: list[tuple[str, str]]) -> dict:
    return {
        "slice": name,
        "counts": {k: len(got.get(k, [])) for k in OUTCOMES},
        "failing": failing,
        "allowed": [{"mutant": m, "reason": r} for m, r in allowed],
        "timeout": got.get("timeout", []),
    }


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="Code mutants of the conformance tests (cargo-mutants).")
    ap.add_argument("--config", type=Path, default=CONFIG)
    ap.add_argument("--results-dir", type=Path, default=TOOL_DIR / "results")
    ap.add_argument("--only", help="run one slice, e.g. control-api")
    args = ap.parse_args(argv)
    try:
        cfg = load_config(args.config)
    except ConfigError as e:
        print(f"code_mutants: {e}")
        return 3
    errors = scope_errors(cfg, rust_code_files(PROPERTIES))
    if errors:
        for e in errors:
            print(f"code_mutants: scope: {e}")
        return 3
    for tool in ("cargo", "cargo-mutants"):
        if shutil.which(tool) is None:
            print(f"code_mutants: {tool} is not installed (task verify:setup)")
            return 3
    slices = [s for s in cfg["slices"] if args.only in (None, s["slice"])]
    if not slices:
        print(f"code_mutants: no slice {args.only} in {args.config}")
        return 3
    args.results_dir.mkdir(parents=True, exist_ok=True)
    tmp = scratch_dir()
    tmp.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ, CONFORMANCE_TRACES=traces(), SQLX_OFFLINE="true", TMPDIR=str(tmp))
    rc, reports = 0, []
    for s in slices:
        out_dir = args.results_dir / "code-mutants" / s["slice"]
        shutil.rmtree(out_dir, ignore_errors=True)
        out_dir.mkdir(parents=True)
        log_path = args.results_dir / f"code-mutants-{s['slice']}.log"
        with log_path.open("w", encoding="utf-8") as log:
            code = run_slice(s, out_dir, env, log)
        if code not in CARGO_MUTANTS_RESULTS:
            what = ("the baseline failed: the unmutated conformance test does not pass"
                    if code == CARGO_MUTANTS_BASELINE_FAILED else f"cargo-mutants exited {code}")
            print(f"{s['slice']} ERROR {what} ({log_path})", flush=True)
            reports.append({"slice": s["slice"], "error": what})
            rc = rc or 3
            continue
        got = outcomes(out_dir)
        failing, allowed = judge(got["missed"], s.get("allow") or [])
        reports.append(slice_report(s["slice"], got, failing, allowed))
        counts = " ".join(f"{k}={len(got[k])}" for k in OUTCOMES)
        print(f"{s['slice']} {'FAIL' if failing else 'pass'} {counts} allowed={len(allowed)}", flush=True)
        for m in failing:
            print(f"  SURVIVED {m}")
        for m, reason in allowed:
            print(f"  allowed {m} ({reason})")
        for pattern in unused_allow(got["missed"], s.get("allow") or []):
            print(f"  note: allow entry {pattern!r} matched no survivor; remove it if the mutant is killed now")
        if failing:
            rc = 1
    # One slice (a weekly part): its own report, so the parts of a local verify:full keep each report.
    report = f"code-mutants-report-{args.only}.json" if args.only else "code-mutants-report.json"
    (args.results_dir / report).write_text(
        json.dumps({"traces": env["CONFORMANCE_TRACES"], "slices": reports}, indent=2) + "\n", encoding="utf-8")
    return rc


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
