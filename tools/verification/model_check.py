#!/usr/bin/env python3
"""Quint model checks of User Story 1 (T023; research.md R1, R2; contracts/check-cli.md).

Each check runs one Quint model, or one seeded defect of it, with the constants of a bound profile.
The constants come from VERIFY_BOUNDS (set by run_check.py), else from bounds.yaml.

Usage:
  model_check.py check <check-id> [--mutant FILE --step NAME --property P-ID] [--itf PATH]
  model_check.py list

`check` writes a main module into results/gen/ that imports the model (or the mutant) with the
constants, then runs `quint verify --backend tlc` (an exhaustive search of the bounded model).
On a violation it writes the ITF trace (--itf, default results/<check-id>.itf.json) and prints the
readable counterexample (counterexample.py).

Exit codes: 0 all properties hold, 1 a property is violated, 3 usage or environment error
(e.g. no quint), 4 the model or the mutant does not parse or type-check (mutants.py: "does not apply").

Engine: TLC for safety and liveness. Apalache (`quint verify` default) is bounded by a step count and
was too slow for these models: run_store, 3 runs, 8 steps took 164 s (2026-12-11). TLC searches the
whole state space, so a pass is a proof for the bound profile. README.md "Model checks" has the record.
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

from counterexample import parse_tlc, render_file, to_itf

TOOL_DIR = Path(__file__).resolve().parent
ROOT = TOOL_DIR.parent.parent
GEN_DIR = TOOL_DIR / "results" / "gen"
RESULTS = TOOL_DIR / "results"

RUN_STORE = "services/control-api/verification/run_store.qnt"
RUN_TOKENS = "services/credential-broker/verification/run_tokens.qnt"
RUN_WORKFLOW = "services/agent-runtime/verification/run_workflow.qnt"
RUN_LIFECYCLE = "tools/verification/protocol/run_lifecycle.qnt"


def run_ids(n: int) -> str:
    return "Set(" + ", ".join(f'"r{i}"' for i in range(1, n + 1)) + ")"


def store_consts(b: dict, profile: str, runs: int, owners: int) -> dict:
    return {
        "RUNS": run_ids(runs),
        "OWNERS": "Set(" + ", ".join(f'"o{i}"' for i in range(1, owners + 1)) + ")",
        "RUN_LIMIT": str(b["run_limit"]),
        "MAX_SEQ": "3" if profile == "full" else "2",
    }


def token_consts(b: dict, profile: str) -> dict:
    return {
        "RUNS": run_ids(1),
        "MAX_ISSUES": str(b["retries_per_step"] + 1),
        "REQUEST_LIMIT": "2",
        "REQUESTS": str(3 if profile == "pr" else 4),
    }


def workflow_consts(b: dict, profile: str, patches: str = "current") -> dict:
    legacy = {
        "current": ("true", "true", "true"),
        "no-delete-sandbox-pod": ("false", "false", "false"),
        "no-worker-loss-budget": ("true", "false", "false"),
        "no-execute-time-bound": ("true", "true", "false"),
    }[patches]
    return {
        "RUNS": run_ids(1),
        "MAX_ATTEMPTS": str(b["retries_per_step"] + 1),
        "MAX_WORKER_LOSSES": str(b["worker_restarts"]),
        "MAX_SEQ": "2",
        "DELETE_POD_PATCH": legacy[0],
        "WORKER_LOSS_PATCH": legacy[1],
        "TIME_BOUND_PATCH": legacy[2],
    }


def lifecycle_consts(b: dict, profile: str, runs: int, max_seq: int) -> dict:
    return {
        "RUNS": run_ids(runs),
        "RUN_LIMIT": str(b["run_limit"]),
        "MAX_ATTEMPTS": str(b["retries_per_step"] + 1),
        "MAX_RESTARTS": str(b["worker_restarts"]),
        "MAX_SEQ": str(max_seq),
    }


# Each check: the model file and module, the step, the property ids, and the constants per profile.
# Liveness checks name temporal properties; all others name invariants. The val of property
# P-X-01 is P_X_01 in the model.
CHECKS: dict[str, dict] = {
    "quint-safety-run-store": {
        "kind": "model_safety", "model": RUN_STORE, "module": "run_store", "step": "step",
        "properties": ["P-RUN-01", "P-RUN-02", "P-RUN-03", "P-CHUNK-01", "P-CHUNK-02"],
        "consts": lambda b, p: store_consts(b, p, runs=1, owners=1),
    },
    "quint-safety-run-limit": {
        "kind": "model_safety", "model": RUN_STORE, "module": "run_store", "step": "stepLimit",
        "properties": ["P-LIMIT-01"],
        "consts": lambda b, p: store_consts(b, p, runs=b["runs"], owners=2),
    },
    "quint-safety-run-tokens": {
        "kind": "model_safety", "model": RUN_TOKENS, "module": "run_tokens", "step": "stepTokens",
        "properties": ["P-TOKEN-01", "P-TOKEN-02"],
        "consts": token_consts,
    },
    "quint-safety-run-audit": {
        "kind": "model_safety", "model": RUN_TOKENS, "module": "run_tokens", "step": "stepAudit",
        "properties": ["P-AUDIT-01", "P-AUDIT-02", "P-AUDIT-03"],
        "consts": token_consts,
    },
    "quint-safety-run-workflow": {
        "kind": "model_safety", "model": RUN_WORKFLOW, "module": "run_workflow", "step": "step",
        "properties": ["P-WF-01", "P-WF-02", "P-WF-03"],
        "consts": workflow_consts,
    },
    "quint-safety-run-workflow-legacy": {
        "kind": "model_safety", "model": RUN_WORKFLOW, "module": "run_workflow", "step": "step",
        "properties": ["P-WF-01", "P-WF-02", "P-WF-03"],
        "variants": ["no-delete-sandbox-pod", "no-worker-loss-budget", "no-execute-time-bound"],
        "consts": workflow_consts,
    },
    "quint-safety-run-lifecycle": {
        "kind": "model_safety", "model": RUN_LIFECYCLE, "module": "run_lifecycle", "step": "step",
        "properties": ["P-WF-01", "P-REC-01", "P-TOKEN-01"],
        "consts": lambda b, p: lifecycle_consts(b, p, runs=1, max_seq=1),
        # Random search at the profile bounds after the proof (see the model header).
        "simulate": {
            "properties": ["P-WF-01", "P-REC-01", "P-TOKEN-01", "P-LIMIT-01"],
            "consts": lambda b, p: lifecycle_consts(b, p, runs=b["runs"], max_seq=1),
            "samples": {"pr": 2000, "full": 10000},
            "steps": {"pr": 60, "full": 120},
        },
    },
    "quint-liveness-run-lifecycle": {
        # stepNoProxy: `step` without the proxy requests (T109; the model gives the reason).
        "kind": "model_liveness", "model": RUN_LIFECYCLE, "module": "run_lifecycle", "step": "stepNoProxy",
        "properties": ["P-WF-01", "P-REC-01"],
        "temporal": True,
        "consts": lambda b, p: lifecycle_consts(b, p, runs=1, max_seq=0),
    },
}


class UsageError(Exception):
    pass


def _count(value: str) -> int:
    """The number of elements of a Quint set literal, e.g. Set("r1", "r2") -> 2."""
    return len(re.findall(r'"[^"]*"', value))


def profile_bounds(consts: dict) -> dict:
    """The constants of a check in the keys of the bound profile (bounds.yaml): runs, run_limit,
    worker_restarts, retries_per_step. Only the keys that the model has."""
    out: dict = {}
    if "RUNS" in consts:
        out["runs"] = _count(consts["RUNS"])
    if "RUN_LIMIT" in consts:
        out["run_limit"] = int(consts["RUN_LIMIT"])
    for name in ("MAX_RESTARTS", "MAX_WORKER_LOSSES"):
        if name in consts:
            out["worker_restarts"] = int(consts[name])
    for name in ("MAX_ATTEMPTS", "MAX_ISSUES"):
        if name in consts:
            out["retries_per_step"] = int(consts[name]) - 1
    return out


def applied_part(part: str, engine: str, exhaustive: bool, consts: dict) -> dict:
    """One entry of VERIFY_APPLIED (run_check.py): the constants that one part of the check applied."""
    plain = {k: (_count(v) if v.startswith("Set(") else v) for k, v in consts.items()}
    plain = {k: (int(v) if isinstance(v, str) and v.isdigit() else v) for k, v in plain.items()}
    return {"part": part, "engine": engine, "exhaustive": exhaustive, "bounds": profile_bounds(consts),
            "constants": plain}


def write_applied(parts: list[dict]) -> None:
    """Write the applied constants for run_check.py (FR-012a: the result states the bounds actually checked)."""
    path = os.environ.get("VERIFY_APPLIED")
    if path and parts:
        Path(path).write_text(json.dumps(parts, indent=1), encoding="utf-8")


def prop_val(prop: str) -> str:
    """P-RUN-01 -> P_RUN_01; the liveness form is P_RUN_01_LIVE."""
    return prop.replace("-", "_")


def load_bounds() -> tuple[str, dict]:
    profile = os.environ.get("VERIFY_PROFILE") or "pr"
    if profile not in ("pr", "full"):
        raise UsageError(f"profile {profile!r}: model checks run at pr or full")
    raw = os.environ.get("VERIFY_BOUNDS")
    if raw:
        bounds = json.loads(raw)
        if bounds:
            return profile, bounds
    data = yaml.safe_load((TOOL_DIR / "bounds.yaml").read_text(encoding="utf-8"))
    return profile, data["profiles"][profile]


def find_quint() -> str:
    for cand in (os.environ.get("VERIFY_BIN", "") and str(Path(os.environ["VERIFY_BIN"]) / "quint"),
                 shutil.which("quint")):
        if cand and Path(cand).exists():
            return cand
    raise UsageError("quint not found: run `task verify:setup` (exit 3)")


def write_main(name: str, source: Path, module: str, consts: dict) -> Path:
    """A main module that imports `module` of `source` with the constants."""
    GEN_DIR.mkdir(parents=True, exist_ok=True)
    target = GEN_DIR / f"{name}.qnt"
    rel = os.path.relpath(source.with_suffix(""), GEN_DIR)
    args = ", ".join(f"{k} = {v}" for k, v in consts.items())
    target.write_text(
        "// Generated by tools/verification/model_check.py. Do not edit.\n"
        f"module verify_main {{\n  import {module}({args}).* from \"{rel}\"\n}}\n",
        encoding="utf-8",
    )
    return target


def mutant_module(path: Path) -> str:
    m = re.search(r"^module\s+(\w+)", path.read_text(encoding="utf-8"), re.MULTILINE)
    if not m:
        raise UsageError(f"{path}: no module")
    return m[1]


def quint_verify(quint: str, main: Path, step: str, names: list[str], temporal: bool,
                 itf: Path | None, model: str = "model") -> tuple[int, str]:
    """Run TLC through Quint. Return (exit code of this tool, output)."""
    cmd = [quint, "verify", "--backend", "tlc", "--main", "verify_main", "--step", step]
    cmd += ["--temporal" if temporal else "--invariant", ",".join(names)]
    tlc_config = GEN_DIR / "tlc.json"
    tlc_config.write_text(json.dumps({"workers": "auto"}), encoding="utf-8")
    cmd += ["--tlc-config", str(tlc_config), "--verbosity", "3", str(main)]
    env = dict(os.environ)
    if env.get("VERIFY_BIN"):
        # Quint runs Apalache and TLC with the java of the cache (setup.sh).
        env["PATH"] = env["VERIFY_BIN"] + os.pathsep + env.get("PATH", "")
    if itf is not None:
        # A counterexample of an earlier run must not stay next to a new result.
        itf.unlink(missing_ok=True)
    # Quint writes _apalache-out/ into the working directory: keep it in results/gen.
    proc = subprocess.run(cmd, capture_output=True, text=True, env=env, cwd=GEN_DIR)
    out = proc.stdout + proc.stderr
    if proc.returncode == 0 and "[ok]" in out:
        return 0, out
    if "[violation]" in out or "found a counterexample" in out or "Temporal properties were violated" in out:
        if itf is not None:
            # The TLC backend writes no ITF file: store the printed trace as ITF (counterexample.py).
            try:
                itf.write_text(json.dumps(to_itf(parse_tlc(out), model), indent=1), encoding="utf-8")
            except ValueError:
                pass
        return 1, out
    if re.search(r"error: (parsing failed|typechecking failed)|Error \[QNT\d+\]", out):
        return 4, out
    if "Name '" in out and "not found" in out:
        return 4, out
    return 3, out


def run_check(check_id: str, mutant: Path | None, step: str | None, prop: str | None,
              itf: Path | None, variant: str | None = None) -> int:
    if check_id not in CHECKS:
        raise UsageError(f"unknown check {check_id!r}; see `model_check.py list`")
    spec = CHECKS[check_id]
    profile, bounds = load_bounds()
    quint = find_quint()
    temporal = bool(spec.get("temporal"))
    props = [prop] if prop else spec["properties"]
    names = [prop_val(p) + ("_LIVE" if temporal else "") for p in props]
    variants = [variant] if variant else spec.get("variants", [None])
    worst = 0
    applied: list[dict] = []
    for v in variants:
        consts = spec["consts"](bounds, profile) if v is None else spec["consts"](bounds, profile, v)
        if mutant is not None:
            source, module, name = mutant, mutant_module(mutant), f"{check_id}.{mutant.stem}"
        else:
            source, module, name = ROOT / spec["model"], spec["module"], check_id
        if v:
            name += f".{v}"
        main = write_main(name, source, module, consts)
        target_itf = itf or (RESULTS / f"{name}.itf.json")
        code, out = quint_verify(quint, main, step or spec["step"], names, temporal, target_itf,
                                 spec["module"])
        applied.append(applied_part(v or ("proof" if spec.get("simulate") else "check"), "tlc", True, consts))
        label = f"{check_id}{' [' + v + ']' if v else ''}"
        consts_text = " ".join(f"{k}={val}" for k, val in consts.items())
        print(f"{label}: {', '.join(props)} at {profile} ({consts_text})")
        stats = re.findall(r"(\d[\d,]*) distinct states found", out)
        if stats:
            print(f"  TLC: {stats[-1]} distinct states")
        if code == 0:
            print("  result: all properties hold")
        elif code == 1:
            print("  result: violation")
            if target_itf.exists():
                from counterexample import loop_note
                print(render_file(target_itf) + loop_note(out))
            else:
                print(out[-4000:])
        elif code == 4:
            print("  result: the model does not parse or type-check")
            print(out[-4000:])
        else:
            print("  result: tool error")
            print(out[-4000:])
        worst = code if worst == 0 or code in (1, 4) and worst == 3 else worst
    sim = spec.get("simulate")
    if sim and mutant is None and prop is None and worst == 0:
        applied.append(applied_part("simulation", "quint run", False, sim["consts"](bounds, profile)))
        worst = run_simulation(check_id, spec, sim, profile, bounds, quint)
    if mutant is None and prop is None:
        # A mutant run (mutants.py) is no check of its own: its result is quint-mutants.
        write_applied(applied)
    return worst


def run_simulation(check_id: str, spec: dict, sim: dict, profile: str, bounds: dict, quint: str) -> int:
    """Random search at the profile bounds with `quint run` (seeded by QUINT_SEED)."""
    consts = sim["consts"](bounds, profile)
    name = f"{check_id}.simulation"
    main = write_main(name, ROOT / spec["model"], spec["module"], consts)
    seed = os.environ.get("QUINT_SEED", "1")
    invariant = " and ".join(prop_val(p) for p in sim["properties"])
    cmd = [quint, "run", "--main", "verify_main", "--step", spec["step"], "--invariant", invariant,
           "--max-samples", str(sim["samples"][profile]), "--max-steps", str(sim["steps"][profile]),
           "--seed", seed, "--verbosity", "1"]
    env = dict(os.environ)
    if env.get("VERIFY_BIN"):
        env["PATH"] = env["VERIFY_BIN"] + os.pathsep + env.get("PATH", "")
    proc = subprocess.run(cmd + [str(main)], capture_output=True, text=True, env=env, cwd=GEN_DIR)
    out = proc.stdout + proc.stderr
    consts_text = " ".join(f"{k}={val}" for k, val in consts.items())
    print(f"{check_id} [simulation]: {', '.join(sim['properties'])} at {profile} ({consts_text}), "
          f"{sim['samples'][profile]} traces of up to {sim['steps'][profile]} steps, seed={seed}")
    if proc.returncode == 0 and "[ok]" in out:
        print("  result: no violation found (random search, not a proof)")
        return 0
    if "[violation]" in out:
        print("  result: violation")
        itf = RESULTS / f"{name}.itf.json"
        itf.unlink(missing_ok=True)
        subprocess.run(cmd + ["--out-itf", str(itf), str(main)], capture_output=True, text=True, env=env,
                       cwd=GEN_DIR)
        print(render_file(itf) if itf.exists() else out[-4000:])
        return 1
    print("  result: tool error")
    print(out[-4000:])
    return 4 if re.search(r"Error \[QNT\d+\]", out) else 3


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = p.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("check")
    c.add_argument("check_id")
    c.add_argument("--mutant", type=Path)
    c.add_argument("--step")
    c.add_argument("--property")
    c.add_argument("--variant")
    c.add_argument("--itf", type=Path)
    sub.add_parser("list")
    args = p.parse_args(argv)
    try:
        if args.cmd == "list":
            for check_id, spec in CHECKS.items():
                print(f"{check_id} {spec['kind']} {' '.join(spec['properties'])}")
            return 0
        return run_check(args.check_id, args.mutant, args.step, args.property, args.itf, args.variant)
    except UsageError as e:
        print(f"model_check: error: {e}", file=sys.stderr)
        return 3


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
