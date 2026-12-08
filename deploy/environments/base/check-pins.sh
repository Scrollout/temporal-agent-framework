#!/usr/bin/env bash
# Offline check: the Helm chart version in the ArgoCD Applications equals the dev pin.
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck disable=SC1091
. dev/versions.env
rc=0
for e in test prod; do
  v=$(awk '/chart: temporal/{f=1;next} f&&/targetRevision:/{print $2;exit}' "$e/argocd-application.yaml")
  if [ "$v" = "$TEMPORAL_CHART_VERSION" ]; then echo "$e: chart $v ok"
  else echo "$e: chart $v != $TEMPORAL_CHART_VERSION"; rc=1; fi
done
exit $rc
