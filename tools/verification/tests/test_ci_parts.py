"""The PR parts (Taskfile.yml `ci-<part>`) match the matrix of the job `verify` in ci.yml (FR-011, FR-015a)."""

from pathlib import Path

import yaml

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
    assert any((c.get("task") if isinstance(c, dict) else c) == "release-clean" for c in cmds)
