#!/usr/bin/env bash
# Offline check: Helm chart versions in the ArgoCD Applications equal the dev pins (Temporal, OpenTelemetry Collector),
# and the collector image in the values file is pinned by tag and digest.
set -euo pipefail
cd "$(dirname "$0")/.."
# shellcheck disable=SC1091
. dev/versions.env
rc=0
for e in dev test prod; do
  v=$(awk '/chart: temporal/{f=1;next} f&&/targetRevision:/{print $2;exit}' "$e/argocd-application.yaml")
  if [ "$v" = "$TEMPORAL_CHART_VERSION" ]; then echo "$e: temporal chart $v ok"
  else echo "$e: temporal chart $v != $TEMPORAL_CHART_VERSION"; rc=1; fi
  v=$(awk '/chart: opentelemetry-collector/{f=1;next} f&&/targetRevision:/{print $2;exit}' "$e/argocd-application.yaml")
  if [ "$v" = "$OTEL_COLLECTOR_CHART_VERSION" ]; then echo "$e: otel-collector chart $v ok"
  else echo "$e: otel-collector chart '$v' != $OTEL_COLLECTOR_CHART_VERSION"; rc=1; fi
done
if grep -Eq '^  tag: "[0-9]+\.[0-9]+\.[0-9]+"' base/otel-collector-values.yaml \
  && grep -Eq '^  digest: sha256:[0-9a-f]{64}' base/otel-collector-values.yaml; then echo "otel-collector image: tag and digest ok"
else echo "otel-collector image: tag or digest missing in base/otel-collector-values.yaml"; rc=1; fi
exit $rc
