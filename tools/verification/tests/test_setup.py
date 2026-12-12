"""setup.sh (T003, T082; FR-016): the Temporal CLI and the PostgreSQL image of the conformance tests.

Offline: a fake `curl` serves a local archive, a fake `docker` keeps its images in a directory.
"""

import hashlib
import re
import io
import os
import subprocess
import tarfile
from pathlib import Path

import pytest
import yaml

TOOL_DIR = Path(__file__).resolve().parent.parent
SETUP = TOOL_DIR / "setup.sh"
CI_YML = TOOL_DIR.parent.parent / ".github" / "workflows" / "ci.yml"
TEMPORAL_VERSION = "9.8.7"
DIGEST = "sha256:" + "ab" * 32
TAG = "16.6"

FAKE_CURL = """#!/usr/bin/env bash
# fake curl: -o <file> <url> copies $FAKE_ASSET; records the URL.
out=""; url=""
while [ $# -gt 0 ]; do case "$1" in -o) out="$2"; shift 2;; -*) shift;; *) url="$1"; shift;; esac; done
echo "$url" >> "$FAKE_LOG"
cp "$FAKE_ASSET" "$out"
"""

FAKE_DOCKER = """#!/usr/bin/env bash
# fake docker: images are files in $FAKE_IMAGES (name = reference with / and : replaced).
echo "docker $*" >> "$FAKE_LOG"
key() { printf '%s' "$1" | tr '/:@' '___'; }
case "$1" in
  pull)
    [ -n "${FAKE_PULL_FAIL:-}" ] && exit 1
    printf '%s\\n%s\\n' "[$2]" "${FAKE_PG_VERSION}" > "$FAKE_IMAGES/$(key "$2")";;
  tag)
    cp "$FAKE_IMAGES/$(key "$2")" "$FAKE_IMAGES/$(key "$3")";;
  image)
    # docker image inspect --format <fmt> <ref>
    f="$FAKE_IMAGES/$(key "${@: -1}")"
    [ -f "$f" ] || exit 1
    case "$4" in
      *RepoDigests*) sed -n 1p "$f";;
      *Env*) echo "PATH=/usr/bin"; echo "PG_VERSION=$(sed -n 2p "$f")";;
    esac;;
  *) exit 2;;
esac
"""


def asset(version: str) -> bytes:
    """A tar.gz with an executable `temporal` that prints its version as the real CLI does."""
    script = f'#!/bin/sh\necho "temporal version {version} (Server 1.0.0, UI 2.0.0)"\n'.encode()
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as tar:
        info = tarfile.TarInfo("temporal")
        info.size = len(script)
        info.mode = 0o755
        tar.addfile(info, io.BytesIO(script))
    return buf.getvalue()


@pytest.fixture
def env(tmp_path):
    bin_dir = tmp_path / "fakebin"
    bin_dir.mkdir()
    for name, text in (("curl", FAKE_CURL), ("docker", FAKE_DOCKER)):
        (bin_dir / name).write_text(text)
        (bin_dir / name).chmod(0o755)
    images = tmp_path / "images"
    images.mkdir()
    data = asset(TEMPORAL_VERSION)
    (tmp_path / "asset.tar.gz").write_bytes(data)
    ci = tmp_path / "ci.yml"
    ci.write_text(
        "env:\n"
        f"  TEMPORAL_CLI_VERSION: {TEMPORAL_VERSION}\n"
        f"  TEMPORAL_CLI_SHA256: {hashlib.sha256(data).hexdigest()} # temporal_cli_<v>_linux_amd64.tar.gz\n"
        f"  POSTGRES_DIGEST: {DIGEST} # index digest of postgres:<tag>\n"
    )
    pin = tmp_path / "kustomization.yaml"
    pin.write_text(f'images:\n  - name: postgres\n    newTag: "{TAG}"\n')
    return {
        **os.environ,
        "PATH": f"{bin_dir}:{os.environ['PATH']}",
        "VERIFY_CACHE": str(tmp_path / "cache"),
        "VERIFY_CI_YML": str(ci),
        "VERIFY_POSTGRES_PIN_FILE": str(pin),
        "VERIFY_TOOLS": "temporal postgres",
        "FAKE_ASSET": str(tmp_path / "asset.tar.gz"),
        "FAKE_LOG": str(tmp_path / "log"),
        "FAKE_IMAGES": str(images),
        "FAKE_PG_VERSION": f"{TAG}-1.pgdg120+1",
    }


def setup(env, *args):
    return subprocess.run([str(SETUP), *args], env=env, capture_output=True, text=True, timeout=60)


def test_install_fetches_the_pinned_temporal_cli_and_pulls_postgres_by_digest(env):
    r = setup(env, "install")
    assert r.returncode == 0, r.stderr
    cache = Path(env["VERIFY_CACHE"])
    out = subprocess.run([str(cache / "bin" / "temporal"), "--version"], capture_output=True, text=True)
    assert out.stdout.startswith(f"temporal version {TEMPORAL_VERSION} ")
    log = Path(env["FAKE_LOG"]).read_text()
    assert f"https://github.com/temporalio/cli/releases/download/v{TEMPORAL_VERSION}/" \
           f"temporal_cli_{TEMPORAL_VERSION}_linux_amd64.tar.gz" in log
    assert f"docker pull postgres@{DIGEST}" in log
    assert f"docker tag postgres@{DIGEST} postgres:{TAG}" in log
    assert setup(env, "check").returncode == 0


def test_a_checksum_mismatch_installs_no_temporal_cli(env):
    Path(env["FAKE_ASSET"]).write_bytes(asset("6.6.6"))
    r = setup(env, "install")
    assert r.returncode == 3
    assert "SHA-256 mismatch" in r.stderr
    assert not (Path(env["VERIFY_CACHE"]) / "bin" / "temporal").exists()


def test_a_digest_of_another_postgres_version_is_refused(env):
    """The digest pin in ci.yml must match the tag of deploy/environments/base/kustomization.yaml."""
    env["FAKE_PG_VERSION"] = "17.2-1.pgdg120+1"
    r = setup({**env, "VERIFY_TOOLS": "postgres"}, "install")
    assert r.returncode == 3
    assert f"not PostgreSQL {TAG}" in r.stderr
    assert f"docker tag postgres@{DIGEST}" not in Path(env["FAKE_LOG"]).read_text()


def test_check_fails_if_the_image_is_gone(env):
    assert setup(env, "install").returncode == 0
    for f in Path(env["FAKE_IMAGES"]).iterdir():
        f.unlink()
    r = setup({**env, "VERIFY_TOOLS": "postgres"}, "check")
    assert r.returncode == 3
    assert f"postgres:{TAG}" in r.stderr


def test_ci_yml_pins_the_temporal_cli_and_the_postgres_digest():
    pins = yaml.safe_load(CI_YML.read_text(encoding="utf-8"))["env"]
    assert str(pins["TEMPORAL_CLI_VERSION"]).count(".") == 2
    assert len(str(pins["TEMPORAL_CLI_SHA256"])) == 64
    assert str(pins["POSTGRES_DIGEST"]).startswith("sha256:") and len(str(pins["POSTGRES_DIGEST"])) == 71


def test_conformance_tasks_use_the_pinned_tools():
    """FR-016: verify:conformance, code-defects and code-mutants run offline with the tools of setup."""
    tf = yaml.safe_load((TOOL_DIR / "Taskfile.yml").read_text(encoding="utf-8"))
    assert tf["env"]["AGENT_RUNTIME_TEST_TEMPORAL"] == "{{.BIN}}/temporal"
    conformance = tf["tasks"]["conformance"]["cmd"]
    assert "setup.sh check" in conformance
    for task in ("code-defects", "code-mutants"):
        assert "setup.sh check" in tf["tasks"][task]["cmd"], task


@pytest.mark.parametrize("workflow,parts", [
    ("ci.yml", ["conformance-control-api", "conformance-credential-broker", "conformance-agent-runtime",
                "code-defects-control-api", "code-defects-credential-broker", "code-defects-agent-runtime"]),
    ("verify-weekly.yml", ["conformance-control-api", "conformance-credential-broker",
                           "conformance-agent-runtime", "code-defects", "code-mutants-control-api",
                           "code-mutants-agent-runtime", "code-mutants-credential-broker"]),
])
def test_conformance_jobs_set_up_the_temporal_cli_and_postgres(workflow, parts):
    wf = yaml.safe_load((CI_YML.parent / workflow).read_text(encoding="utf-8"))
    job = wf["jobs"]["verify" if workflow == "ci.yml" else "part"]
    matrix = {e["part"]: e for e in job["strategy"]["matrix"]["include"]}
    for part in parts:
        tools = matrix[part]["tools"].split()
        need = {"temporal"} if part.endswith("agent-runtime") else (
            {"postgres"} if part.endswith(("control-api", "credential-broker")) else {"temporal", "postgres"})
        assert need <= set(tools), (part, tools)


# ---------- T100 (FR-016, research.md R8): `crates` fetches the Rust crates of each slice; the checks run offline.

SLICES = ["services/control-api", "services/agent-runtime", "services/credential-broker", "apps/cli", "libs/telemetry"]

FAKE_CARGO = """#!/usr/bin/env bash
# fake cargo: records "<dir relative to the repo> <args> offline=<CARGO_NET_OFFLINE>"; FAKE_CARGO_FAIL fails an offline fetch.
echo "${PWD#"$FAKE_ROOT"/} $* offline=${CARGO_NET_OFFLINE:-}" >> "$FAKE_LOG"
case " $* " in *" --offline "*) [ -n "${FAKE_CARGO_FAIL:-}" ] && exit 101;; esac
exit 0
"""


@pytest.fixture
def crates_env(env, tmp_path):
    cargo = tmp_path / "fakebin" / "cargo"
    cargo.write_text(FAKE_CARGO)
    cargo.chmod(0o755)
    return {**env, "VERIFY_TOOLS": "crates", "FAKE_ROOT": str(TOOL_DIR.parent.parent)}


def cargo_calls(env):
    return [line for line in Path(env["FAKE_LOG"]).read_text().splitlines() if not line.startswith(("docker", "http"))]


def test_install_crates_fetches_each_slice_locked_and_online(crates_env):
    r = setup(crates_env, "install")
    assert r.returncode == 0, r.stderr
    calls = cargo_calls(crates_env)
    for s in SLICES:
        assert f"{s} fetch --locked offline=false" in calls, calls
    # cached: a second install fetches nothing new.
    Path(crates_env["FAKE_LOG"]).write_text("")
    assert setup(crates_env, "install").returncode == 0
    assert not [c for c in cargo_calls(crates_env) if "offline=false" in c]


def test_check_crates_fetches_offline_and_fails_if_a_crate_is_missing(crates_env):
    assert setup(crates_env, "install").returncode == 0
    Path(crates_env["FAKE_LOG"]).write_text("")
    assert setup(crates_env, "check").returncode == 0
    calls = cargo_calls(crates_env)
    for s in SLICES:
        assert f"{s} fetch --locked --offline --quiet offline=true" in calls, calls
    r = setup({**crates_env, "FAKE_CARGO_FAIL": "1"}, "check")
    assert r.returncode == 3
    assert "crates" in r.stderr and "task verify:setup" in r.stderr


def test_check_crates_fails_after_a_lockfile_change(crates_env):
    """The stamp holds the hash of the slice lockfiles: a changed Cargo.lock needs setup again (exit 3)."""
    assert setup(crates_env, "install").returncode == 0
    stamp = Path(crates_env["VERIFY_CACHE"]) / "versions"
    stamp.write_text(stamp.read_text().replace("crates ", "crates 0000"))
    r = setup(crates_env, "check")
    assert r.returncode == 3
    assert "crates" in r.stderr


def taskfile():
    return yaml.safe_load((TOOL_DIR / "Taskfile.yml").read_text(encoding="utf-8"))


def test_checks_run_offline_and_setup_runs_online():
    tf = taskfile()
    # Not in the global env: Task merges it into the tasks of the root Taskfile (e.g. deps-policy needs the network).
    assert "CARGO_NET_OFFLINE" not in tf["env"]
    assert "CARGO_NET_OFFLINE" in (TOOL_DIR / "run_check.py").read_text(encoding="utf-8")
    assert tf["tasks"]["setup"]["env"]["CARGO_NET_OFFLINE"] == "false"


def test_default_tools_include_crates():
    text = SETUP.read_text(encoding="utf-8")
    m = re.search(r'tools="\$\{VERIFY_TOOLS:-([^}]*)\}"', text)
    assert m and "crates" in m[1].split()


# ---------- T112 (FR-014; contracts/check-cli.md Reproducibility): each part checks its pinned tools first.

# The pinned tools that each check task runs with (setup.sh check exits 3 if one differs from its pin).
NEEDS = {
    "model": {"jdk", "quint", "apalache"},
    "model-mutants": {"jdk", "quint", "apalache"},
    "history": {"quint"},
    "kani": {"kani", "crates"},
    "kani-mutants": {"kani", "crates"},
    "exhaustive": {"crates"},
    "exhaustive-mutants": {"crates"},
    "conformance": {"quint", "crates"},  # and temporal or postgres, per slice
    "code-defects": {"quint", "crates"},  # and temporal or postgres, per slice (all: both)
    "code-mutants": {"quint", "cargo-mutants", "crates"},  # and temporal or postgres, per slice
    "release-clean": {"crates"},
}


def task_tools(name):
    """The tools of each `VERIFY_TOOLS='...' ./setup.sh check` in a task command (one set per check call)."""
    task = taskfile()["tasks"][name]
    text = task.get("cmd") or "\n".join(c for c in task.get("cmds", []) if isinstance(c, str))
    # A slice tool chosen at run time (`$need`, `{{.NEED}}`: temporal or postgres) is left out here;
    # test_conformance_jobs_set_up_the_temporal_cli_and_postgres checks it.
    return [
        {t for t in m.split() if not t.startswith(("$", "{{"))}
        for m in re.findall(r"VERIFY_TOOLS='([^']*)' \./setup\.sh check", text)
    ]


@pytest.mark.parametrize("name", sorted(NEEDS))
def test_each_check_task_checks_its_pinned_tools_first(name):
    found = task_tools(name)
    assert found, f"{name}: no `VERIFY_TOOLS='...' ./setup.sh check` before the check"
    for tools in found:
        assert NEEDS[name] <= tools, (name, tools)


def part_tasks(entry):
    """The check tasks of a part task (ci-<part> or full-<part>): the TASKS of its part wrapper, else its tasks."""
    tasks = taskfile()["tasks"]
    out = []
    for c in tasks[entry].get("cmds", []):
        if not isinstance(c, dict) or "task" not in c:
            continue
        if c["task"] in ("part", "full-part", "ci-part"):
            for t in c["vars"]["TASKS"].split():
                out += part_tasks(t) if t.startswith("ci-") else [t]
        else:
            out += part_tasks(c["task"]) if c["task"].startswith("ci-") else [c["task"]]
    return out


@pytest.mark.parametrize("workflow", ["ci.yml", "verify-weekly.yml"])
def test_each_job_sets_up_the_tools_that_its_checks_need(workflow):
    wf = yaml.safe_load((CI_YML.parent / workflow).read_text(encoding="utf-8"))
    job = wf["jobs"]["verify" if workflow == "ci.yml" else "part"]
    prefix = "ci-" if workflow == "ci.yml" else "full-"
    for entry in job["strategy"]["matrix"]["include"]:
        have = set(entry["tools"].split())
        for t in part_tasks(prefix + entry["part"]):
            for need in task_tools(t) if t in NEEDS else []:
                assert need <= have, (entry["part"], t, need - have)
