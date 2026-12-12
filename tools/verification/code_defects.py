#!/usr/bin/env python3
"""Seeded code defects of the conformance drivers (T026; spec SC-003; contracts/check-cli.md).

Each file code-mutants/<slice>/<name>.patch is one seeded defect in the real code of a slice.
For each one, this tool:
  1. makes a temporary git worktree of HEAD and copies the working tree of the slice into it
     (so uncommitted driver changes count), without `target/`;
  2. applies the patch (`git apply`). If it does not apply: the defect no longer applies (fail);
  3. updates the sqlx offline data (.sqlx/) of each changed query file, so the slice builds offline:
     the entry of the old query text gets a copy for the new text (same columns and parameters);
  4. builds the conformance test. If it does not build: the defect no longer applies (fail);
  5. runs `task conformance` of the slice. It must fail with a conformance failure (killed).

The patch header (lines before the diff that start with `#`) names `property`, `driver`, `test` (the
conformance test target that step 4 builds), and `defect`.

Usage:
  code_defects.py [run] [--only <slice>|<slice>/<name>]   run each defect (default)
  code_defects.py list [--only ...]                        print the defects
  --only <slice>: only the defects of that slice (PR part verify:ci-code-defects-<slice>, SC-004);
  --only <slice>/<name>: only that defect.

Environment: CONFORMANCE_TRACES (default: bounds of VERIFY_PROFILE, else 1000), QUINT_SEED.
Exit codes: 0 each defect killed, 1 a defect survived or no longer applies, 3 environment error or no defect found.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

TOOL_DIR = Path(__file__).resolve().parent
ROOT = TOOL_DIR.parent.parent
DEFECTS = TOOL_DIR / "code-mutants"
# The output of a driver that found a difference (each driver prints this on a failed step).
FAIL_MARK = ": FAIL seed="
# Files outside the slice that its tasks need in the worktree (copied from the working tree).
SHARED = ["tools/with-postgres.sh"]


@dataclass
class Defect:
    path: Path
    header: dict[str, str]

    @property
    def slice(self) -> str:
        return self.path.parent.name

    @property
    def name(self) -> str:
        return f"{self.slice}/{self.path.stem}"


def parse_header(path: Path) -> dict[str, str]:
    header = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.startswith("#"):
            break
        key, sep, value = line[1:].strip().partition(":")
        if sep and key.strip().isidentifier():
            header[key.strip()] = value.strip()
    return header


def defects(only: str | None = None) -> list[Defect]:
    """Each defect; `only`: a slice (each defect of it) or one defect (<slice>/<name>)."""
    found = [Defect(p, parse_header(p)) for p in sorted(DEFECTS.glob("*/*.patch"))]
    return [d for d in found if only in (None, d.slice, d.name)]


def traces() -> str:
    if os.environ.get("CONFORMANCE_TRACES"):
        return os.environ["CONFORMANCE_TRACES"]
    try:
        return str(json.loads(os.environ.get("VERIFY_BOUNDS", "{}"))["conformance_traces"])
    except (KeyError, ValueError):
        return "1000"


def changed_files(patch: Path) -> list[str]:
    out = subprocess.run(["git", "apply", "--numstat", str(patch)], cwd=ROOT, capture_output=True, text=True)
    return [line.split("\t", 2)[2] for line in out.stdout.splitlines() if line.count("\t") >= 2]


def update_sqlx(slice_dir: Path, before: dict[str, str]) -> None:
    """Give each changed query file an offline entry for its new text (sqlx hashes the text)."""
    sqlx = slice_dir / ".sqlx"
    if not sqlx.is_dir():
        return
    entries = {}
    for f in sqlx.glob("query-*.json"):
        data = json.loads(f.read_text(encoding="utf-8"))
        entries[data["query"]] = data
    for rel, old in before.items():
        if not rel.endswith(".sql") or old not in entries:
            continue
        new = (slice_dir / rel).read_text(encoding="utf-8")
        digest = hashlib.sha256(new.encode()).hexdigest()
        data = dict(entries[old], query=new, hash=digest)
        (sqlx / f"query-{digest}.json").write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")


def copy_slice(src: Path, dst: Path) -> None:
    """Copy the working tree of a slice without `target/` and `node_modules/`, with new mtimes (T095).

    The defects share one target directory. Cargo decides by mtime whether a crate is fresh: a copy with the old
    mtimes let it reuse the build of an earlier defect (its patched code and its CARGO_MANIFEST_DIR). New mtimes
    make Cargo rebuild the slice crate for each defect; the dependencies stay cached."""
    shutil.copytree(src, dst, ignore=shutil.ignore_patterns("target", "node_modules"), copy_function=shutil.copy)


def run(cmd: list[str], cwd: Path, env: dict, log) -> int:
    log.write(f"$ {' '.join(cmd)}\n")
    log.flush()
    return subprocess.run(cmd, cwd=cwd, env=env, stdout=log, stderr=subprocess.STDOUT).returncode


def check(defect: Defect, log_dir: Path) -> tuple[bool, str]:
    """Return (killed, reason)."""
    slice_rel = f"services/{defect.slice}"
    if not (ROOT / slice_rel / "Taskfile.yml").exists():
        return False, f"unknown slice {defect.slice}"
    files = changed_files(defect.path)
    if not files or any(not f.startswith(slice_rel + "/") for f in files):
        return False, "does not apply: the patch must change files of its slice only"
    tmp = Path(tempfile.mkdtemp(prefix="code-defect-"))
    wt = tmp / "wt"
    log_path = log_dir / f"code-defect-{defect.slice}-{defect.path.stem}.log"
    try:
        subprocess.run(["git", "worktree", "add", "--detach", "--quiet", str(wt), "HEAD"], cwd=ROOT,
                       check=True, capture_output=True)
        shutil.rmtree(wt / slice_rel)
        copy_slice(ROOT / slice_rel, wt / slice_rel)
        for f in SHARED:
            shutil.copy2(ROOT / f, wt / f)
        rel_files = [f.removeprefix(slice_rel + "/") for f in files]
        before = {f: (wt / slice_rel / f).read_text(encoding="utf-8") for f in rel_files if (wt / slice_rel / f).exists()}
        applied = subprocess.run(["git", "apply", str(defect.path)], cwd=wt, capture_output=True, text=True)
        if applied.returncode != 0:
            return False, f"does not apply: git apply: {applied.stderr.strip().splitlines()[-1:]}"
        update_sqlx(wt / slice_rel, before)
        env = dict(os.environ, CONFORMANCE_TRACES=traces(), SQLX_OFFLINE="true",
                   # Its own target directory: a shared one let the main build reuse the mutant build
                   # (measured 2026-12-11). The dependencies build once, then stay cached there.
                   CARGO_TARGET_DIR=str(ROOT / slice_rel / "target" / "code-defects"))
        with log_path.open("w", encoding="utf-8") as log:
            build = ["cargo", "test", "--no-run"] + (["--test", defect.header["test"]] if "test" in defect.header else [])
            if run(build, wt / slice_rel, env, log) != 0:
                return False, f"does not apply: the slice does not build ({log_path})"
            code = run(["task", "conformance"], wt / slice_rel, env, log)
        text = log_path.read_text(encoding="utf-8", errors="replace")
        if code == 0:
            return False, f"survived: the conformance test passed ({log_path})"
        if FAIL_MARK not in text:
            return False, f"the conformance test failed without a conformance failure ({log_path})"
        line = next(l for l in text.splitlines() if FAIL_MARK in l)
        return True, f"killed: {line.strip()}"
    finally:
        subprocess.run(["git", "worktree", "remove", "--force", str(wt)], cwd=ROOT, capture_output=True)
        shutil.rmtree(tmp, ignore_errors=True)


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description="Seeded code defects of the conformance drivers.")
    ap.add_argument("cmd", nargs="?", default="run", choices=["run", "list"])
    ap.add_argument("--only", help="a slice, e.g. credential-broker, or one defect, e.g. control-api/final-state-overwritten")
    ap.add_argument("--log-dir", type=Path, default=TOOL_DIR / "results")
    args = ap.parse_args(argv)
    found = defects(args.only)
    if args.cmd == "list":
        for d in found:
            print(f"{d.name} property={d.header.get('property', '?')} {d.header.get('defect', '')}")
        return 0
    if not found:
        print("code_defects: no seeded code defect found" + (f" for {args.only}" if args.only else ""))
        return 3
    for tool in ("git", "cargo", "task"):
        if shutil.which(tool) is None:
            print(f"code_defects: {tool} is not installed")
            return 3
    args.log_dir.mkdir(parents=True, exist_ok=True)
    rc = 0
    for d in found:
        killed, reason = check(d, args.log_dir)
        print(f"{d.name} {'killed' if killed else 'FAIL'} property={d.header.get('property', '?')} {reason}",
              flush=True)
        if not killed:
            rc = 1
    return rc


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
