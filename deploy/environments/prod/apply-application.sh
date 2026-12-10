#!/usr/bin/env bash
# Apply the prod ArgoCD Applications (platform and services) to the ArgoCD cluster (k3s-apps).
# Required: KUBECONFIG (or KUBE_CONTEXT) for k3s-apps, REPO_URL.
# Optional: TARGET_REVISION (default main).
# Before the first apply of argocd-services.yaml: run `tools/promote.sh prod`, commit, and push (README.md).
set -euo pipefail
cd "$(dirname "$0")"
: "${REPO_URL:?Set REPO_URL to the Git repository URL ArgoCD can read}"
# argocd-application.yaml: the platform. argocd-services.yaml: the services (T179).
for f in argocd-application.yaml argocd-services.yaml; do
  sed -e "s#__REPO_URL__#${REPO_URL}#g" \
      -e "s#__TARGET_REVISION__#${TARGET_REVISION:-main}#g" \
      "$f" | kubectl ${KUBE_CONTEXT:+--context "$KUBE_CONTEXT"} apply -f -
done
