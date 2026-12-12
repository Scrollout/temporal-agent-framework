"""The PR parts (Taskfile.yml `ci-<part>`) match the matrix of the job `verify` in ci.yml (FR-011, FR-015a)."""

from pathlib import Path

import os
import re
import shutil
import subprocess

import pytest
import yaml

import run_check

TOOL_DIR = Path(__file__).resolve().parent.parent
WORKFLOW = TOOL_DIR.parent.parent / ".github" / "workflows" / "ci.yml"


def tasks():
    return yaml.safe_load((TOOL_DIR / "Taskfile.yml").read_text(encoding="utf-8"))["tasks"]


def ci_parts():
    """The parts that `task verify:ci` runs, in order (each `- task: ci-<part>`)."""
    return [c["task"][3:] for c in tasks()["ci"]["cmds"] if isinstance(c, dict) and c.get("task", "").startswith("ci-")]


def matrix():
    job = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))["jobs"]["verify"]
    return {e["part"]: e for e in job["strategy"]["matrix"]["include"]}


def test_each_matrix_part_has_a_task_and_runs_in_verify_ci():
    assert set(matrix()) == set(ci_parts())
    assert all(f"ci-{p}" in tasks() for p in matrix())


def test_release_clean_is_a_pr_part():
    """T077, FR-015a: CI shows that no release build contains a seeded defect."""
    assert "release-clean" in matrix()
    assert matrix()["release-clean"]["rust"] is True
    cmds = tasks()["ci-release-clean"]["cmds"]
    assert "release-clean" in cmds[0]["vars"]["TASKS"].split()


# SC-004 PR part budget (owner decision 2026-12-12): each conformance slice is its own PR part (one CI job), as in
# the weekly run. Together the three took 393 s of the 10 min part limit; a cold build in each job adds minutes.
CONFORMANCE_SLICES = {"control-api": "postgres", "credential-broker": "postgres", "agent-runtime": "temporal"}


def weekly_matrix():
    workflow = WORKFLOW.parent / "verify-weekly.yml"
    job = yaml.safe_load(workflow.read_text(encoding="utf-8"))["jobs"]["part"]
    return {e["part"]: e for e in job["strategy"]["matrix"]["include"]}


def test_each_conformance_slice_is_its_own_pr_part():
    assert "conformance" not in matrix()
    assert "ci-conformance" not in tasks()
    for slice_, need in CONFORMANCE_SLICES.items():
        part = f"conformance-{slice_}"
        entry = matrix()[part]
        assert entry["rust"] is True, part
        assert set(entry["tools"].split()) == {"python", "quint", "crates", need}, part
        assert set(entry["tools"].split()) == set(weekly_matrix()[part]["tools"].split()), part
        part_vars = tasks()[f"ci-{part}"]["cmds"][0]["vars"]
        assert part_vars["TASKS"].split() == ["conformance"], part
        assert part_vars["SLICE"] == slice_, part


# T099 (SC-004, FR-013): each PR part (one CI job) has a part budget of at most 10 minutes. Above it, the part
# exits 2, as a weekly part does above full.part_budget.
PR_PART_LIMIT = 600


def test_each_pr_part_has_a_budget_of_at_most_10_minutes():
    budgets = run_check.load_bounds(TOOL_DIR / "bounds.yaml")["pr"]["part_budget"]
    assert set(budgets) == set(ci_parts())
    for part, value in budgets.items():
        assert run_check.parse_duration(value) <= PR_PART_LIMIT, part


def test_each_pr_check_budget_fits_its_part():
    bounds = run_check.load_bounds(TOOL_DIR / "bounds.yaml")["pr"]
    for check, value in bounds["time_budget"].items():
        assert run_check.parse_duration(value) <= PR_PART_LIMIT, check


def test_each_pr_part_runs_through_the_part_budget():
    for part in ci_parts():
        cmds = tasks()[f"ci-{part}"]["cmds"]
        assert cmds == [{"task": "part", "vars": {**cmds[0]["vars"], "PART": part, "PROFILE": "pr"}}], part
        assert cmds[0]["vars"]["TASKS"].split(), part


@pytest.fixture
def part_dir(tmp_path):
    """A copy of the tool directory with a tiny part `demo`: one task that sleeps SLEEP seconds."""
    for name in ("Taskfile.yml", "run_check.py", "coverage.py", "secret_guard.py"):
        shutil.copy(TOOL_DIR / name, tmp_path / name)
    bounds = yaml.safe_load((TOOL_DIR / "bounds.yaml").read_text(encoding="utf-8"))
    bounds["profiles"]["pr"]["part_budget"]["demo"] = "1s"
    (tmp_path / "bounds.yaml").write_text(yaml.safe_dump(bounds), encoding="utf-8")
    tf = yaml.safe_load((TOOL_DIR / "Taskfile.yml").read_text(encoding="utf-8"))
    tf["tasks"]["demo-sleep"] = {"cmd": "sleep {{.SLEEP}}"}
    tf["tasks"]["ci-demo"] = {"cmds": [{"task": "part", "vars": {"PART": "demo", "PROFILE": "pr",
                                                                 "TASKS": "demo-sleep"}}]}
    (tmp_path / "Taskfile.yml").write_text(yaml.safe_dump(tf, sort_keys=False), encoding="utf-8")
    return tmp_path


def run_part(part_dir, sleep):
    task = shutil.which("task")
    if task is None:
        pytest.skip("task (taskfile.dev) not installed")
    env = {**os.environ, "SLEEP": str(sleep)}
    return subprocess.run([task, "-x", "-t", str(part_dir / "Taskfile.yml"), "ci-demo", f"SLEEP={sleep}"],
                          capture_output=True, text=True, env=env, timeout=60, check=False)


def test_a_pr_part_within_its_budget_passes(part_dir):
    r = run_part(part_dir, 0)
    assert r.returncode == 0, r.stdout + r.stderr


def test_a_pr_part_above_its_budget_exits_2(part_dir):
    r = run_part(part_dir, 2)
    assert r.returncode == 2, r.stdout + r.stderr
    assert "above the part budget" in r.stdout and "exit 2" in r.stdout, r.stdout


# T097 (FR-015a): the CI job `image` runs release_clean.sh on the binaries taken from each built Rust image, before
# the image gets its digest artifact (so an image with a seeded defect cannot be promoted).
def image_job():
    return yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))["jobs"]["image"]


def containerfile_binaries(context):
    """The binaries that the final stage of a Containerfile copies from the build stage."""
    text = (TOOL_DIR.parent.parent / context / "Containerfile").read_text(encoding="utf-8")
    return re.findall(r"^COPY --from=build /src/target/release/\S+ (\S+)$", text, re.MULTILINE)


def test_each_rust_image_names_its_binaries():
    for entry in image_job()["strategy"]["matrix"]["include"]:
        rust = (TOOL_DIR.parent.parent / entry["context"] / "Cargo.toml").exists()
        if rust:
            assert entry.get("binaries", "").split() == containerfile_binaries(entry["context"]), entry["name"]
        else:
            assert not entry.get("binaries"), entry["name"]


def test_image_job_checks_the_image_binaries_before_the_digest():
    steps = image_job()["steps"]
    names = [s.get("name", "") for s in steps]
    clean = next(i for i, s in enumerate(steps) if "release_clean.sh" in s.get("run", ""))
    digest = names.index("Image reference by digest")
    assert clean < digest
    step = steps[clean]
    assert step["if"] == "matrix.binaries != ''"
    run = step["run"]
    assert "docker create" in run and "docker cp" in run and "docker rm" in run
    assert "steps.build.outputs.digest" in str(step.get("env", {}))
    assert re.search(r"tools/verification/release_clean\.sh \"\$\{bins\[@\]\}\"", run), run
