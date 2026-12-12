#!/usr/bin/env python3
"""Kani function proofs and their seeded defects (spec 002, User Story 3; T041, FR-007, FR-015, FR-016a).

Reads tools/verification/kani.yaml (the checks: slice, bound, harnesses) and
tools/verification/mutants/kani.yaml (the Kani mutants).

Usage:
  kani_check.py check <check-id>    run the harnesses of one check; exit 0 all proved, 1 a harness failed
  kani_check.py mutant <mutant-id>  build with the mutant; exit 0 if its harness fails (mutant killed),
                                    1 if the harness passes (mutant survived)
  kani_check.py mutants             each mutant in turn; exit 1 if one survived
  kani_check.py mutants --part <p>  only the mutants of PR part <p> (field `part` of mutants/kani.yaml;
                                    task verify:ci-kani-mutants-<p>, one CI job each, SC-004)
  kani_check.py list                print the check ids and the mutant ids

run_check.py calls `check` and `mutants` (see Taskfile.yml). The input bound of each harness comes from
VERIFY_BOUNDS (set by run_check.py), else from profile `pr` of bounds.yaml (`kani_input_bytes`).
The bound reaches the code at build time as KANI_INPUT_BYTES_<BOUND> (e.g. KANI_INPUT_BYTES_REDACT).

A mutant builds with `--cfg kani_mutant="<id>"` in a target directory of its own
(<slice>/target/kani-mutants/<id>), so the proof build of the slice stays cached.

FR-016a: Kani prints a failing input only as escaped hex bytes (secret_guard.hex_escape), never as raw text.
The concrete playback test of a failure is parsed for its byte values and then dropped.

Exit codes: 0 pass, 1 property failure or surviving mutant, 3 usage or environment error (e.g. no cargo-kani).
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

from secret_guard import hex_escape

TOOL_DIR = Path(__file__).resolve().parent
ROOT = TOOL_DIR.parent.parent
CHECKS_FILE = TOOL_DIR / "kani.yaml"
MUTANTS_FILE = TOOL_DIR / "mutants" / "kani.yaml"
BOUNDS_FILE = TOOL_DIR / "bounds.yaml"
ID_RE = re.compile(r"^[a-z0-9][a-z0-9-]*$")
HARNESS_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*(::[A-Za-z_][A-Za-z0-9_]*)*$")
VEC_RE = re.compile(r"vec!\[([0-9,\s]*)\]")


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
            raise UsageError(f"kani.yaml: bad or duplicate check id {cid!r}")
        if not (ROOT / check.get("slice", "") / "Cargo.toml").exists():
            raise UsageError(f"kani.yaml: check {cid}: slice {check.get('slice')!r} has no Cargo.toml")
        harnesses = check.get("harnesses") or []
        if not harnesses:
            raise UsageError(f"kani.yaml: check {cid}: no harnesses")
        for h in harnesses:
            if not HARNESS_RE.match(str(h.get("name", ""))):
                raise UsageError(f"kani.yaml: check {cid}: bad harness name {h.get('name')!r}")
            unwind = h.get("unwind")
            if not (isinstance(unwind, int) or (isinstance(unwind, str) and re.fullmatch(r"n(\*\d+)?(\+\d+)?", unwind))):
                raise UsageError(f"kani.yaml: harness {h['name']}: unwind must be an integer or 'n[*k][+c]'")
        checks[cid] = check
    return checks


def load_mutants(checks: dict[str, dict]) -> dict[str, dict]:
    mutants = {}
    for m in load_yaml(MUTANTS_FILE).get("mutants") or []:
        mid = m.get("id", "")
        if not ID_RE.match(mid) or mid in mutants:
            raise UsageError(f"mutants/kani.yaml: bad or duplicate mutant id {mid!r}")
        check = checks.get(m.get("check"))
        if check is None:
            raise UsageError(f"mutants/kani.yaml: mutant {mid}: unknown check {m.get('check')!r}")
        if m.get("harness") not in [h["name"] for h in check["harnesses"]]:
            raise UsageError(f"mutants/kani.yaml: mutant {mid}: harness {m.get('harness')!r} is not in check {check['id']}")
        source = ROOT / str(m.get("file", ""))
        if not source.is_file() or f'kani_mutant = "{mid}"' not in source.read_text(encoding="utf-8"):
            raise UsageError(f"mutants/kani.yaml: mutant {mid}: no `kani_mutant = \"{mid}\"` in {m.get('file')!r}")
        if not ID_RE.match(str(m.get("part", ""))):
            raise UsageError(f"mutants/kani.yaml: mutant {mid}: bad or missing part {m.get('part')!r}")
        mutants[mid] = m
    return mutants


def input_bytes() -> dict[str, int]:
    """kani_input_bytes of the active profile: VERIFY_BOUNDS, else profile pr of bounds.yaml."""
    raw = os.environ.get("VERIFY_BOUNDS")
    if raw:
        try:
            bounds = json.loads(raw)
        except ValueError as e:
            raise UsageError(f"VERIFY_BOUNDS is not JSON: {e}") from e
    else:
        bounds = load_yaml(BOUNDS_FILE)["profiles"]["pr"]
    values = bounds.get("kani_input_bytes") or {}
    if not all(isinstance(v, int) and v > 0 for v in values.values()):
        raise UsageError("kani_input_bytes: each bound must be a positive integer")
    return values


def unwind_of(spec, n: int) -> int:
    if isinstance(spec, int):
        return spec
    m = re.fullmatch(r"n(?:\*(\d+))?(?:\+(\d+))?", spec)
    return n * int(m[1] or 1) + int(m[2] or 0)


def kani_command(harness: str, unwind: int, playback: bool = False) -> list[str]:
    """The cargo kani command. Concrete playback needs much more memory (measured: 2.2 -> 4 GiB), so only a
    second run after a failure asks for it (playback=True)."""
    cargo_kani = shutil.which("cargo-kani")
    if cargo_kani is None:
        raise FileNotFoundError("cargo-kani")
    cmd = [
        cargo_kani, "kani", "--lib", "--exact", "--harness", harness, "--default-unwind", str(unwind),
        "-Z", "stubbing", "--output-format", "terse",
    ]
    if playback:
        cmd += ["-Z", "concrete-playback", "--concrete-playback=print"]
    return cmd


def safe_output(text: str) -> tuple[list[str], list[str]]:
    """(lines to show, failing inputs as hex). Drop each concrete playback test; keep its bytes as hex."""
    shown: list[str] = []
    inputs: list[str] = []
    in_test = False
    for line in text.splitlines():
        if "concrete_vals" in line or line.startswith("Concrete playback unit test"):
            in_test = True
        if in_test:
            for m in VEC_RE.finditer(line):
                values = [int(v) for v in m[1].replace(" ", "").split(",") if v]
                inputs.append(hex_escape(bytes(v & 0xFF for v in values)))
            if line.startswith("}"):
                in_test = False
            continue
        if re.search(r"FAILURE|FAILED|SUCCESSFUL|Failed Checks|unwinding assertion|^error|Complete -|panicked", line):
            shown.append(line)
    return shown, inputs


def run_harness(slice_dir: Path, harness: str, unwind: int, env: dict, target_dir: Path | None = None) -> tuple[bool, float, list[str]]:
    """Run one harness. Return (proved, seconds, lines to show). If a check fails: run it again with concrete
    playback to get the failing input; print that input as escaped hex only (FR-016a)."""
    def run(playback: bool) -> tuple[int, str]:
        cmd = kani_command(harness, unwind, playback)
        if target_dir is not None:
            cmd += ["--target-dir", str(target_dir)]
        proc = subprocess.run(cmd, cwd=slice_dir, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, check=False)
        return proc.returncode, proc.stdout.decode("utf-8", errors="replace")

    t0 = time.monotonic()
    code, text = run(playback=False)
    seconds = time.monotonic() - t0
    shown, _ = safe_output(text)
    proved = code == 0 and "VERIFICATION:- SUCCESSFUL" in text
    if not proved and "VERIFICATION:- FAILED" not in text:
        # A build error or another tool failure (e.g. the memory limit): show the tail without playback tests.
        shown += [line for line in text.splitlines()[-40:] if "vec![" not in line]
    if not proved and "Failed Checks" in text:
        _, replay = run(playback=True)
        _, inputs = safe_output(replay)
        shown += [f"failing input value {i + 1} (escaped hex): {h}" for i, h in enumerate(inputs)]
    return proved, seconds, shown


def build_env(bounds: dict[str, int], mutant: str | None = None) -> dict:
    # credential-broker: sqlx macros read the offline data in .sqlx/ (as its Taskfile sets).
    env = dict(os.environ, SQLX_OFFLINE="true")
    if env.get("VERIFY_BIN"):
        env["PATH"] = env["VERIFY_BIN"] + os.pathsep + env.get("PATH", "")
    for name, value in bounds.items():
        env[f"KANI_INPUT_BYTES_{name.upper()}"] = str(value)
    if mutant is not None:
        env["RUSTFLAGS"] = (env.get("RUSTFLAGS", "") + f' --cfg kani_mutant="{mutant}"').strip()
    return env


def cmd_check(check: dict) -> int:
    if check.get("blocked"):
        print(f"{check['id']} not run: blocked: {check['blocked']}")
        return 3
    bounds = input_bytes()
    n = bounds.get(check["bound"])
    if n is None:
        raise UsageError(f"bounds: no kani_input_bytes.{check['bound']} for check {check['id']}")
    env = build_env(bounds)
    failed = 0
    for h in check["harnesses"]:
        unwind = unwind_of(h["unwind"], n)
        proved, seconds, shown = run_harness(ROOT / check["slice"], h["name"], unwind, env)
        print(f"{check['id']} {h['name']} {'proved' if proved else 'FAILED'} {seconds:.1f}s "
              f"bound={n} bytes unwind={unwind}", flush=True)
        if not proved:
            failed += 1
            print("\n".join(f"  {s}" for s in shown), flush=True)
    return 1 if failed else 0


def cmd_mutant(mutant: dict, check: dict) -> int:
    if check.get("blocked"):
        print(f"{mutant['id']} not run: its check {check['id']} is blocked: {check['blocked']}")
        return 3
    bounds = input_bytes()
    n = bounds[check["bound"]]
    harness = next(h for h in check["harnesses"] if h["name"] == mutant["harness"])
    unwind = unwind_of(harness["unwind"], n)
    env = build_env(bounds, mutant["id"])
    slice_dir = ROOT / check["slice"]
    target = slice_dir / "target" / "kani-mutants" / mutant["id"]
    proved, seconds, shown = run_harness(slice_dir, harness["name"], unwind, env, target)
    built = not any(s.startswith("error") for s in shown)
    if not built:
        # A mutant that no longer compiles no longer applies: it fails the check (contracts/check-cli.md).
        print(f"{mutant['id']} does-not-apply {seconds:.1f}s (the cfg variant does not compile)")
        print("\n".join(f"  {s}" for s in shown))
        return 1
    if not proved and not killed_by_a_property(shown):
        # The memory or time limit, or only an unwinding assertion: no proof that the harness sees the defect.
        print(f"{mutant['id']} not-killed {seconds:.1f}s harness={harness['name']} bound={n} bytes (no property failed)")
        print("\n".join(f"  {s}" for s in shown[-20:]), flush=True)
        return 2
    status = "survived" if proved else "killed"
    print(f"{mutant['id']} {status} {seconds:.1f}s harness={harness['name']} bound={n} bytes", flush=True)
    if not proved:
        print("\n".join(f"  {s}" for s in shown if "failing input" in s or "Failed Checks" in s), flush=True)
    return 1 if proved else 0


def killed_by_a_property(shown: list[str]) -> bool:
    """True if Kani reports a failed check other than an unwinding assertion (a real property failure)."""
    for line in shown:
        if line.startswith("Failed Checks:"):
            checks = line.split(":", 1)[1].split(", ")
            if any(not c.strip().startswith("unwinding assertion") for c in checks):
                return True
    return False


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
        if argv[:1] == ["mutants"] and (len(argv) == 1 or (len(argv) == 3 and argv[1] == "--part")):
            # A mutant of a blocked check is listed, not run; it does not count as killed.
            part = argv[2] if len(argv) == 3 else None
            chosen = [m for m in mutants.values() if part is None or m["part"] == part]
            if not chosen:
                raise UsageError(f"no mutant has part {part!r}")
            codes = [cmd_mutant(m, checks[m["check"]]) for m in chosen]
            survived, open_, blocked = codes.count(1), codes.count(2), codes.count(3)
            label = f" (part {part})" if part else ""
            print(f"kani mutants{label}: {codes.count(0)} killed, {survived} survived, {open_} not killed (limit),"
                  f" {blocked} blocked (not run)")
            return 1 if survived else (2 if open_ else 0)
        raise UsageError(__doc__.split("Usage:", 1)[1].split("run_check.py", 1)[0].rstrip())
    except FileNotFoundError as e:
        print(f"kani_check: {e} not found; run `task verify:setup`", file=sys.stderr)
        return 3
    except UsageError as e:
        print(f"kani_check: error: {e}", file=sys.stderr)
        return 3


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
