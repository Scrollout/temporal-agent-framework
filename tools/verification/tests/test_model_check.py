"""model_check.py records the constants that each part of a check applies (T076, FR-012a)."""

import json

import pytest

import model_check

PR = {"runs": 3, "run_limit": 2, "worker_restarts": 2, "retries_per_step": 2}


def test_profile_bounds_of_the_lifecycle_constants():
    consts = model_check.lifecycle_consts(PR, "pr", runs=1, max_seq=1)
    assert model_check.profile_bounds(consts) == {
        "runs": 1, "run_limit": 2, "worker_restarts": 2, "retries_per_step": 2}


def test_profile_bounds_of_the_component_constants():
    assert model_check.profile_bounds(model_check.token_consts(PR, "pr")) == {"runs": 1, "retries_per_step": 2}
    wf = model_check.workflow_consts(PR, "pr")
    assert model_check.profile_bounds(wf) == {"runs": 1, "worker_restarts": 2, "retries_per_step": 2}


@pytest.fixture
def fake_quint(monkeypatch, tmp_path):
    monkeypatch.setattr(model_check, "find_quint", lambda: "quint")
    monkeypatch.setattr(model_check, "GEN_DIR", tmp_path / "gen")
    monkeypatch.setattr(model_check, "RESULTS", tmp_path)
    monkeypatch.setattr(model_check, "quint_verify", lambda *a, **k: (0, "[ok] 753 distinct states found"))
    monkeypatch.setattr(model_check, "run_simulation", lambda *a, **k: 0)
    monkeypatch.setenv("VERIFY_PROFILE", "pr")
    monkeypatch.setenv("VERIFY_BOUNDS", json.dumps(PR))
    applied = tmp_path / "applied.json"
    monkeypatch.setenv("VERIFY_APPLIED", str(applied))
    return applied


def test_check_writes_the_applied_constants_of_each_part(fake_quint):
    assert model_check.run_check("quint-safety-run-lifecycle", None, None, None, None) == 0
    parts = json.loads(fake_quint.read_text(encoding="utf-8"))
    proof = next(p for p in parts if p["part"] == "proof")
    assert proof["exhaustive"] is True and proof["engine"] == "tlc"
    assert proof["bounds"]["runs"] == proof["constants"]["RUNS"]
    sim = next(p for p in parts if p["part"] == "simulation")
    assert sim["exhaustive"] is False and sim["bounds"]["runs"] == 3


def test_variants_are_parts(fake_quint):
    model_check.run_check("quint-safety-run-workflow-legacy", None, None, None, None)
    parts = json.loads(fake_quint.read_text(encoding="utf-8"))
    assert [p["part"] for p in parts] == ["no-delete-sandbox-pod", "no-worker-loss-budget", "no-execute-time-bound"]
