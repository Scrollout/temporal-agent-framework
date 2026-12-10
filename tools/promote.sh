#!/usr/bin/env bash
# Promote the images of one CI run to an environment: write the CI digests into its overlays.
# The digests come from the `image-digests` artifact of the CI run (.github/workflows/ci.yml).
# The same digests later go to prod (SC-007). Commit the changed files: the commit is the record.
#
# Usage: tools/promote.sh <environment> <ci-run-id>     e.g. tools/promote.sh test 1234567890
# Environments: dev, test. Promote dev and test from the same CI run: both then name the same digests.
# Needs: gh (authenticated, read access to the repository), jq, python3.
set -euo pipefail

env="${1:?Usage: $0 <environment> <ci-run-id>}"
run_id="${2:?Usage: $0 <environment> <ci-run-id>}"
case "$env" in dev|test) ;; *) echo "Only 'dev' and 'test' are set up for promotion." >&2; exit 2 ;; esac
for tool in gh jq python3; do command -v "$tool" >/dev/null || { echo "Missing tool: $tool" >&2; exit 2; }; done

repo="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

gh run download "$run_id" --repo "$(gh repo view --json nameWithOwner -q .nameWithOwner)" \
  -n image-digests -D "$tmp"
jq -e 'keys | length > 0' "$tmp/image-digests.json" >/dev/null

python3 - "$repo" "$env" "$tmp/image-digests.json" <<'PY'
import json, re, sys
from pathlib import Path

repo, env, digests = Path(sys.argv[1]), sys.argv[2], json.loads(Path(sys.argv[3]).read_text())
# image name -> overlay file of the environment
files = {
    "control-api": f"services/control-api/deploy/overlays/{env}/kustomization.yaml",
    "agent-runtime": f"services/agent-runtime/deploy/overlays/{env}/kustomization.yaml",
    "credential-broker": f"services/credential-broker/deploy/overlays/{env}/kustomization.yaml",
    "ui": f"apps/ui/deploy/overlays/{env}/kustomization.yaml",
    "mock-model": f"deploy/environments/{env}/agents/kustomization.yaml",
}
missing = [n for n in [*files, "agent-runner"] if n not in digests]
if missing:
    sys.exit(f"The CI run has no digest for: {', '.join(missing)}")

for name, rel in files.items():
    path = repo / rel
    text = path.read_text()
    repo_ref, digest = digests[name].split("@")
    # mock-model: the shared base renames the image to its placeholder, so the overlay matches that name.
    match = "registry.invalid/mock-model" if name == "mock-model" else name
    block = re.compile(
        rf"(- name: {re.escape(match)}\n\s+newName: )\S+([^\n]*\n\s+digest: )sha256:[0-9a-f]{{64}}[^\n]*"
    )
    text, n = block.subn(lambda m: f"{m.group(1)}{repo_ref}{m.group(2)}{digest}", text)
    if n != 1:
        sys.exit(f"{rel}: no single image block for {name}")
    text = re.sub(r"(newName: \S+)\s+# PLACEHOLDER[^\n]*", r"\1", text)
    if name == "agent-runtime":
        text, n = re.subn(r"(AGENT_RUNTIME_SANDBOX_IMAGE=)\S+", rf"\g<1>{digests['agent-runner']}", text)
        if n != 1:
            sys.exit(f"{rel}: no AGENT_RUNTIME_SANDBOX_IMAGE line")
    path.write_text(text)
    print(f"{rel}: {digests[name]}")
print(f"agent-runner (AGENT_RUNTIME_SANDBOX_IMAGE): {digests['agent-runner']}")
PY
