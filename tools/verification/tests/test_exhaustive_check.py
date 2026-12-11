"""Tests of the bounded exhaustive test runner (spec 002, FR-007, FR-015, FR-016a). They need no cargo:
they check the configuration, the environment of a run, and the mutant result rule."""

import re
from pathlib import Path

import pytest
import yaml

import exhaustive_check
import kani_check

ROOT = Path(__file__).resolve().parents[3]


def test_the_configuration_loads_and_each_check_has_a_mutant():
    checks = exhaustive_check.load_checks()
    mutants = exhaustive_check.load_mutants(checks)
    assert set(checks) == {"exhaustive-redact", "exhaustive-sanitize-reason", "exhaustive-token-format"}
    # Each check has at least one mutant (FR-015).
    assert {m["check"] for m in mutants.values()} == set(checks)


def test_each_test_is_a_unit_test_in_its_slice():
    for check in exhaustive_check.load_checks().values():
        sources = "\n".join(p.read_text(encoding="utf-8") for p in (ROOT / check["slice"]).rglob("*.rs")
                            if "target" not in p.parts)
        name = check["test"].rsplit("::", 1)[-1]
        assert re.search(rf"#\[test\]\s*(#\[[^\]]*\]\s*)*fn {name}\(", sources), check["test"]


def test_each_bound_key_is_in_both_profiles():
    profiles = yaml.safe_load(exhaustive_check.BOUNDS_FILE.read_text(encoding="utf-8"))["profiles"]
    for check in exhaustive_check.load_checks().values():
        pr = profiles["pr"]["exhaustive_length"][check["bound"]]
        assert profiles["full"]["exhaustive_length"][check["bound"]] > pr


def test_each_blocked_kani_check_is_replaced_by_an_exhaustive_check():
    checks = exhaustive_check.load_checks()
    for kani in kani_check.load_checks().values():
        if kani.get("blocked"):
            assert kani.get("replaced_by") in checks, kani["id"]


def test_mutant_ids_are_not_also_kani_mutants():
    kani = kani_check.load_mutants(kani_check.load_checks())
    ours = exhaustive_check.load_mutants(exhaustive_check.load_checks())
    assert not set(kani) & set(ours)


def test_a_mutant_without_its_cfg_in_the_file_is_a_usage_error(tmp_path, monkeypatch):
    bad = tmp_path / "exhaustive.yaml"
    bad.write_text(
        "mutants:\n  - id: not-in-code\n    property: P-FN-01\n    check: exhaustive-redact\n"
        "    file: libs/telemetry/src/lib.rs\n",
        encoding="utf-8",
    )
    monkeypatch.setattr(exhaustive_check, "MUTANTS_FILE", bad)
    with pytest.raises(exhaustive_check.UsageError):
        exhaustive_check.load_mutants(exhaustive_check.load_checks())


def test_the_taskfile_runs_each_check():
    taskfile = yaml.safe_load((exhaustive_check.TOOL_DIR / "Taskfile.yml").read_text(encoding="utf-8"))
    assert set(taskfile["vars"]["EXHAUSTIVE_CHECKS"].split()) == set(exhaustive_check.load_checks())


def test_the_bound_reaches_the_test_as_an_environment_variable(monkeypatch):
    monkeypatch.setenv("VERIFY_BOUNDS", '{"exhaustive_length": {"redact": 6, "token_format": 3}}')
    env = exhaustive_check.build_env(exhaustive_check.lengths())
    assert env["EXHAUSTIVE_LENGTH_REDACT"] == "6"
    assert env["EXHAUSTIVE_LENGTH_TOKEN_FORMAT"] == "3"
    assert env["SQLX_OFFLINE"] == "true"
    monkeypatch.setenv("VERIFY_BOUNDS", '{"exhaustive_length": {"redact": 0}}')
    with pytest.raises(exhaustive_check.UsageError):
        exhaustive_check.lengths()


def test_the_mutant_rustc_command_sets_only_the_crate_cfg():
    cmd = exhaustive_check.mutant_build_command("redact-no-sk-ant")
    assert cmd[:3] == ["cargo", "rustc", "--lib"]
    assert cmd[-2:] == ["--cfg", 'kani_mutant="redact-no-sk-ant"']


@pytest.mark.parametrize(
    "built, code, output, expected",
    [
        (True, 101, "thread 'x' panicked at src/exhaustive.rs:1:1:\nredact kept a marker", "killed"),
        (True, 0, "test result: ok. 1 passed", "survived"),
        (False, 101, "error[E0425]: cannot find value", "does-not-apply"),
        # A crash without a failed assertion (e.g. a signal) is no proof that the test sees the defect.
        (True, -9, "", "not-killed"),
    ],
)
def test_mutant_result(built, code, output, expected):
    assert exhaustive_check.mutant_result(built, code, output) == expected


def test_the_panic_message_is_shown_and_build_noise_is_not():
    out = "\n".join([
        "   Compiling telemetry v0.2.2",
        "running 1 test",
        "thread 'exhaustive::t' (97035) panicked at src/exhaustive.rs:113:13:",
        "redact kept a marker at byte 0; input (escaped hex): \\x73",
        "test result: FAILED. 0 passed; 1 failed",
    ])
    assert exhaustive_check.shown(out) == out.splitlines()[2:]
