#!/usr/bin/env bash
# Offline check: the Helm chart version in the ArgoCD Applications equals the dev pin.
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck disable=SC1091
. dev/versions.env
rc=0
for e in test prod; do
  v=$(awk '/chart: temporal/{f=1;next} f&&/targetRevision:/{print $2;exit}' "$e/argocd-application.yaml")
  [ "$v" = "$TEMPORAL_CHART_VERSION" ] && echo "$e: chart $v ok" || { echo "$e: chart $v != $TEMPORAL_CHART_VERSION"; rc=1; }
done
exit $rc
