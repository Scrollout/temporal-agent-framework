#!/usr/bin/env bash
# CI change detection. Prints two lines for $GITHUB_OUTPUT: `code=<true|false>` and `verify=<true|false>`.
#
# code (T201): `code=false` only if every change between <base> and <head> is an image pin in an overlay
# (tools/promote.sh writes these): path and changed lines. Else `code=true`.
# code=false skips the build, test and image jobs of ci.yml. The cheap checks (config-rollout,
# network-api-address, contracts) always run.
#
# verify (spec 002, T013, FR-011): `verify=true` if a change touches a model, a seeded defect, a conformance
# test, the verification tool, its pins, or a code file that the coverage list names:
#   tools/verification/**, services/*/verification/**, services/*/tests/conformance/**,
#   .github/workflows/ci.yml (the tool pins), and each `code` path of tools/verification/properties.yaml at <head>
#   (a file, or a directory and everything below it).
#   T093: the inputs of the conformance drivers and the slice check tasks: each file that a driver
#   (services/*/tests/conformance/*.rs at <head>) reads with include_str! or #[path], e.g. test SQL;
#   services/* and libs/*: Taskfile.yml (conformance, kani, exhaustive tasks), Cargo.toml, Cargo.lock;
#   tools/with-postgres.sh (the database of the conformance tests).
# verify=true runs the formal checks of the CI job `verify`. Else that job passes without them.
#
# <base-run-conclusion>: conclusion of the ci.yml push run of <base>. If given and not `success`: code=true
# and verify=true. Reason: a cancelled or failed base run left no image-digests artifact for the code at
# <head>, and it may not have run its checks.
# Omit it for pull requests: they build no images.
# A missing, zero or unknown <base> (new branch, force push), and an empty diff, give code=true and verify=true.
# Usage: tools/checks/ci-changes.sh <base> <head> [<base-run-conclusion>]
set -euo pipefail
[ "$#" -ge 2 ] || { echo "usage: $0 <base> <head> [<base-run-conclusion>]" >&2; exit 2; }
base="$1" head="$2"

out() { echo "code=$1"; echo "verify=$2"; exit 0; }

if [ "$#" -ge 3 ] && [ "$3" != success ]; then out true true; fi
if [ -z "$base" ] || [[ "$base" =~ ^0+$ ]]; then out true true; fi
git cat-file -e "$base^{commit}" 2>/dev/null || out true true
git cat-file -e "$head^{commit}" 2>/dev/null || { echo "unknown head commit: $head" >&2; exit 2; }

# Three dots: the changes on <head> since the merge base (a pull request; a force push gives more files).
files="$(git diff --name-only "$base...$head")"
[ -n "$files" ] || out true true

# verify: the fixed paths, then the `code` paths of the coverage list at <head>.
# properties.yaml keeps each code path on its own `- <path>` line under `code:` (see its header).
code_paths="$(git show "$head:tools/verification/properties.yaml" 2>/dev/null | awk '
  /^[[:space:]]*code:[[:space:]]*$/ { in_code = 1; next }
  in_code && /^[[:space:]]*- / { sub(/^[[:space:]]*- [[:space:]]*/, ""); sub(/[[:space:]]+#.*$/, ""); gsub(/["'\'']/, ""); print; next }
  in_code && /^[[:space:]]*$/ { next }
  { in_code = 0 }
')" || code_paths=""
# The files that each conformance driver includes (include_str!("<rel>"), #[path = "<rel>"]), relative to the
# driver, as paths from the repository root. A path that leaves the repository is ignored.
driver_inputs="$(git ls-tree -r --name-only "$head" -- services 2>/dev/null \
  | grep -E '^services/[^/]+/tests/conformance/[^/]+\.rs$' | while IFS= read -r d; do
    git show "$head:$d" | tr '\n' ' ' \
      | { grep -oE 'include_str!\([[:space:]]*"[^"]+"|#\[path[[:space:]]*=[[:space:]]*"[^"]+"' || true; } \
      | sed -E 's/.*"([^"]+)"$/\1/' | while IFS= read -r rel; do
        p="$(realpath -m -s "/$(dirname "$d")/$rel")"
        echo "${p#/}"
      done
  done)" || driver_inputs=""
code_paths="$code_paths"$'\n'"$driver_inputs"
verify=false
while IFS= read -r f; do
  if [[ "$f" =~ ^(tools/verification/|services/[^/]+/verification/|services/[^/]+/tests/conformance/|\.github/workflows/ci\.yml$|tools/with-postgres\.sh$|(services|libs)/[^/]+/(Taskfile\.yml|Cargo\.toml|Cargo\.lock)$) ]]; then
    verify=true; break
  fi
  while IFS= read -r p; do
    [ -n "$p" ] || continue
    p="${p%/}"
    if [ "$f" = "$p" ] || [[ "$f" == "$p"/* ]]; then verify=true; break 2; fi
  done <<<"$code_paths"
done <<<"$files"

while IFS= read -r f; do
  [[ "$f" =~ ^(services/[^/]+/deploy/overlays/|apps/ui/deploy/overlays/|deploy/environments/[^/]+/agents/) ]] || out true "$verify"
done <<<"$files"
# Each changed line must be an image pin as tools/promote.sh writes it: `digest: sha256:<hex>`,
# `newName: <image>`, or `AGENT_RUNTIME_SANDBOX_IMAGE=<image>@sha256:<hex>`. Any other overlay change
# (e.g. a configuration value) runs the component tests, which check every overlay.
pin='^[+-][[:space:]]*(digest:[[:space:]]+sha256:[0-9a-f]{64}|newName:[[:space:]]+[^[:space:]]+|-[[:space:]]+AGENT_RUNTIME_SANDBOX_IMAGE=[^[:space:]]+@sha256:[0-9a-f]{64})[[:space:]]*(#.*)?$'
while IFS= read -r line; do
  [[ "$line" =~ ^(\+\+\+|---)[[:space:]] ]] && continue
  [[ "$line" =~ ^[+-] ]] || continue
  [[ "$line" =~ $pin ]] || out true "$verify"
done < <(git diff -U0 --no-color "$base...$head")
out false "$verify"
