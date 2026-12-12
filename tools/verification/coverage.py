#!/usr/bin/env python3
"""Coverage check of the formal properties: `task verify:coverage` (T007, FR-010, FR-021).

Reads tools/verification/properties.yaml (the coverage list) and the levels table in
tools/verification/README.md (the single source of the verification levels).

The file has two lists:
  checks      id, kind, task, properties (the property ids that the check covers)
  properties  data-model.md "Property": id, statement, kind, source, checks, code, mutants,
              bounds, levels, status, notes

The check fails (exit 1) if:
  - a property has no check, no mutant, no level, no code, or no bounds
    (exception: a CRED property with status not_covered; it still needs the field `bounds`, e.g. {});
  - a bound names a check that the property does not name, or gives no text (bound and reason, T113);
  - a check names an unknown property, or a property names an unknown check;
  - a check and a property do not name each other;
  - a property names a level that the levels table does not give to one of its checks;
  - a mutant registry of a property (a .yaml file in `mutants`, e.g. mutants/kani.yaml) registers no
    mutant of the property, or a mutant of it names a check that the property does not name (FR-015);
  - a field breaks its rule (id format, enum value, missing file);
  - a property in a model (`val P_<AREA>_<NN>` or `temporal P_<AREA>_<NN>_LIVE` in MODEL_GLOBS) has no comment
    line `// Source: <its source in properties.yaml>` right above it, or names no property of the list (T114,
    FR-002); a property with a model check is stated in no model (only if the root has a model file).

Exit codes: 0 pass, 1 coverage gaps, 3 usage error (missing file, no levels table, bad YAML).
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

import yaml

LEVELS = ("local", "pr", "weekly", "dev", "test", "prod")
PROPERTY_KINDS = ("safety", "liveness", "function")
STATUSES = ("proved", "bounded", "conformance_checked", "not_covered")
CHECK_KINDS = (
    "model_safety",
    "model_liveness",
    "mutation",
    "conformance",
    "history_trace",
    "function_proof",
    "bounded_test",
    "invariant_probe",
    "dependency_health",
)
ID_RE = re.compile(r"^P-(RUN|CHUNK|LIMIT|TOKEN|AUDIT|WF|REC|FN|CRED)-\d{2}$")
PROPERTY_FIELDS = {
    "id", "statement", "kind", "source", "checks", "code", "mutants", "bounds", "levels", "status", "notes",
}
CHECK_FIELDS = {"id", "kind", "task", "properties"}
TABLE_START = "<!-- levels-table:start -->"
TABLE_END = "<!-- levels-table:end -->"
# A cell gives no check of its column to the level if it is empty, a dash, "no", or "inherited ...".
NOT_GIVEN_RE = re.compile(r"^(|[—–-]|no|inherited\b.*)$", re.IGNORECASE)

TOOL_DIR = Path(__file__).resolve().parent
ROOT = TOOL_DIR.parent.parent
# The models (FR-002): the component models of the slices and the protocol model. Not the seeded defects (mutants/).
MODEL_GLOBS = ("services/*/verification/*.qnt", "tools/verification/protocol/*.qnt")
MODEL_KINDS = ("model_safety", "model_liveness")
MODEL_PROPERTY_RE = re.compile(r"^\s*(?:val|temporal)\s+(P_([A-Z]+)_(\d{2})(?:_LIVE)?)\b")


class CoverageError(Exception):
    """A usage error: the input cannot be read (exit 3)."""


def _cells(line: str) -> list[str]:
    return [c.strip() for c in line.strip().strip("|").split("|")]


def load_levels_table(readme: Path) -> dict[str, set[str]]:
    """Parse the levels table: level -> the check kinds that the level runs."""
    try:
        text = readme.read_text(encoding="utf-8")
    except OSError as e:
        raise CoverageError(f"cannot read {readme}: {e}") from e
    if TABLE_START not in text or TABLE_END not in text:
        raise CoverageError(f"no levels table in {readme} (markers {TABLE_START} ... {TABLE_END})")
    block = text.split(TABLE_START, 1)[1].split(TABLE_END, 1)[0]
    rows = [line for line in block.splitlines() if line.strip().startswith("|")]
    if len(rows) < 3:
        raise CoverageError(f"levels table in {readme} has no rows")
    header = _cells(rows[0])
    column_kinds = [set(re.findall(r"`([a-z_]+)`", h)) & set(CHECK_KINDS) for h in header]
    table: dict[str, set[str]] = {}
    for row in rows[2:]:
        cells = _cells(row)
        level = cells[0].strip("`* ")
        if level not in LEVELS:
            raise CoverageError(f"levels table: unknown level {cells[0]!r}")
        given: set[str] = set()
        for kinds, cell in zip(column_kinds, cells):
            if kinds and not NOT_GIVEN_RE.match(cell.replace("*", "").strip()):
                given |= kinds
        table[level] = given
    missing = set(LEVELS) - set(table)
    if missing:
        raise CoverageError(f"levels table: missing levels {sorted(missing)}")
    return table


def _list(value) -> list:
    return value if isinstance(value, list) else []


def _validate_checks(checks, property_ids: set[str]) -> tuple[list[str], dict[str, dict]]:
    errors: list[str] = []
    by_id: dict[str, dict] = {}
    for check in checks:
        cid = check.get("id") if isinstance(check, dict) else None
        if not isinstance(cid, str) or not cid:
            errors.append(f"check {check!r}: no id")
            continue
        if cid in by_id:
            errors.append(f"check {cid}: duplicate id")
        by_id[cid] = check
        for field in set(check) - CHECK_FIELDS:
            errors.append(f"check {cid}: unknown field {field!r}")
        if check.get("kind") not in CHECK_KINDS:
            errors.append(f"check {cid}: kind {check.get('kind')!r} is not one of {', '.join(CHECK_KINDS)}")
        if not isinstance(check.get("task"), str) or not check["task"].strip():
            errors.append(f"check {cid}: no task")
        names = _list(check.get("properties"))
        if not names and check.get("kind") != "dependency_health":
            errors.append(f"check {cid}: names no property (only dependency_health may)")
        for pid in names:
            if pid not in property_ids:
                errors.append(f"check {cid}: names unknown property {pid}")
    return errors, by_id


def _registry_errors(pid: str, path: str, checks: list, root: Path) -> list[str]:
    """A mutant registry (e.g. mutants/kani.yaml) counts for a property only if one of its entries names the
    property, and each such entry names a check of the property (T078, FR-015)."""
    try:
        data = yaml.safe_load((root / path).read_text(encoding="utf-8"))
    except (OSError, yaml.YAMLError) as e:
        return [f"{pid}: mutant registry {path} does not parse: {e}"]
    entries = [m for m in _list(data.get("mutants") if isinstance(data, dict) else None) if isinstance(m, dict)]
    mine = [m for m in entries if m.get("property") == pid]
    if not mine:
        return [f"{pid}: mutant registry {path} registers no mutant of {pid} (FR-015)"]
    return [
        f"{pid}: mutant {m.get('id')} of {path} names check {m.get('check')!r}, not a check of {pid}"
        for m in mine if m.get("check") not in checks
    ]


def _validate_property(prop: dict, checks: dict[str, dict], table, root: Path) -> list[str]:
    pid = prop["id"]
    errors = [f"{pid}: unknown field {f!r}" for f in sorted(set(prop) - PROPERTY_FIELDS)]
    if not ID_RE.match(pid):
        errors.append(f"{pid}: id does not match P-<area>-<nn> ({ID_RE.pattern})")
    for field in ("statement", "source"):
        if not isinstance(prop.get(field), str) or not prop[field].strip():
            errors.append(f"{pid}: no {field}")
    if prop.get("kind") not in PROPERTY_KINDS:
        errors.append(f"{pid}: kind {prop.get('kind')!r} is not one of {', '.join(PROPERTY_KINDS)}")
    status = prop.get("status")
    if status not in STATUSES:
        errors.append(f"{pid}: status {status!r} is not one of {', '.join(STATUSES)}")
    bounds = prop.get("bounds")
    if "bounds" not in prop:
        errors.append(f"{pid}: no bounds (Property.bounds is missing; FR-010)")
    elif not isinstance(bounds, dict):
        errors.append(f"{pid}: bounds must be a map of check id -> bound and reason")
    if "notes" in prop and not isinstance(prop["notes"], str):
        errors.append(f"{pid}: notes must be a string")
    for field in ("checks", "code", "mutants", "levels"):
        if field in prop and not isinstance(prop[field], list):
            errors.append(f"{pid}: {field} must be a list")

    names = _list(prop.get("checks"))
    levels = _list(prop.get("levels"))
    exempt = pid.startswith("P-CRED-") and status == "not_covered"
    if not exempt:
        for field, what in (("checks", "no check"), ("mutants", "no mutant"),
                            ("levels", "no level"), ("code", "no code")):
            if not _list(prop.get(field)):
                errors.append(f"{pid}: {what} (Property.{field} is empty)")
        if isinstance(bounds, dict) and not bounds:
            errors.append(f"{pid}: no bounds (Property.bounds is empty; FR-010)")
    if isinstance(bounds, dict):
        for cid, text in bounds.items():
            if cid not in _list(prop.get("checks")):
                errors.append(f"{pid}: bounds of {cid}, but {pid} does not name check {cid}")
            if not isinstance(text, str) or not text.strip():
                errors.append(f"{pid}: bounds of {cid} give no bound and reason")

    for path in _list(prop.get("code")) + _list(prop.get("mutants")):
        if not (root / path).exists():
            errors.append(f"{pid}: path {path} not found")
        elif path in _list(prop.get("mutants")) and str(path).endswith((".yaml", ".yml")):
            errors += _registry_errors(pid, path, names, root)

    known = [checks[c] for c in names if c in checks]
    for c in names:
        if c not in checks:
            errors.append(f"{pid}: names unknown check {c}")
        elif pid not in _list(checks[c].get("properties")):
            errors.append(f"{pid}: names check {c}, but check {c} does not name {pid}")
    for level in levels:
        if level not in table:
            errors.append(f"{pid}: level {level!r} is not in the levels table ({', '.join(LEVELS)})")
        elif known and not any(c.get("kind") in table[level] for c in known):
            kinds = sorted({str(c.get("kind")) for c in known})
            errors.append(
                f"{pid}: names level {level}, but the levels table gives none of its check kinds "
                f"({', '.join(kinds)}) to {level}"
            )
    return errors


def _model_errors(by_id: dict[str, dict], checks: dict[str, dict], root: Path) -> list[str]:
    """T114, FR-002: each property statement in a model links its source requirement."""
    errors: list[str] = []
    stated: set[str] = set()
    files = sorted({f for g in MODEL_GLOBS for f in root.glob(g) if f.is_file()})
    for path in files:
        rel = path.relative_to(root).as_posix()
        lines = path.read_text(encoding="utf-8").splitlines()
        for i, line in enumerate(lines):
            m = MODEL_PROPERTY_RE.match(line)
            if not m:
                continue
            name, pid = m[1], f"P-{m[2]}-{m[3]}"
            prop = by_id.get(pid)
            if prop is None:
                errors.append(f"{rel}: {name} states {pid}, which properties.yaml does not list")
                continue
            stated.add(pid)
            comments = []
            for above in reversed(lines[:i]):
                if not above.strip().startswith("//"):
                    break
                comments.append(above.strip())
            source = str(prop.get("source", "")).strip()
            if not any(c.startswith("// Source:") and c[len("// Source:"):].strip() == source for c in comments):
                errors.append(f"{rel}: {name} has no source link right above it: `// Source: {source}` (FR-002)")
    if files:
        for pid, prop in by_id.items():
            kinds = {checks[c].get("kind") for c in _list(prop.get("checks")) if c in checks}
            if kinds & set(MODEL_KINDS) and pid not in stated:
                errors.append(f"{pid}: has a model check but is stated in no model ({', '.join(MODEL_GLOBS)})")
    return errors


def validate(data, table: dict[str, set[str]], root: Path) -> list[str]:
    """Return the coverage errors of a parsed properties.yaml; empty if it passes."""
    if not isinstance(data, dict):
        return ["properties.yaml: top level must be a map with `checks` and `properties`"]
    errors = [f"properties.yaml: unknown top-level key {k!r}" for k in sorted(set(data) - {"checks", "properties"})]
    props = [p for p in _list(data.get("properties")) if isinstance(p, dict)]
    if not props:
        errors.append("properties.yaml: no properties")
    property_ids: set[str] = set()
    for p in props:
        if not isinstance(p.get("id"), str):
            errors.append(f"property {p!r}: no id")
            continue
        if p["id"] in property_ids:
            errors.append(f"{p['id']}: duplicate id")
        property_ids.add(p["id"])
    check_errors, checks = _validate_checks(_list(data.get("checks")), property_ids)
    errors += check_errors
    by_id = {p["id"]: p for p in props if isinstance(p.get("id"), str)}
    for cid, check in checks.items():
        for pid in _list(check.get("properties")):
            if pid in by_id and cid not in _list(by_id[pid].get("checks")):
                errors.append(f"check {cid}: names {pid}, but {pid} does not name check {cid}")
    for p in by_id.values():
        errors += _validate_property(p, checks, table, root)
    errors += _model_errors(by_id, checks, root)
    return errors


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--properties", type=Path, default=TOOL_DIR / "properties.yaml")
    ap.add_argument("--readme", type=Path, default=TOOL_DIR / "README.md")
    ap.add_argument("--root", type=Path, default=ROOT, help="repository root for code and mutant paths")
    try:
        args = ap.parse_args(argv)
    except SystemExit as e:
        return 0 if e.code == 0 else 3
    try:
        table = load_levels_table(args.readme)
        data = yaml.safe_load(args.properties.read_text(encoding="utf-8"))
    except (CoverageError, OSError, yaml.YAMLError) as e:
        print(f"coverage: error: {e}", file=sys.stderr)
        return 3

    errors = validate(data, table, args.root)
    props = [p for p in _list(data.get("properties")) if isinstance(p, dict)] if isinstance(data, dict) else []
    statuses = {s: sum(1 for p in props if p.get("status") == s) for s in STATUSES}
    summary = ", ".join(f"{n} {s}" for s, n in statuses.items())
    for e in errors:
        print(f"coverage: {e}")
    if not errors:
        print(f"coverage: pass: {len(props)} properties ({summary})")
        return 0
    print(f"coverage: FAIL: {len(errors)} errors; {len(props)} properties ({summary})")
    if statuses["not_covered"]:
        print(
            f"coverage: {statuses['not_covered']} properties are not_covered. This is expected until the "
            "user stories add their checks and mutants (test-first; specs/002-formal-verification/tasks.md)."
        )
    return 1


if __name__ == "__main__":
    sys.exit(main())
