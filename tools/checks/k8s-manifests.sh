#!/usr/bin/env bash
# Kubernetes manifest check: render every kustomize root offline, then validate the output.
# kubeconform: schema of each object (Kubernetes 1.36, CRDs from the pinned CRDs-catalog commit).
# kube-linter: security and reliability rules (default checks). Accepted exceptions are
# ignore-check.kube-linter.io annotations with a reason, on the object itself.
# Needs: kubectl (kustomize), kubeconform, kube-linter. Network: schema download.
# Usage: tools/checks/k8s-manifests.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
CRDS_CATALOG=d2e317b7e8745be8edec578f8fab731be1a4a345
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
mapfile -t roots < <(git ls-files '*kustomization.yaml' | grep -v -e '/base/' -e '^tools/checks/testdata/' | xargs -n1 dirname | sort)
[ "${#roots[@]}" -gt 0 ] || { echo "k8s-manifests: no kustomize roots" >&2; exit 2; }
for d in "${roots[@]}"; do
  kubectl kustomize "$d" > "$out/${d//\//_}.yaml"
done
echo "k8s-manifests: rendered ${#roots[@]} kustomize roots"
kubeconform -strict -summary -kubernetes-version 1.36.0 \
  -schema-location default \
  -schema-location "https://raw.githubusercontent.com/datreeio/CRDs-catalog/$CRDS_CATALOG/{{.Group}}/{{.ResourceKind}}_{{.ResourceAPIVersion}}.json" \
  "$out"/*.yaml
kube-linter lint "$out"
