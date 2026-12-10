#!/usr/bin/env python3
"""Fail if a config-only change would not roll a pod (T171).

Usage: tools/checks/config-rollout.py [kustomization-dir ...]
  No args: every overlay in services/*/deploy/overlays/* and apps/*/deploy/overlays/*.

Each directory is rendered offline with `kubectl kustomize`. No cluster is used.
Rule: each ConfigMap that a pod template uses MUST be in the rendered output, and its
name MUST end with the kustomize content hash (e.g. control-api-config-m72225h862).
A changed value then gives a new name, the pod template changes, and the pods roll.
Pod templates: Deployment, StatefulSet, DaemonSet, Job, CronJob.
Uses: envFrom configMapRef, env valueFrom configMapKeyRef, configMap volumes, projected volumes.
Exit codes: 0 pass, 1 rule broken, 2 usage or render error.
"""
import glob
import os
import re
import subprocess
import sys

import yaml

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
# kustomize encodes the hash with these characters, length 10 (api/hasher).
HASHED = re.compile(r"-[2456789bcdfghkmt]{10}$")


def pod_spec(obj):
    kind = obj.get("kind")
    spec = obj.get("spec") or {}
    if kind in ("Deployment", "StatefulSet", "DaemonSet", "Job"):
        return (spec.get("template") or {}).get("spec")
    if kind == "CronJob":
        job = (spec.get("jobTemplate") or {}).get("spec") or {}
        return (job.get("template") or {}).get("spec")
    return None


def configmap_refs(spec):
    refs = set()
    containers = (spec.get("containers") or []) + (spec.get("initContainers") or [])
    for c in containers:
        for e in c.get("envFrom") or []:
            ref = e.get("configMapRef")
            if ref:
                refs.add(ref["name"])
        for e in c.get("env") or []:
            ref = (e.get("valueFrom") or {}).get("configMapKeyRef")
            if ref:
                refs.add(ref["name"])
    for v in spec.get("volumes") or []:
        if v.get("configMap"):
            refs.add(v["configMap"]["name"])
        for s in (v.get("projected") or {}).get("sources") or []:
            if s.get("configMap"):
                refs.add(s["configMap"]["name"])
    return refs


def check(path):
    try:
        out = subprocess.run(["kubectl", "kustomize", path], check=True,
                             capture_output=True, text=True).stdout
    except subprocess.CalledProcessError as err:
        print(f"{path}: kubectl kustomize failed:\n{err.stderr}", file=sys.stderr)
        return 2
    objs = [o for o in yaml.safe_load_all(out) if o]
    configmaps = {(o["metadata"].get("namespace"), o["metadata"]["name"])
                  for o in objs if o.get("kind") == "ConfigMap"}
    fail = 0
    used = 0
    for o in objs:
        spec = pod_spec(o)
        if not spec:
            continue
        ns = o["metadata"].get("namespace")
        name = f'{o["kind"]}/{o["metadata"]["name"]}'
        for ref in sorted(configmap_refs(spec)):
            used += 1
            if (ns, ref) not in configmaps:
                print(f"FAIL {path}: {name} uses ConfigMap {ref}, which this overlay does not render")
                fail = 1
            elif not HASHED.search(ref):
                print(f"FAIL {path}: {name} uses ConfigMap {ref} without a content hash "
                      "(remove disableNameSuffixHash)")
                fail = 1
            else:
                print(f"ok   {path}: {name} -> {ref}")
    if used == 0:
        print(f"ok   {path}: no pod template uses a ConfigMap")
    return fail


def main(argv):
    if argv:
        dirs = argv
    else:
        os.chdir(ROOT)
        dirs = sorted(glob.glob("services/*/deploy/overlays/*") + glob.glob("apps/*/deploy/overlays/*"))
    if not dirs:
        print("config-rollout: no overlays found", file=sys.stderr)
        return 2
    return max(check(d) for d in dirs)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
