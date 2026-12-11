"""The weekly parts (Taskfile.yml FULL_PARTS) match bounds.yaml part_budget and the verify-weekly.yml matrix (SC-004)."""

from pathlib import Path

import yaml

import run_check

TOOL_DIR = Path(__file__).resolve().parent.parent
WORKFLOW = TOOL_DIR.parent.parent / ".github" / "workflows" / "verify-weekly.yml"
JOB_LIMIT_MINUTES = 120  # SC-004: each weekly job 2 h or less


def taskfile():
    return yaml.safe_load((TOOL_DIR / "Taskfile.yml").read_text(encoding="utf-8"))


def parts():
    return taskfile()["vars"]["FULL_PARTS"].split()


def workflow():
    return yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))


def matrix():
    jobs = workflow()["jobs"]
    return {e["part"]: e for e in jobs["part"]["strategy"]["matrix"]["include"]}


def test_each_part_has_a_task_a_budget_and_a_job():
    tasks = taskfile()["tasks"]
    budgets = run_check.load_bounds(TOOL_DIR / "bounds.yaml")["full"]["part_budget"]
    assert len(parts()) == len(set(parts()))
    assert all(f"full-{p}" in tasks for p in parts())
    assert set(budgets) == set(parts())
    assert set(matrix()) == set(parts())


def test_each_job_timeout_is_within_the_limit_and_above_its_part_budget():
    budgets = run_check.load_bounds(TOOL_DIR / "bounds.yaml")["full"]["part_budget"]
    for part, entry in matrix().items():
        assert entry["timeout"] <= JOB_LIMIT_MINUTES, part
        assert entry["timeout"] * 60 > run_check.parse_duration(budgets[part]), part


def test_final_job_verify_weekly_needs_each_part():
    # tools/promote.sh prod looks for a passed job with this exact name (WEEKLY_JOB).
    jobs = workflow()["jobs"]
    final = jobs["verify-weekly"]
    assert final["name"] == "verify-weekly"
    assert final["needs"] == ["part"] and final["if"] == "always()"
    assert all(j.get("name") != "verify-weekly" for k, j in jobs.items() if k != "verify-weekly")
    assert jobs["part"]["strategy"]["fail-fast"] is False
