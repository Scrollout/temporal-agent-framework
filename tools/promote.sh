#!/usr/bin/env bash
# Promote images to an environment: write image digests into its overlays.
# Commit the changed files: the commit is the record.
#
# dev, test: the digests come from the `image-digests` artifact of one CI run (.github/workflows/ci.yml).
#   Usage: tools/promote.sh <dev|test> <ci-run-id>     e.g. tools/promote.sh test 1234567890
#   Promote dev and test from the same CI run: both then name the same digests (SC-007).
# prod: the digests come only from the test overlays (Constitution: prod runs only artifacts that passed test).
#   Usage: tools/promote.sh prod
#   Refused unless the job `evals-gate-test` of .github/workflows/evals-test.yml passed on a commit whose
#   test overlays pin the same digests as the test overlays in this working tree. The mock model never goes to prod.
#   Then it needs a passed `verify-weekly` job of .github/workflows/verify-weekly.yml on main (spec 002 FR-023):
#   its commit is the gate commit (the commit of the test digests) or an ancestor of it, and the job ended at
#   most 7 days (UTC) before this script runs. No bypass: start verify-weekly again (workflow_dispatch).
#   Fetch first (`git fetch`): the gate commit and the weekly commit must exist locally.
# dev: after the pins, the script prints the runtime checks to run after the ArgoCD sync (spec 002 FR-022a).
# Needs: gh (authenticated, read access to the repository and its Actions), python3; jq for dev and test; git for prod.
set -euo pipefail

usage() {
  echo "Usage: $0 <dev|test> <ci-run-id>" >&2
  echo "       $0 prod      (digests from the test overlays; needs a passed evals-test gate)" >&2
  exit 2
}
env="${1:-}"
case "$env" in
  dev|test) [ $# -eq 2 ] || usage; tools=(gh jq python3) ;;
  prod) [ $# -eq 1 ] || usage; tools=(gh git python3) ;;
  *) usage ;;
esac
for tool in "${tools[@]}"; do command -v "$tool" >/dev/null || { echo "Missing tool: $tool" >&2; exit 2; }; done

repo="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

if [ "$env" != prod ]; then
  gh run download "$2" --repo "$(gh repo view --json nameWithOwner -q .nameWithOwner)" \
    -n image-digests -D "$tmp"
  jq -e 'keys | length > 0' "$tmp/image-digests.json" >/dev/null
  digests="$tmp/image-digests.json"
else
  digests=-
fi

python3 - "$repo" "$env" "$digests" <<'PY'
import datetime as dt
import json, re, subprocess, sys
from pathlib import Path

repo, env, digests_arg = Path(sys.argv[1]), sys.argv[2], sys.argv[3]
GATE_WORKFLOW, GATE_JOB = "evals-test.yml", "evals-gate-test"
WEEKLY_WORKFLOW, WEEKLY_JOB, WEEKLY_BRANCH = "verify-weekly.yml", "verify-weekly", "main"
WEEKLY_MAX_AGE = dt.timedelta(days=7)
NOW = dt.datetime.now(dt.timezone.utc)
DEV_RUNTIME_CHECKS = "task verify:runtime -- --context k3s-apps --environment dev"
RUNNER_KEY = "AGENT_RUNTIME_SANDBOX_IMAGE"
PLACEHOLDER_DIGEST = "sha256:" + "0" * 64


def overlay_files(env):
    """Image name -> overlay file. The mock model is test-only: never in prod."""
    files = {
        "control-api": f"services/control-api/deploy/overlays/{env}/kustomization.yaml",
        "agent-runtime": f"services/agent-runtime/deploy/overlays/{env}/kustomization.yaml",
        "credential-broker": f"services/credential-broker/deploy/overlays/{env}/kustomization.yaml",
        "ui": f"apps/ui/deploy/overlays/{env}/kustomization.yaml",
    }
    if env != "prod":
        files["mock-model"] = f"deploy/environments/{env}/agents/kustomization.yaml"
    return files


def image_match(name):
    # mock-model: the shared base renames the image to its placeholder, so the overlay matches that name.
    return "registry.invalid/mock-model" if name == "mock-model" else name


def read_pins(env, read):
    """Image name (and agent-runner) -> `repo@sha256:...` from the overlays of `env`; read(rel) -> text."""
    pins = {}
    for name, rel in overlay_files(env).items():
        text = read(rel)
        m = re.findall(rf"- name: {re.escape(image_match(name))}\n\s+newName: (\S+)[^\n]*\n"
                       rf"\s+digest: (sha256:[0-9a-f]{{64}})", text)
        if len(m) != 1:
            raise ValueError(f"{rel}: no single image block for {name}")
        pins[name] = f"{m[0][0]}@{m[0][1]}"
        if name == "agent-runtime":
            runner = re.findall(rf"{RUNNER_KEY}=(\S+)", text)
            if len(runner) != 1:
                raise ValueError(f"{rel}: no single {RUNNER_KEY} line")
            pins["agent-runner"] = runner[0]
    return pins


def write_pins(env, digests):
    files = overlay_files(env)
    missing = [n for n in [*files, "agent-runner"] if n not in digests]
    if missing:
        sys.exit(f"No digest for: {', '.join(missing)}")
    for name, rel in files.items():
        path = repo / rel
        text = path.read_text()
        repo_ref, digest = digests[name].split("@")
        block = re.compile(
            rf"(- name: {re.escape(image_match(name))}\n\s+newName: )\S+([^\n]*\n\s+digest: )sha256:[0-9a-f]{{64}}[^\n]*"
        )
        text, n = block.subn(lambda m: f"{m.group(1)}{repo_ref}{m.group(2)}{digest}", text)
        if n != 1:
            sys.exit(f"{rel}: no single image block for {name}")
        text = re.sub(r"(newName: \S+)\s+# PLACEHOLDER[^\n]*", r"\1", text)
        if name == "agent-runtime":
            text, n = re.subn(rf"({RUNNER_KEY}=)\S+", rf"\g<1>{digests['agent-runner']}", text)
            if n != 1:
                sys.exit(f"{rel}: no {RUNNER_KEY} line")
        path.write_text(text)
        print(f"{rel}: {digests[name]}")
    print(f"agent-runner ({RUNNER_KEY}): {digests['agent-runner']}")


def run(*cmd):
    return subprocess.run(cmd, capture_output=True, text=True, check=True).stdout


def git_show(sha):
    def read(rel):
        return run("git", "-C", str(repo), "show", f"{sha}:{rel}")
    return read


def passed_gate(nwo, wanted):
    """The successful evals-test run whose gate job passed for the digest set `wanted`, or None."""
    runs = json.loads(run("gh", "run", "list", "--repo", nwo, "--workflow", GATE_WORKFLOW,
                          "--status", "success", "--limit", "100", "--json", "databaseId,headSha"))
    for r in runs:
        sha = r["headSha"]
        if subprocess.run(["git", "-C", str(repo), "cat-file", "-e", f"{sha}^{{commit}}"],
                          capture_output=True).returncode != 0:
            print(f"skip run {r['databaseId']}: commit {sha} is not local (git fetch)", file=sys.stderr)
            continue
        try:
            pins = read_pins("test", git_show(sha))
        except (ValueError, subprocess.CalledProcessError):
            continue
        if any(pins.get(k) != v for k, v in wanted.items()):
            continue
        # A skipped gate job (e.g. a push to an untracked branch) still gives a successful workflow.
        jobs = json.loads(run("gh", "api", f"repos/{nwo}/actions/runs/{r['databaseId']}/jobs"))["jobs"]
        if any(j["name"] == GATE_JOB and j["conclusion"] == "success" for j in jobs):
            return r
    return None


def local_commit(sha):
    return subprocess.run(["git", "-C", str(repo), "cat-file", "-e", f"{sha}^{{commit}}"],
                          capture_output=True).returncode == 0


def passed_weekly(nwo, commit):
    """(run, end time) of a passed verify-weekly job on main, on `commit` or an ancestor, ended <= 7 days ago."""
    runs = json.loads(run("gh", "run", "list", "--repo", nwo, "--workflow", WEEKLY_WORKFLOW, "--branch", WEEKLY_BRANCH,
                          "--status", "success", "--limit", "100", "--json", "databaseId,headSha,headBranch,conclusion"))
    for r in runs:
        sha = r["headSha"]
        if r.get("headBranch") != WEEKLY_BRANCH or r.get("conclusion") != "success":
            continue
        if not local_commit(sha):
            print(f"skip weekly run {r['databaseId']}: commit {sha} is not local (git fetch)", file=sys.stderr)
            continue
        # The weekly commit must be the gate commit or an ancestor of it (exit 0 of --is-ancestor covers both).
        if subprocess.run(["git", "-C", str(repo), "merge-base", "--is-ancestor", sha, commit],
                          capture_output=True).returncode != 0:
            continue
        jobs = json.loads(run("gh", "api", f"repos/{nwo}/actions/runs/{r['databaseId']}/jobs"))["jobs"]
        for j in jobs:
            if j["name"] != WEEKLY_JOB or j["conclusion"] != "success" or not j.get("completed_at"):
                continue
            ended = dt.datetime.fromisoformat(j["completed_at"].replace("Z", "+00:00"))
            if NOW - ended <= WEEKLY_MAX_AGE:
                return r, ended
    return None, None


if env != "prod":
    write_pins(env, json.loads(Path(digests_arg).read_text()))
    if env == "dev":
        print("\nNext: commit and push. After the ArgoCD sync of k3s-apps, run the dev runtime checks (spec 002 FR-022a):")
        print(f"  {DEV_RUNTIME_CHECKS}")
    sys.exit(0)

prod_names = [*overlay_files("prod"), "agent-runner"]
try:
    test_pins = read_pins("test", lambda rel: (repo / rel).read_text())
except ValueError as e:
    sys.exit(f"Refused: {e}")
wanted = {k: test_pins[k] for k in prod_names}
placeholders = [k for k, v in wanted.items() if v.startswith("registry.invalid/") or v.endswith(PLACEHOLDER_DIGEST)]
if placeholders:
    sys.exit(f"Refused: the test overlays pin placeholders for: {', '.join(placeholders)}")
nwo = run("gh", "repo", "view", "--json", "nameWithOwner", "-q", ".nameWithOwner").strip()
gate = passed_gate(nwo, wanted)
if gate is None:
    sys.exit(f"Refused: no `{GATE_JOB}` job of {GATE_WORKFLOW} passed for the digest set of the test overlays.\n"
             "Promote to test, wait for the gate to pass, `git fetch`, then run this again.")
print(f"Gate: {GATE_WORKFLOW} run {gate['databaseId']} passed on commit {gate['headSha']} for these digests.")
weekly, ended = passed_weekly(nwo, gate["headSha"])
if weekly is None:
    sys.exit(f"Refused: no passed `{WEEKLY_JOB}` job of {WEEKLY_WORKFLOW} on {WEEKLY_BRANCH}, on commit {gate['headSha']} "
             f"or an ancestor, ended at most {WEEKLY_MAX_AGE.days} days ago (UTC).\n"
             f"No bypass: run `gh workflow run {WEEKLY_WORKFLOW} --ref {WEEKLY_BRANCH}`, wait for it to pass, "
             "`git fetch`, then run this again.")
print(f"Weekly: {WEEKLY_WORKFLOW} run {weekly['databaseId']} passed on commit {weekly['headSha']}, "
      f"ended {ended.isoformat()} (verify-weekly run {weekly['databaseId']}).")
write_pins("prod", wanted)
PY
