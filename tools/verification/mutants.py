#!/usr/bin/env python3
"""Model mutants: each seeded defect must make its property's check fail (T018; FR-015; research.md R5).

A model mutant is a Quint module in mutants/<property-id>/<name>.qnt. It imports the model as `S`
and overrides one action. Its header names the property, the check, the model, the overridden
action, and the step:

  // property: P-RUN-01
  // check: quint-safety-run-store
  // model: services/control-api/verification/run_store.qnt
  // overrides: stopWrite
  // step: step

For each mutant, `model_check.py check <check> --mutant <file> --property <id>` must find a violation.

Result per mutant:
  killed       the check found a violation of the property (good)
  survived     the check passed: the property has no effective seeded defect (exit 1)
  not_applied  the mutant does not apply: a header field is missing or unknown, the model has no
               action of the `overrides` name, or the module does not parse or type-check (exit 1)
  error        the tool did not run (exit 3)

Each property of a model check (model_check.CHECKS) needs at least one mutant (exit 1 if not).
The Kani mutants (mutants/kani.yaml) are a separate part: `task verify:kani-mutants` (kani_check.py).

Usage: mutants.py [--property P-ID] [--list]
Exit codes: 0 all killed, 1 a mutant survived or did not apply, or a property has none, 3 environment.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path

import yaml

from model_check import CHECKS, ROOT, TOOL_DIR

MUTANT_DIR = TOOL_DIR / "mutants"
FIELDS = ("property", "check", "model", "overrides", "step")


@dataclass
class Mutant:
    path: Path
    header: dict

    @property
    def name(self) -> str:
        return f"{self.path.parent.name}/{self.path.stem}"


def parse_header(path: Path) -> dict:
    header = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        m = re.match(r"//\s*(property|check|model|overrides|step):\s*(\S+)\s*$", line)
        if m:
            header[m[1]] = m[2]
        if line.startswith("module "):
            break
    return header


def find_mutants(directory: Path = MUTANT_DIR) -> list[Mutant]:
    return [Mutant(p, parse_header(p)) for p in sorted(directory.glob("P-*/*.qnt"))]


def known_properties(path: Path = TOOL_DIR / "properties.yaml") -> set[str]:
    data = yaml.safe_load(path.read_text(encoding="utf-8")) or {}
    return {p["id"] for p in data.get("properties", [])}


def applies(m: Mutant, properties: set[str], root: Path = ROOT) -> str | None:
    """The reason why the mutant does not apply, or None."""
    missing = [f for f in FIELDS if f not in m.header]
    if missing:
        return f"header field missing: {', '.join(missing)}"
    if m.header["property"] != m.path.parent.name:
        return f"property {m.header['property']} differs from its folder {m.path.parent.name}"
    if m.header["property"] not in properties:
        return f"unknown property {m.header['property']}"
    check = CHECKS.get(m.header["check"])
    if check is None:
        return f"unknown check {m.header['check']}"
    if m.header["property"] not in check["properties"]:
        return f"check {m.header['check']} does not cover {m.header['property']}"
    if check["model"] != m.header["model"]:
        return f"model {m.header['model']} is not the model of {m.header['check']}"
    model = root / m.header["model"]
    if not model.exists():
        return f"model file {m.header['model']} is missing"
    if not re.search(rf"^\s*action\s+{re.escape(m.header['overrides'])}\b", model.read_text(encoding="utf-8"),
                     re.MULTILINE):
        return f"the model has no action {m.header['overrides']}"
    return None


def check_mutant(m: Mutant, python: str = sys.executable) -> tuple[str, str]:
    """Run the check on the mutant. Return (status, output)."""
    cmd = [python, str(TOOL_DIR / "model_check.py"), "check", m.header["check"], "--mutant", str(m.path),
           "--step", m.header["step"], "--property", m.header["property"]]
    proc = subprocess.run(cmd, capture_output=True, text=True, cwd=TOOL_DIR)
    out = proc.stdout + proc.stderr
    status = {0: "survived", 1: "killed", 4: "not_applied"}.get(proc.returncode, "error")
    return status, out


def missing_mutants(mutants: list[Mutant]) -> list[str]:
    covered = {m.header.get("property") for m in mutants}
    needed = sorted({p for spec in CHECKS.values() for p in spec["properties"]})
    return [p for p in needed if p not in covered]


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    p.add_argument("--property", help="only the mutants of this property")
    p.add_argument("--list", action="store_true", help="list the mutants and exit")
    args = p.parse_args(argv)

    mutants = find_mutants()
    if args.property:
        mutants = [m for m in mutants if m.path.parent.name == args.property]
    if args.list:
        for m in mutants:
            print(f"{m.name} {m.header.get('check', '?')} overrides={m.header.get('overrides', '?')}")
        return 0

    properties = known_properties()
    results: dict[str, str] = {}
    worst = 0
    for m in mutants:
        t0 = time.monotonic()
        reason = applies(m, properties)
        if reason:
            status, out = "not_applied", reason
        else:
            status, out = check_mutant(m)
        results[m.name] = status
        print(f"{m.name} {status} {time.monotonic() - t0:.1f}s ({m.header.get('check', '?')})")
        if status != "killed":
            print("  " + "\n  ".join(out.strip().splitlines()[-30:]))
        if status in ("survived", "not_applied"):
            worst = 1
        elif status == "error" and worst == 0:
            worst = 3
    if not args.property:
        for prop in missing_mutants(mutants):
            print(f"{prop} has no model mutant (FR-015)")
            worst = 1
    killed = sum(1 for s in results.values() if s == "killed")
    print(f"model mutants: {killed} of {len(results)} killed")
    return worst


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
