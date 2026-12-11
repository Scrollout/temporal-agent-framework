#!/usr/bin/env python3
"""Print one Markdown table row with the coverage totals of a component, for the CI job summary.

Usage:
  cargo llvm-cov report --json --summary-only | coverage-summary.py llvm <component>
  coverage-summary.py vitest <component> < coverage/coverage-summary.json
"""
import json
import sys


def main() -> int:
    if len(sys.argv) != 3 or sys.argv[1] not in ("llvm", "vitest"):
        print(__doc__, file=sys.stderr)
        return 2
    kind, component = sys.argv[1], sys.argv[2]
    data = json.load(sys.stdin)
    if kind == "llvm":
        totals = data["data"][0]["totals"]
        lines, functions = totals["lines"]["percent"], totals["functions"]["percent"]
    else:
        totals = data["total"]
        lines, functions = totals["lines"]["pct"], totals["functions"]["pct"]
    print("| Component | Lines | Functions |")
    print("| --- | ---: | ---: |")
    print(f"| `{component}` | {lines:.1f}% | {functions:.1f}% |")
    return 0


if __name__ == "__main__":
    sys.exit(main())
