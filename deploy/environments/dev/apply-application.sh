#!/usr/bin/env bash
# Apply the dev ArgoCD Applications (platform and services) to the ArgoCD cluster (k3s-apps).
# Dev runs in the same cluster as ArgoCD: destination https://kubernetes.default.svc.
# Required: KUBECONFIG (or KUBE_CONTEXT) for k3s-apps, REPO_URL.
# Optional: TARGET_REVISION (default main).
set -euo pipefail
cd "$(dirname "$0")"
: "${REPO_URL:?Set REPO_URL to the Git repository URL ArgoCD can read}"
# argocd-application.yaml: the platform. argocd-services.yaml: the services.
for f in argocd-application.yaml argocd-services.yaml; do
  sed -e "s#__REPO_URL__#${REPO_URL}#g" \
      -e "s#__TARGET_REVISION__#${TARGET_REVISION:-main}#g" \
      "$f" | kubectl ${KUBE_CONTEXT:+--context "$KUBE_CONTEXT"} apply -f -
done
