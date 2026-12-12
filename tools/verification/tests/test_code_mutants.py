"""Tests of the code mutant runner (T061; research.md R5; spec FR-015)."""

import json
from pathlib import Path

import pytest

import code_mutants

TOOL_DIR = Path(__file__).resolve().parent.parent
ROOT = TOOL_DIR.parent.parent


def config(**slice_fields) -> dict:
    s = {"slice": "control-api", "test": "conformance_run_store", "files": ["internal/store/mod.rs"],
         "examine": r"\bRunStore::start\b", "allow": []}
    s.update(slice_fields)
    return {"slices": [s], "excluded": [{"file": "services/control-api/internal/http/stop.rs", "reason": "HTTP"}]}


def write_outcomes(out: Path, **lines: list[str]) -> Path:
    d = out / "mutants.out"
    d.mkdir(parents=True)
    for name in ("caught", "missed", "timeout", "unviable"):
        (d / f"{name}.txt").write_text("".join(f"{l}\n" for l in lines.get(name, [])), encoding="utf-8")
    return out


def test_committed_config_is_valid_and_covers_each_rust_code_file():
    cfg = code_mutants.load_config(code_mutants.CONFIG)
    assert code_mutants.scope_errors(cfg, code_mutants.rust_code_files(code_mutants.PROPERTIES)) == []


def test_rust_code_files_are_the_rs_files_of_properties_yaml():
    files = code_mutants.rust_code_files(code_mutants.PROPERTIES)
    assert "services/control-api/internal/store/mod.rs" in files
    assert all(f.endswith(".rs") for f in files)
    assert not any(f.endswith(".sql") for f in files)


def test_a_code_file_without_a_decision_is_a_scope_error():
    errors = code_mutants.scope_errors(config(), {"services/control-api/internal/store/mod.rs",
                                                  "services/control-api/internal/new.rs"})
    assert any("services/control-api/internal/new.rs" in e for e in errors)


def test_a_file_both_mutated_and_excluded_is_a_scope_error():
    cfg = config()
    cfg["excluded"].append({"file": "services/control-api/internal/store/mod.rs", "reason": "x"})
    assert any("both" in e for e in code_mutants.scope_errors(cfg, {"services/control-api/internal/store/mod.rs"}))


def test_a_mutated_file_outside_properties_yaml_is_a_scope_error():
    errors = code_mutants.scope_errors(config(), {"services/control-api/internal/http/stop.rs"})
    assert any("not a code file of properties.yaml" in e for e in errors)


@pytest.mark.parametrize(
    "cfg, message",
    [
        (config(allow=[{"mutant": "x"}]), "reason"),
        (config(allow=[{"mutant": "(", "reason": "r"}]), "regex"),
        (config(examine="("), "regex"),
        (config(test=None), "test"),
        ({"slices": [], "excluded": [{"file": "a.rs"}]}, "reason"),
    ],
)
def test_invalid_config_is_a_usage_error(tmp_path, cfg, message):
    path = tmp_path / "code.yaml"
    path.write_text(json.dumps(cfg), encoding="utf-8")
    with pytest.raises(code_mutants.ConfigError, match=message):
        code_mutants.load_config(path)


def test_command_runs_one_mutant_at_a_time_with_the_conformance_test(tmp_path):
    s = config(exclude=r"\bproofs::")["slices"][0]
    cmd = code_mutants.command(s, tmp_path)
    assert cmd[:3] == ["cargo", "mutants", "--jobs"] and cmd[3] == "1"
    assert ["--file", "internal/store/mod.rs"] == cmd[cmd.index("--file"):cmd.index("--file") + 2]
    assert cmd[cmd.index("--re") + 1] == r"\bRunStore::start\b"
    assert cmd[cmd.index("--exclude-re") + 1] == r"\bproofs::"
    assert cmd[cmd.index("--output") + 1] == str(tmp_path)
    assert "--cargo-arg=--test=conformance_run_store" in cmd
    assert cmd[cmd.index("--"):] == ["--", "--", "--ignored"]


def test_scratch_dir_is_outside_tmp_and_the_slice(monkeypatch):
    monkeypatch.delenv("CODE_MUTANTS_TMPDIR", raising=False)
    monkeypatch.setenv("VERIFY_CACHE", "/cache/verify")
    assert code_mutants.scratch_dir() == Path("/cache/verify/code-mutants-tmp")
    monkeypatch.setenv("CODE_MUTANTS_TMPDIR", "/disk/tmp")
    assert code_mutants.scratch_dir() == Path("/disk/tmp")


def test_command_with_a_database_runs_inside_with_postgres(tmp_path):
    cmd = code_mutants.command(config(database="CONTROL_API_TEST_DATABASE_URL")["slices"][0], tmp_path)
    assert cmd[0].endswith("tools/with-postgres.sh") and cmd[1] == "CONTROL_API_TEST_DATABASE_URL"
    assert cmd[2:4] == ["cargo", "mutants"]


def test_outcomes_read_the_text_files(tmp_path):
    out = write_outcomes(tmp_path, caught=["a.rs:1:2: replace f with ()"], missed=["a.rs:3:4: replace g with ()"],
                         timeout=["a.rs:5:6: replace h with ()"])
    got = code_mutants.outcomes(out)
    assert got["caught"] == ["a.rs:1:2: replace f with ()"]
    assert got["missed"] == ["a.rs:3:4: replace g with ()"]
    assert got["timeout"] == ["a.rs:5:6: replace h with ()"]
    assert got["unviable"] == []


def test_without_location_drops_line_and_column():
    assert code_mutants.without_location("internal/a.rs:12:9: replace == with != in f") == \
        "internal/a.rs: replace == with != in f"


def test_a_surviving_mutant_fails_unless_allowed():
    allow = [{"mutant": r"^internal/a\.rs: replace g with \(\)$", "reason": "no step sees it"}]
    missed = ["internal/a.rs:3:4: replace g with ()", "internal/a.rs:7:1: replace k with ()"]
    failing, allowed = code_mutants.judge(missed, allow)
    assert failing == ["internal/a.rs:7:1: replace k with ()"]
    assert allowed == [("internal/a.rs:3:4: replace g with ()", "no step sees it")]


def test_unused_allow_entries_are_reported():
    allow = [{"mutant": "never", "reason": "r"}]
    assert code_mutants.unused_allow(["a.rs:1:1: x"], allow) == ["never"]


def test_traces_come_from_the_bounds(monkeypatch):
    monkeypatch.delenv("CONFORMANCE_TRACES", raising=False)
    monkeypatch.setenv("VERIFY_BOUNDS", json.dumps({"conformance_traces": 10000, "code_mutant_traces": 500}))
    assert code_mutants.traces() == "500"
    monkeypatch.setenv("VERIFY_BOUNDS", json.dumps({"conformance_traces": 10000}))
    assert code_mutants.traces() == "10000"
    monkeypatch.setenv("CONFORMANCE_TRACES", "7")
    assert code_mutants.traces() == "7"


def test_report_lists_each_survivor_and_the_counts(tmp_path):
    report = code_mutants.slice_report(
        "control-api", {"caught": ["c"], "missed": ["m1", "m2"], "timeout": [], "unviable": ["u"]},
        failing=["m2"], allowed=[("m1", "why")])
    assert report["counts"] == {"caught": 1, "missed": 2, "timeout": 0, "unviable": 1}
    assert report["failing"] == ["m2"]
    assert report["allowed"] == [{"mutant": "m1", "reason": "why"}]


def test_main_exits_3_on_a_scope_error(tmp_path, monkeypatch, capsys):
    cfg = tmp_path / "code.yaml"
    cfg.write_text(json.dumps(config()), encoding="utf-8")
    monkeypatch.setattr(code_mutants, "rust_code_files", lambda _: {"services/control-api/internal/x.rs"})
    assert code_mutants.main(["--config", str(cfg), "--results-dir", str(tmp_path)]) == 3
    assert "services/control-api/internal/x.rs" in capsys.readouterr().out


def fake_run(outcome_lines, rc=2):
    def run(slice_cfg, out_dir, env, log):
        write_outcomes(out_dir, **outcome_lines)
        return rc
    return run


def scope_ok(monkeypatch):
    monkeypatch.setattr(code_mutants, "rust_code_files", lambda _: {"services/control-api/internal/store/mod.rs"})
    monkeypatch.setattr(code_mutants.shutil, "which", lambda tool: f"/bin/{tool}")


def test_main_exits_1_on_a_survivor_and_writes_the_report(tmp_path, monkeypatch, capsys):
    cfg = tmp_path / "code.yaml"
    cfg.write_text(json.dumps(config()), encoding="utf-8")
    scope_ok(monkeypatch)
    monkeypatch.setattr(code_mutants, "run_slice", fake_run({"missed": ["internal/store/mod.rs:1:1: replace f with ()"]}))
    assert code_mutants.main(["--config", str(cfg), "--results-dir", str(tmp_path)]) == 1
    out = capsys.readouterr().out
    assert "SURVIVED internal/store/mod.rs:1:1: replace f with ()" in out
    report = json.loads((tmp_path / "code-mutants-report.json").read_text(encoding="utf-8"))
    assert report["slices"][0]["failing"] == ["internal/store/mod.rs:1:1: replace f with ()"]


def test_main_exits_0_when_each_mutant_is_killed_or_allowed(tmp_path, monkeypatch):
    cfg = tmp_path / "code.yaml"
    cfg.write_text(json.dumps(config(allow=[{"mutant": "replace f", "reason": "equivalent"}])), encoding="utf-8")
    scope_ok(monkeypatch)
    monkeypatch.setattr(code_mutants, "run_slice", fake_run(
        {"caught": ["internal/store/mod.rs:2:1: replace g with ()"],
         "missed": ["internal/store/mod.rs:1:1: replace f with ()"]}))
    assert code_mutants.main(["--config", str(cfg), "--results-dir", str(tmp_path)]) == 0


def test_main_exits_3_when_the_baseline_fails(tmp_path, monkeypatch, capsys):
    cfg = tmp_path / "code.yaml"
    cfg.write_text(json.dumps(config()), encoding="utf-8")
    scope_ok(monkeypatch)
    monkeypatch.setattr(code_mutants, "run_slice", fake_run({}, rc=4))
    assert code_mutants.main(["--config", str(cfg), "--results-dir", str(tmp_path)]) == 3
    assert "baseline" in capsys.readouterr().out


def test_main_exits_3_without_cargo_mutants(tmp_path, monkeypatch):
    cfg = tmp_path / "code.yaml"
    cfg.write_text(json.dumps(config()), encoding="utf-8")
    monkeypatch.setattr(code_mutants, "rust_code_files", lambda _: {"services/control-api/internal/store/mod.rs"})
    monkeypatch.setattr(code_mutants.shutil, "which", lambda tool: None)
    assert code_mutants.main(["--config", str(cfg), "--results-dir", str(tmp_path)]) == 3


def test_only_runs_one_slice(tmp_path, monkeypatch):
    cfg = tmp_path / "code.yaml"
    two = config()
    two["slices"].append(dict(two["slices"][0], slice="agent-runtime", files=["internal/workflows/run.rs"]))
    cfg.write_text(json.dumps(two), encoding="utf-8")
    monkeypatch.setattr(code_mutants, "rust_code_files", lambda _: {
        "services/control-api/internal/store/mod.rs", "services/agent-runtime/internal/workflows/run.rs"})
    monkeypatch.setattr(code_mutants.shutil, "which", lambda tool: f"/bin/{tool}")
    ran = []
    def run(slice_cfg, out_dir, env, log):
        ran.append(slice_cfg["slice"])
        return fake_run({})(slice_cfg, out_dir, env, log)
    monkeypatch.setattr(code_mutants, "run_slice", run)
    assert code_mutants.main(["--config", str(cfg), "--results-dir", str(tmp_path), "--only", "agent-runtime"]) == 0
    assert ran == ["agent-runtime"]
    # A weekly part runs one slice: its report has the slice name.
    report = json.loads((tmp_path / "code-mutants-report-agent-runtime.json").read_text(encoding="utf-8"))
    assert [s["slice"] for s in report["slices"]] == ["agent-runtime"]
    assert not (tmp_path / "code-mutants-report.json").exists()


def test_reconciler_is_mutated_with_the_run_store_driver():
    """T101 (SC-003): the run store driver runs reconcile_once (T079), so reconcile.rs is mutated, not excluded."""
    cfg = code_mutants.load_config(code_mutants.CONFIG)
    control = next(s for s in cfg["slices"] if s["slice"] == "control-api")
    assert "internal/reconcile.rs" in control["files"]
    assert "reconcile_once" in control["examine"] and "end_if_closed" in control["examine"]
    # T101 follow-up (owner decision 2026-12-12): the driver checks the ReconcileReport counts, so the counter
    # mutants are examined: no exclusion of reconcile.rs mutants, and no allow entry for them.
    import re
    counter = "internal/reconcile.rs:80:34: replace += with *= in reconcile_once"
    assert re.search(control["examine"], "in reconcile_once")
    assert not control.get("exclude") or not re.search(control["exclude"], counter)
    assert not any(re.search(a["mutant"], code_mutants.without_location(counter)) for a in control.get("allow") or [])
    assert all(e["file"] != "services/control-api/internal/reconcile.rs" for e in cfg.get("excluded") or [])
