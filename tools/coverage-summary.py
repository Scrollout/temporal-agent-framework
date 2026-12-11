#!/usr/bin/env python3
"""Coverage totals of one component: a Markdown table for the CI job summary, and a ratchet.

Usage:
  cargo llvm-cov report --json --summary-only | coverage-summary.py llvm <component> [options]
  coverage-summary.py vitest <component> [options] < coverage/coverage-summary.json

Options:
  --baseline FILE  Compare with the recorded values in FILE (tools/coverage-baseline.json).
                   Exit 1 if lines or branches dropped more than TOLERANCE points below them.
  --update         Write the current values into FILE instead (run on main, then commit).

Branches: vitest branch coverage; for Rust, LLVM region coverage (true branch coverage needs nightly).
"""
import json
import sys

TOLERANCE = 1.0
METRICS = ("lines", "branches")


def totals(kind: str, data: dict) -> dict:
    if kind == "llvm":
        t = data["data"][0]["totals"]
        return {
            "lines": t["lines"]["percent"],
            "branches": t["regions"]["percent"],
            "functions": t["functions"]["percent"],
        }
    t = data["total"]
    return {
        "lines": t["lines"]["pct"],
        "branches": t["branches"]["pct"],
        "functions": t["functions"]["pct"],
    }


def main(argv: list) -> int:
    if len(argv) < 3 or argv[1] not in ("llvm", "vitest"):
        print(__doc__, file=sys.stderr)
        return 2
    kind, component, rest = argv[1], argv[2], argv[3:]
    baseline_file = None
    update = "--update" in rest
    if "--baseline" in rest:
        baseline_file = rest[rest.index("--baseline") + 1]
    now = {k: round(v, 1) for k, v in totals(kind, json.load(sys.stdin)).items()}

    recorded = {}
    if baseline_file is not None:
        with open(baseline_file) as f:
            recorded = json.load(f)
    if update:
        if baseline_file is None:
            print("--update needs --baseline", file=sys.stderr)
            return 2
        recorded[component] = {m: now[m] for m in METRICS}
        with open(baseline_file, "w") as f:
            json.dump(dict(sorted(recorded.items())), f, indent=2)
            f.write("\n")
        print(f"{baseline_file}: {component} = {recorded[component]}", file=sys.stderr)
        return 0

    base = recorded.get(component)
    drops = []
    print("| Component | Lines | Branches | Functions | Recorded (lines / branches) |")
    print("| --- | ---: | ---: | ---: | ---: |")
    rec = "—" if base is None else f"{base['lines']:.1f}% / {base['branches']:.1f}%"
    print(f"| `{component}` | {now['lines']:.1f}% | {now['branches']:.1f}% | {now['functions']:.1f}% | {rec} |")
    if base is not None:
        for m in METRICS:
            if now[m] < base[m] - TOLERANCE:
                drops.append(f"{m} {now[m]:.1f}% < recorded {base[m]:.1f}% - {TOLERANCE}")
            elif now[m] >= base[m] + TOLERANCE:
                print(f"\n{m} is {now[m] - base[m]:.1f} points above the record: update it (--update) and commit.")
    elif baseline_file is not None:
        drops.append(f"no recorded values for {component} in {baseline_file}")
    for d in drops:
        print(f"\n**Coverage dropped:** {d}")
        print(f"coverage dropped: {component}: {d}", file=sys.stderr)
    return 1 if drops else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
