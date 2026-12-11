#!/usr/bin/env python3
"""Fail if a sandbox or an edge can reach the probe endpoints (spec 002, FR-022; T047).

Usage: tools/checks/probe-network.py [--root DIR] [env ...]
  No env: dev, test and prod. --root: a tree with the repository layout (tests use a copy).

control-api and credential-broker serve GET /internal/v1/invariants and GET /internal/v1/health
on their internal listener (contracts/invariant-probe.md). Callers: the `agents` namespace, and
an operator through `kubectl port-forward` (it bypasses NetworkPolicy).

Each environment is rendered offline with `kubectl kustomize`: the network overlay
(deploy/environments/<env>/network) and the service overlays (services/<svc>/deploy/overlays/<env>).
No cluster is used. Rules per service, with the internal port read from the rendered ConfigMap:
  1. The service source registers both routes (internal/invariants.rs or internal/health.rs).
  2. Namespaces agents and agents-sandbox have a default-deny policy (Ingress and Egress).
  3. Each ingress rule of a policy that selects the service pods and admits the internal port
     names peers only in namespace agents: no ipBlock, no other namespace, no "from all".
  4. No egress rule of a policy in agents-sandbox admits the internal port to the service pods.
  5. No NodePort or LoadBalancer Service and no Traefik IngressRoute targets the internal port.
Exit codes: 0 pass, 1 rule broken, 2 usage or render error.
"""
import argparse
import os
import re
import subprocess
import sys

import yaml

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
ENVS = ["dev", "test", "prod"]
AGENTS = "agents"
SANDBOX = "agents-sandbox"
NS_LABEL = "kubernetes.io/metadata.name"
NAME_LABEL = "app.kubernetes.io/name"
ROUTES = ["/internal/v1/invariants", "/internal/v1/health"]
# Service -> (ConfigMap, key of the internal listener address).
SERVICES = {
    "control-api": ("control-api-config", "CONTROL_API_INGEST_LISTEN_ADDR"),
    "credential-broker": ("credential-broker-config", "BROKER_TOKEN_API_LISTEN_ADDR"),
}


class RenderError(Exception):
    pass


def render(path):
    try:
        out = subprocess.run(["kubectl", "kustomize", path], check=True,
                             capture_output=True, text=True).stdout
    except (OSError, subprocess.CalledProcessError) as err:
        raise RenderError(f"{path}: kubectl kustomize failed: {getattr(err, 'stderr', err)}")
    return [d for d in yaml.safe_load_all(out) if d]


def selects(selector, labels):
    """True if a label selector matches `labels`. An empty selector matches everything."""
    if selector is None:
        return False
    for k, v in (selector.get("matchLabels") or {}).items():
        if labels.get(k) != v:
            return False
    for e in selector.get("matchExpressions") or []:
        key, op, values = e["key"], e["operator"], e.get("values") or []
        if op == "In" and labels.get(key) not in values:
            return False
        if op == "NotIn" and labels.get(key) in values:
            return False
        if op == "Exists" and key not in labels:
            return False
        if op == "DoesNotExist" and key in labels:
            return False
    return True


def only_namespace(selector, ns):
    """True if a namespace selector can match namespace `ns` only."""
    labels = selector.get("matchLabels") or {}
    if labels.get(NS_LABEL) == ns:
        return True
    for e in selector.get("matchExpressions") or []:
        if e.get("key") == NS_LABEL and e.get("operator") == "In" and e.get("values") == [ns]:
            return True
    return False


def admits_port(rule, port, names):
    ports = rule.get("ports")
    if not ports:
        return True
    for p in ports:
        if p.get("protocol", "TCP") != "TCP":
            continue
        value = p.get("port")
        if value is None or value == port or value in names:
            return True
        end = p.get("endPort")
        if isinstance(value, int) and end and value <= port <= end:
            return True
    return False


def pod_template_ports(objs, service):
    """containerPort names of the service pods that map to a port number."""
    names = {}
    for o in objs:
        if o.get("kind") != "Deployment" or o["metadata"]["name"] != service:
            continue
        for c in o["spec"]["template"]["spec"].get("containers") or []:
            for p in c.get("ports") or []:
                if "name" in p:
                    names[p["name"]] = p["containerPort"]
    return names


def internal_port(objs, service):
    configmap, key = SERVICES[service]
    for o in objs:
        if o.get("kind") == "ConfigMap" and o["metadata"]["name"].startswith(configmap + "-"):
            value = (o.get("data") or {}).get(key)
            if value:
                return int(value.rsplit(":", 1)[1])
    raise RenderError(f"{service}: no {key} in ConfigMap {configmap}")


def check_routes(root, service):
    errors = []
    sources = ""
    for name in ("invariants.rs", "health.rs"):
        path = os.path.join(root, "services", service, "internal", name)
        if os.path.exists(path):
            with open(path, encoding="utf-8") as f:
                sources += f.read()
    for route in ROUTES:
        if not re.search(r'\.route\(\s*"' + re.escape(route) + '"', sources):
            errors.append(f"{service}: route {route} is not registered in internal/invariants.rs "
                          f"or internal/health.rs")
    return errors


def check_default_deny(policies):
    errors = []
    for ns in (AGENTS, SANDBOX):
        ok = any(p["metadata"].get("namespace") == ns
                 and (p["spec"].get("podSelector") or {}) == {}
                 and set(p["spec"].get("policyTypes") or []) >= {"Ingress", "Egress"}
                 and not p["spec"].get("ingress") and not p["spec"].get("egress")
                 for p in policies)
        if not ok:
            errors.append(f"namespace {ns}: no default-deny policy for Ingress and Egress")
    return errors


def check_ingress(policies, service, port, names):
    errors = []
    labels = {NAME_LABEL: service}
    for p in policies:
        ns = p["metadata"].get("namespace")
        spec = p["spec"]
        if "Ingress" not in (spec.get("policyTypes") or ["Ingress"]):
            continue
        if not selects(spec.get("podSelector") or {}, labels):
            continue
        where = f"{ns}/{p['metadata']['name']}"
        if ns != AGENTS:
            # A policy in another namespace does not select these pods.
            continue
        for rule in spec.get("ingress") or []:
            if not admits_port(rule, port, names):
                continue
            peers = rule.get("from")
            if not peers:
                errors.append(f"{where}: admits port {port} of {service} from everywhere")
                continue
            for peer in peers:
                if "ipBlock" in peer:
                    errors.append(f"{where}: admits port {port} of {service} from an ipBlock")
                elif "namespaceSelector" in peer and not only_namespace(peer["namespaceSelector"],
                                                                         AGENTS):
                    errors.append(f"{where}: admits port {port} of {service} from a namespace "
                                  f"other than {AGENTS}")
    return errors


def check_sandbox_egress(policies, agents_labels, service, port, names):
    errors = []
    labels = {NAME_LABEL: service}
    for p in policies:
        if p["metadata"].get("namespace") != SANDBOX:
            continue
        where = f"{SANDBOX}/{p['metadata']['name']}"
        for rule in p["spec"].get("egress") or []:
            if not admits_port(rule, port, names):
                continue
            peers = rule.get("to")
            if not peers:
                errors.append(f"{where}: sandboxes reach port {port} everywhere")
                continue
            for peer in peers:
                if "ipBlock" in peer:
                    errors.append(f"{where}: sandboxes reach port {port} of an ipBlock")
                    continue
                ns_sel = peer.get("namespaceSelector")
                # No namespaceSelector: a peer in the sandbox namespace itself.
                in_agents = ns_sel is not None and selects(ns_sel, agents_labels)
                pod_sel = peer.get("podSelector")
                if in_agents and (pod_sel is None or selects(pod_sel, labels)):
                    errors.append(f"{where}: sandboxes reach port {port} of {service}")
    return errors


def check_edges(objs, service, port, names):
    errors = []
    for o in objs:
        kind = o.get("kind")
        name = f"{o['metadata'].get('namespace')}/{o['metadata']['name']}"
        if kind == "Service" and (o["spec"].get("type") in ("NodePort", "LoadBalancer")):
            if not selects({"matchLabels": o["spec"].get("selector") or {}}, {NAME_LABEL: service}):
                continue
            if not o["spec"].get("selector"):
                continue
            for p in o["spec"].get("ports") or []:
                target = p.get("targetPort", p.get("port"))
                if target == port or target in names:
                    errors.append(f"Service {name}: edge to port {port} of {service}")
        if kind == "IngressRoute":
            for route in o["spec"].get("routes") or []:
                for s in route.get("services") or []:
                    if s.get("name") == service and s.get("port") in (port, *names):
                        errors.append(f"IngressRoute {name}: edge to port {port} of {service}")
    return errors


def check_env(root, env):
    network = render(os.path.join(root, "deploy", "environments", env, "network"))
    policies = [d for d in network if d.get("kind") == "NetworkPolicy"]
    errors = check_default_deny(policies)
    agents_labels = {NS_LABEL: AGENTS}
    for d in network:
        if d.get("kind") == "Namespace" and d["metadata"]["name"] == AGENTS:
            agents_labels.update(d["metadata"].get("labels") or {})
    for service in SERVICES:
        objs = render(os.path.join(root, "services", service, "deploy", "overlays", env))
        port = internal_port(objs, service)
        names = {n for n, v in pod_template_ports(objs, service).items() if v == port}
        errors += check_ingress(policies, service, port, names)
        errors += check_sandbox_egress(policies, agents_labels, service, port, names)
        errors += check_edges(network + objs, service, port, names)
    return errors


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", default=ROOT)
    parser.add_argument("envs", nargs="*", default=ENVS)
    args = parser.parse_args(argv)
    errors = []
    try:
        for service in SERVICES:
            errors += check_routes(args.root, service)
        for env in args.envs:
            errors += [f"{env}: {e}" for e in check_env(args.root, env)]
    except RenderError as err:
        print(f"probe-network: {err}", file=sys.stderr)
        return 2
    for e in errors:
        print(f"probe-network: {e}", file=sys.stderr)
    if errors:
        return 1
    print(f"probe-network: {', '.join(args.envs)}: /internal/v1 probe endpoints reachable from "
          f"{AGENTS} only")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
