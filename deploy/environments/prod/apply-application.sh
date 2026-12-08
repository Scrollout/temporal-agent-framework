#!/usr/bin/env bash
# Apply the prod ArgoCD Application to the ArgoCD cluster (k3s-apps).
# Required: KUBECONFIG (or KUBE_CONTEXT) for k3s-apps, REPO_URL.
# Optional: TARGET_REVISION (default main).
set -euo pipefail
cd "$(dirname "$0")"
: "${REPO_URL:?Set REPO_URL to the Git repository URL ArgoCD can read}"
sed -e "s#__REPO_URL__#${REPO_URL}#g" \
    -e "s#__TARGET_REVISION__#${TARGET_REVISION:-main}#g" \
    -e "s#__DEST_CLUSTER_NAME__#${DEST_CLUSTER_NAME:-k3s-ci}#g" \
    argocd-application.yaml | kubectl ${KUBE_CONTEXT:+--context "$KUBE_CONTEXT"} apply -f -
