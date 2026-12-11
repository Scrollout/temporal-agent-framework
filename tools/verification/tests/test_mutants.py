"""Tests of the model mutant runner (T018; FR-015)."""

from pathlib import Path

import pytest

import model_check
import mutants

TOOL_DIR = Path(__file__).resolve().parent.parent
ROOT = TOOL_DIR.parent.parent
CHECK = "quint-safety-run-store"
MODEL = model_check.CHECKS[CHECK]["model"]


def write_mutant(base: Path, prop="P-RUN-01", name="demo", **fields) -> mutants.Mutant:
    header = {"property": prop, "check": CHECK, "model": MODEL, "overrides": "stopWrite", "step": "step"}
    header.update(fields)
    lines = [f"// {k}: {v}" for k, v in header.items() if v is not None]
    path = base / prop / f"{name}.qnt"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("\n".join(lines) + "\nmodule demo {\n  // property: P-OTHER\n}\n", encoding="utf-8")
    return mutants.Mutant(path, mutants.parse_header(path))


def test_parse_header_stops_at_the_module(tmp_path):
    m = write_mutant(tmp_path)
    assert m.header == {"property": "P-RUN-01", "check": CHECK, "model": MODEL, "overrides": "stopWrite", "step": "step"}
    assert m.name == "P-RUN-01/demo"


def test_valid_mutant_applies(tmp_path):
    assert mutants.applies(write_mutant(tmp_path), {"P-RUN-01"}, ROOT) is None


@pytest.mark.parametrize(
    "kwargs, reason",
    [
        ({"overrides": None}, "header field missing: overrides"),
        ({"property": "P-RUN-02"}, "differs from its folder"),
        ({"check": "quint-unknown"}, "unknown check"),
        ({"check": "quint-safety-run-tokens"}, "does not cover"),
        ({"model": "services/x/verification/other.qnt"}, "is not the model of"),
        ({"overrides": "noSuchAction"}, "the model has no action noSuchAction"),
    ],
)
def test_mutant_that_does_not_apply(tmp_path, kwargs, reason):
    m = write_mutant(tmp_path, **kwargs)
    got = mutants.applies(m, {"P-RUN-01", "P-RUN-02"}, ROOT)
    assert got is not None and reason in got


def test_unknown_property(tmp_path):
    assert "unknown property" in mutants.applies(write_mutant(tmp_path), {"P-RUN-02"}, ROOT)


def test_missing_mutants_lists_each_uncovered_property(tmp_path):
    missing = mutants.missing_mutants([write_mutant(tmp_path)])
    assert "P-RUN-01" not in missing
    assert "P-TOKEN-01" in missing and "P-REC-01" in missing


def test_committed_mutants_apply_and_cover_each_model_property():
    found = mutants.find_mutants()
    assert found, "no model mutants"
    props = mutants.known_properties()
    assert [m.name for m in found if mutants.applies(m, props)] == []
    assert mutants.missing_mutants(found) == []


@pytest.mark.parametrize(
    "statuses, code",
    [
        (["killed", "killed"], 0),
        (["killed", "survived"], 1),
        (["not_applied", "killed"], 1),
        (["error", "killed"], 3),
        (["error", "survived"], 1),
    ],
)
def test_exit_code(monkeypatch, capsys, statuses, code):
    found = mutants.find_mutants()[: len(statuses)]
    results = dict(zip((m.path for m in found), statuses))
    monkeypatch.setattr(mutants, "find_mutants", lambda: found)
    monkeypatch.setattr(mutants, "check_mutant", lambda m: (results[m.path], "tool output"))
    monkeypatch.setattr(mutants, "missing_mutants", lambda ms: [])
    assert mutants.main([]) == code
    out = capsys.readouterr().out
    assert f"model mutants: {statuses.count('killed')} of {len(statuses)} killed" in out


def test_property_without_mutant_fails(monkeypatch, capsys):
    monkeypatch.setattr(mutants, "find_mutants", lambda: [])
    assert mutants.main([]) == 1
    assert "has no model mutant" in capsys.readouterr().out


def test_check_mutant_maps_exit_codes(monkeypatch, tmp_path):
    m = write_mutant(tmp_path)

    class Proc:
        stdout, stderr = "out", ""

    for code, status in ((0, "survived"), (1, "killed"), (4, "not_applied"), (3, "error")):
        Proc.returncode = code
        monkeypatch.setattr(mutants.subprocess, "run", lambda *a, **k: Proc)
        assert mutants.check_mutant(m)[0] == status
