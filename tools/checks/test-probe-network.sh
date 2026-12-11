#!/usr/bin/env bash
# Test the probe network check (spec 002, FR-022; T047), then run it on the repository.
# 1. Copies the network and service overlays into a temporary tree with stub route sources.
#    The unchanged copy must pass. Each seeded defect must fail with exit 1:
#    a sandbox peer, an ipBlock peer, or an "all sources" rule on the internal port; a sandbox
#    egress rule to the internal port; a NodePort edge to it; a missing route.
# 2. Runs tools/checks/probe-network.py on the repository: dev, test and prod must pass.
# Offline: kubectl kustomize only, no cluster.
# Usage: tools/checks/test-probe-network.sh
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
check="$here/probe-network.py"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# A fresh copy of the overlays, with stub sources that register both routes.
fresh() {
  local t="$work/tree"
  rm -rf "$t"
  mkdir -p "$t/deploy" "$t/tools/e2e/mock-model" "$t/services"
  cp -r "$root/deploy/environments" "$t/deploy/"
  cp -r "$root/tools/e2e/mock-model/deploy" "$t/tools/e2e/mock-model/"
  for svc in control-api credential-broker; do
    mkdir -p "$t/services/$svc/internal"
    cp -r "$root/services/$svc/deploy" "$t/services/$svc/"
    printf '%s\n' '.route("/internal/v1/invariants", get(invariants))' \
      '.route("/internal/v1/health", get(health))' > "$t/services/$svc/internal/invariants.rs"
  done
  echo "$t"
}

policies="deploy/environments/base/network/network-policies.yaml"

# Edits one YAML document stream with a Python expression on the list `docs`.
edit_yaml() {
  python3 - "$1" "$2" <<'EOF'
import sys
import yaml
path, code = sys.argv[1], sys.argv[2]
with open(path) as f:
    docs = [d for d in yaml.safe_load_all(f) if d]
def policy(ns, name):
    return next(d for d in docs if d.get("kind") == "NetworkPolicy"
                and d["metadata"] == {**d["metadata"], "namespace": ns, "name": name})
exec(code)
with open(path, "w") as f:
    yaml.safe_dump_all(docs, f, sort_keys=False)
EOF
}

fail=0
expect() {
  local want="$1" what="$2" tree="$3" rc=0
  "$check" --root "$tree" >"$work/out" 2>&1 || rc=$?
  if [ "$rc" -ne "$want" ]; then
    echo "FAIL: $what: expected exit $want, got $rc"; cat "$work/out"; fail=1
  fi
}

t="$(fresh)"; expect 0 "unchanged copy" "$t"

t="$(fresh)"; edit_yaml "$t/$policies" '
policy("agents", "control-api")["spec"]["ingress"][0]["from"].append(
    {"namespaceSelector": {"matchLabels": {"kubernetes.io/metadata.name": "agents-sandbox"}}})'
expect 1 "sandbox peer on the control-api internal port" "$t"

t="$(fresh)"; edit_yaml "$t/$policies" '
policy("agents", "credential-broker")["spec"]["ingress"][0]["from"].append(
    {"ipBlock": {"cidr": "10.0.0.0/8"}})'
expect 1 "ipBlock peer on the broker internal port" "$t"

t="$(fresh)"; edit_yaml "$t/$policies" '
policy("agents", "credential-broker")["spec"]["ingress"][1]["ports"].append(
    {"protocol": "TCP", "port": 8081})'
expect 1 "sandbox ingress rule widened to the broker internal port" "$t"

t="$(fresh)"; edit_yaml "$t/$policies" '
policy("agents", "control-api")["spec"]["ingress"].append({"ports": [{"protocol": "TCP", "port": 8081}]})'
expect 1 "control-api internal port open to all sources" "$t"

t="$(fresh)"; edit_yaml "$t/$policies" '
policy("agents-sandbox", "sandbox-egress")["spec"]["egress"][0]["ports"].append(
    {"protocol": "TCP", "port": 8081})'
expect 1 "sandbox egress to the broker internal port" "$t"

t="$(fresh)"; edit_yaml "$t/$policies" '
docs[:] = [d for d in docs if not (d.get("kind") == "NetworkPolicy"
           and d["metadata"] == {"name": "default-deny", "namespace": "agents-sandbox"})]'
expect 1 "no default-deny in the sandbox namespace" "$t"

t="$(fresh)"; edit_yaml "$t/deploy/environments/dev/network/edge.yaml" '
next(d for d in docs if d["metadata"]["name"] == "control-api-edge")["spec"]["ports"].append(
    {"name": "ingest", "port": 8081, "targetPort": 8081, "nodePort": 30882})'
expect 1 "NodePort edge to the control-api internal port" "$t"

t="$(fresh)"; printf '%s\n' '.route("/internal/v1/health", get(health))' \
  > "$t/services/credential-broker/internal/invariants.rs"
expect 1 "missing invariants route" "$t"

if [ "$fail" -ne 0 ]; then
  exit 1
fi
echo "test-probe-network: seeded defects ok"
"$check"
