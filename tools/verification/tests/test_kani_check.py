"""Tests of the Kani runner (T041, FR-015, FR-016a). They need no Kani: they check the configuration and the output filter."""

import re
from pathlib import Path

import pytest

import kani_check

ROOT = Path(__file__).resolve().parents[3]
SK = "sk-" + "ant-"


def test_the_configuration_loads_and_each_mutant_names_a_harness_of_its_check():
    checks = kani_check.load_checks()
    mutants = kani_check.load_mutants(checks)
    assert set(checks) == {
        "kani-redact", "kani-is-sensitive-field", "kani-sanitize-reason",
        "kani-token-validation", "kani-header-extraction", "kani-token-format",
    }
    # Each check that runs has at least one mutant (FR-015). The mutants of a blocked check are in
    # mutants/exhaustive.yaml, with the test that replaces it (test_exhaustive_check.py).
    runnable = {cid for cid, c in checks.items() if not c.get("blocked")}
    assert {m["check"] for m in mutants.values()} == runnable


def test_each_harness_is_a_kani_proof_in_its_slice():
    for check in kani_check.load_checks().values():
        sources = "\n".join(p.read_text(encoding="utf-8") for p in (ROOT / check["slice"]).rglob("*.rs")
                            if "target" not in p.parts)
        for h in check["harnesses"]:
            name = h["name"].rsplit("::", 1)[-1]
            # A harness is a `#[kani::proof]` fn, or a `name: b"..."` entry of the `casing_harness!` macro.
            assert re.search(rf"#\[kani::proof\]\s*(#\[[^\]]*\]\s*)*fn {name}\(", sources) or re.search(
                rf"^\s*{name}: b\"", sources, re.MULTILINE), h["name"]


def test_each_bound_key_is_in_both_profiles():
    import yaml
    profiles = yaml.safe_load((kani_check.BOUNDS_FILE).read_text(encoding="utf-8"))["profiles"]
    for check in kani_check.load_checks().values():
        assert check["bound"] in profiles["pr"]["kani_input_bytes"]
        assert profiles["full"]["kani_input_bytes"][check["bound"]] >= profiles["pr"]["kani_input_bytes"][check["bound"]]


@pytest.mark.parametrize("spec,n,expected", [(6, 12, 6), ("n", 12, 12), ("n+2", 12, 14), ("n*3+4", 8, 28)])
def test_unwind_formula(spec, n, expected):
    assert kani_check.unwind_of(spec, n) == expected


def test_a_failing_input_is_printed_as_hex_never_as_text():
    marker = list(SK.encode())
    output = "\n".join([
        "Check 1: proofs::redact_keeps_no_secret_word.assertion.1",
        "\t - Status: FAILURE",
        "Concrete playback unit test for `proofs::redact_keeps_no_secret_word`:",
        "```",
        "#[test]",
        "fn kani_concrete_playback_redact_keeps_no_secret_word_1() {",
        "    let concrete_vals: Vec<Vec<u8>> = vec![",
        f"        // {SK!r}",
        f"        vec![{', '.join(map(str, marker))}],",
        "    ];",
        "}",
        "```",
        "VERIFICATION:- FAILED",
    ])
    shown, inputs = kani_check.safe_output(output)
    text = "\n".join(shown + inputs)
    assert SK not in text
    assert inputs == ["".join(f"\\x{b:02x}" for b in SK.encode())]
    assert any("FAILED" in s for s in shown)


def test_a_mutant_without_its_cfg_in_the_file_is_a_usage_error(tmp_path, monkeypatch):
    bad = tmp_path / "kani.yaml"
    bad.write_text(
        "mutants:\n  - id: not-in-code\n    check: kani-redact\n"
        "    harness: proofs::redact_keeps_no_secret_word\n    file: libs/telemetry/src/lib.rs\n",
        encoding="utf-8",
    )
    monkeypatch.setattr(kani_check, "MUTANTS_FILE", bad)
    with pytest.raises(kani_check.UsageError):
        kani_check.load_mutants(kani_check.load_checks())


def test_the_taskfile_runs_each_check_that_is_not_blocked():
    import yaml
    taskfile = yaml.safe_load((kani_check.TOOL_DIR / "Taskfile.yml").read_text(encoding="utf-8"))
    listed = set(taskfile["vars"]["KANI_CHECKS"].split())
    runnable = {cid for cid, c in kani_check.load_checks().items() if not c.get("blocked")}
    assert listed == runnable


def test_a_blocked_check_is_not_run(capsys):
    checks = kani_check.load_checks()
    assert kani_check.cmd_check(checks["kani-redact"]) == 3
    assert "blocked" in capsys.readouterr().out


def test_only_a_failed_property_kills_a_mutant():
    assert kani_check.killed_by_a_property(["Failed Checks: assertion failed: !has_marker(rest)"])
    assert not kani_check.killed_by_a_property(["Failed Checks: unwinding assertion loop 0"])
    # The memory limit: Kani reports a failed verification with no failed check.
    assert not kani_check.killed_by_a_property(["VERIFICATION:- FAILED"])


# SC-004 (CI run 48952063583): the Kani mutants run in PR parts; `mutants --part <group>` runs one part only.
def test_each_mutant_names_its_pr_part():
    for m in kani_check.load_mutants(kani_check.load_checks()).values():
        assert re.fullmatch(r"[a-z0-9-]+", str(m.get("part", ""))), m["id"]


def test_mutants_of_one_part_run_only_that_part(monkeypatch, capsys):
    mutants = kani_check.load_mutants(kani_check.load_checks())
    group = next(iter(mutants.values()))["part"]
    ran = []
    monkeypatch.setattr(kani_check, "cmd_mutant", lambda m, check: ran.append(m["id"]) or 0)
    assert kani_check.main(["mutants", "--part", group]) == 0
    assert ran == [mid for mid, m in mutants.items() if m["part"] == group]
    assert f"kani mutants (part {group}): {len(ran)} killed" in capsys.readouterr().out
    ran.clear()
    assert kani_check.main(["mutants"]) == 0
    assert ran == list(mutants)


def test_an_unknown_part_is_a_usage_error(monkeypatch):
    monkeypatch.setattr(kani_check, "cmd_mutant", lambda m, check: pytest.fail("no mutant may run"))
    assert kani_check.main(["mutants", "--part", "no-such-part"]) == 3
