"""model_check.py records the constants that each part of a check applies (T076, FR-012a)."""

import json
from pathlib import Path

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


def test_protocol_model_has_the_proxy_request_contract_action():
    """T109 (FR-001): the protocol model sends proxy requests (REQUESTS > 0) through the broker token check."""
    import re as _re
    root = Path(__file__).resolve().parents[3]
    text = (root / "tools/verification/protocol/run_lifecycle.qnt").read_text(encoding="utf-8")
    m = _re.search(r"import run_tokens\([^)]*REQUESTS = (\d+)\)", text)
    assert m and int(m[1]) > 0
    assert "T::checkRequest(" in text
    assert _re.search(r"action step = any \{[^}]*sandboxRequestStep", text)
    # The liveness check runs without proxy requests (stepNoProxy; the model header gives the reason).
    assert model_check.CHECKS["quint-liveness-run-lifecycle"]["step"] == "stepNoProxy"
    assert _re.search(r"action stepNoProxy = any \{[^}]*\}", text)
    assert "sandboxRequestStep" not in _re.search(r"action stepNoProxy = any \{[^}]*\}", text)[0]
    # Each lifecycle mutant keeps the environment of its check.
    safety = (root / "tools/verification/mutants/P-REC-01/start-twice.qnt").read_text(encoding="utf-8")
    assert "P::sandboxRequestStep" in safety


def test_audit_model_checks_the_pending_age_with_the_sweeper():
    """T095: the audit check covers P-AUDIT-03; the model has a clock step, the sweeper step, and the property."""
    import re as _re
    assert "P-AUDIT-03" in model_check.CHECKS["quint-safety-run-audit"]["properties"]
    root = Path(__file__).resolve().parents[3]
    text = (root / model_check.RUN_TOKENS).read_text(encoding="utf-8")
    assert _re.search(r"^\s*action sweep\b", text, _re.MULTILINE)
    assert _re.search(r"^\s*action tick\b", text, _re.MULTILINE)
    assert _re.search(r"^\s*val P_AUDIT_03\b", text, _re.MULTILINE)
    audit = _re.search(r"action stepAudit = all \{.*?\n  \}", text, _re.DOTALL)[0]
    assert "sweepStep" in audit and "tickStep" in audit
