#!/usr/bin/env bash
# CI change detection (T201): print `code=false` only if every file changed between <base> and <head>
# is an image pin of an overlay (tools/promote.sh writes these). Else print `code=true`.
# code=false skips the build, test and image jobs of ci.yml. The cheap checks (config-rollout,
# network-api-address, contracts) always run.
# <base-run-conclusion>: conclusion of the ci.yml push run of <base>. If given and not `success`: code=true.
# Reason: a cancelled or failed base run left no image-digests artifact for the code at <head>.
# Omit it for pull requests: they build no images.
# A missing, zero or unknown <base> (new branch, force push), and an empty diff, give code=true.
# Usage: tools/checks/ci-changes.sh <base> <head> [<base-run-conclusion>]
set -euo pipefail
[ "$#" -ge 2 ] || { echo "usage: $0 <base> <head> [<base-run-conclusion>]" >&2; exit 2; }
base="$1" head="$2"

code() { echo "code=$1"; exit 0; }

if [ "$#" -ge 3 ] && [ "$3" != success ]; then code true; fi
if [ -z "$base" ] || [[ "$base" =~ ^0+$ ]]; then code true; fi
git cat-file -e "$base^{commit}" 2>/dev/null || code true
git cat-file -e "$head^{commit}" 2>/dev/null || { echo "unknown head commit: $head" >&2; exit 2; }

# Three dots: the changes on <head> since the merge base (a pull request; a force push gives more files).
files="$(git diff --name-only "$base...$head")"
[ -n "$files" ] || code true
while IFS= read -r f; do
  [[ "$f" =~ ^(services/[^/]+/deploy/overlays/|apps/ui/deploy/overlays/|deploy/environments/[^/]+/agents/) ]] || code true
done <<<"$files"
code false
