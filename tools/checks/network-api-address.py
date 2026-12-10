#!/usr/bin/env python3
"""Fail if an environment network overlay does not set the API server address (T189).

Usage: tools/checks/network-api-address.py [network-dir ...]
  No args: the dev, test and prod network overlays (deploy/environments/<env>/network).

Each directory is rendered offline with `kubectl kustomize`. No cluster is used.
The overlays patch the egress rule of NetworkPolicy agents/agent-runtime by list index.
A new rule in the base shifts that index: the render then fails, or patches the wrong rule.
Rule: the render succeeds, and the agent-runtime egress rule on TCP 6443 has one ipBlock
whose CIDR is not the base placeholder 192.0.2.10/32.
Exit codes: 0 pass, 1 rule broken, 2 usage or render error.
"""
import os
import subprocess
import sys

import yaml

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
PLACEHOLDER = "192.0.2.10/32"
DEFAULT_DIRS = ["deploy/environments/dev/network", "deploy/environments/test/network",
                "deploy/environments/prod/network"]


def api_cidrs(docs):
    """CIDRs of the agent-runtime egress rules on TCP 6443."""
    cidrs = []
    for d in docs:
        meta = d.get("metadata") or {}
        if d.get("kind") != "NetworkPolicy" or meta.get("name") != "agent-runtime":
            continue
        for rule in (d.get("spec") or {}).get("egress") or []:
            if not any(p.get("port") == 6443 for p in rule.get("ports") or []):
                continue
            cidrs += [t["ipBlock"]["cidr"] for t in rule.get("to") or [] if "ipBlock" in t]
    return cidrs


def check(path):
    try:
        out = subprocess.run(["kubectl", "kustomize", path], check=True,
                             capture_output=True, text=True).stdout
    except subprocess.CalledProcessError as err:
        print(f"{path}: kubectl kustomize failed:\n{err.stderr}", file=sys.stderr)
        return 2
    cidrs = api_cidrs(d for d in yaml.safe_load_all(out) if d)
    if len(cidrs) != 1 or cidrs[0] == PLACEHOLDER:
        print(f"{path}: agent-runtime egress to the API server (6443) must have one address, "
              f"not the placeholder {PLACEHOLDER}; found {cidrs}", file=sys.stderr)
        return 1
    print(f"{path}: API server address {cidrs[0]}")
    return 0


def main(args):
    dirs = args or [os.path.join(ROOT, d) for d in DEFAULT_DIRS]
    return max(check(d) for d in dirs)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
