"""Tests of the common check runner (T010; contracts/check-cli.md "Output", "Exit codes")."""

import json
import re
import subprocess
import sys
import time
from pathlib import Path

import pytest
import yaml

import run_check

TOOL_DIR = Path(__file__).resolve().parent.parent
LINE_RE = re.compile(r"^(?P<id>\S+) (?P<status>pass|fail|timeout|not_run) (?P<dur>\d+\.\d+s) (?P<bounds>\S+) seed=(?P<seed>\d+)")

BOUNDS = {
    "profiles": {
        "pr": {
            "runs": 3, "run_limit": 2, "worker_restarts": 2, "retries_per_step": 2,
            "kani_input_bytes": {"redact": 12}, "conformance_traces": 1000,
            "time_budget": {"total": "10m", "default": "2m", "slow-check": "1s"},
        },
        "full": {
            "runs": 6, "run_limit": 4, "worker_restarts": 4, "retries_per_step": 4,
            "kani_input_bytes": {"redact": 20}, "conformance_traces": 10000,
            "time_budget": {"total": "2h", "default": "30m"},
        },
    }
}


@pytest.fixture
def env(tmp_path):
    bounds = tmp_path / "bounds.yaml"
    bounds.write_text(yaml.safe_dump(BOUNDS), encoding="utf-8")
    ci = tmp_path / "ci.yml"
    ci.write_text("env:\n  QUINT_VERSION: 0.35.0\n  KANI_VERSION: 0.68.0\n", encoding="utf-8")
    return tmp_path


def run(env, *args, check_id="demo-check", kind="model_safety", profile="pr", extra_env=None):
    cmd = [
        sys.executable, str(TOOL_DIR / "run_check.py"),
        "--id", check_id, "--kind", kind, "--task", "task verify:demo", "--profile", profile,
        "--bounds-file", str(env / "bounds.yaml"), "--results-dir", str(env / "results"),
        "--ci-yml", str(env / "ci.yml"), *args,
    ]
    import os
    e = {k: v for k, v in os.environ.items() if k != "QUINT_SEED"}
    e.update(extra_env or {})
    return subprocess.run(cmd, capture_output=True, text=True, env=e, check=False, timeout=60)


def result(env, check_id="demo-check"):
    return json.loads((env / "results" / f"{check_id}.json").read_text(encoding="utf-8"))


def py(code):
    return ["--", sys.executable, "-c", code]


def test_pass_prints_one_line_and_writes_one_result(env):
    out = run(env, "--seed", "7", *py("print('checked')"))
    assert out.returncode == 0
    lines = out.stdout.strip().splitlines()
    assert len(lines) == 1, out.stdout
    m = LINE_RE.match(lines[0])
    assert m and m["id"] == "demo-check" and m["status"] == "pass" and m["seed"] == "7"
    assert m["bounds"].startswith("pr:runs=3")
    files = sorted(p.name for p in (env / "results").glob("*.json"))
    assert files == ["demo-check.json"]
    r = result(env)
    assert r["status"] == "pass" and r["category"] == "property"
    assert r["id"] == "demo-check" and r["kind"] == "model_safety" and r["task"] == "task verify:demo"
    assert r["profile"] == "pr" and r["seed"] == 7
    assert r["bounds"]["runs"] == 3
    assert r["tool_versions"] == {"QUINT_VERSION": "0.35.0", "KANI_VERSION": "0.68.0"}
    assert r["budget_seconds"] == 120


def test_property_failure_exits_1_and_shows_output(env):
    out = run(env, *py("import sys; print('counterexample: step 3'); sys.exit(1)"))
    assert out.returncode == 1
    assert LINE_RE.match(out.stdout.splitlines()[0])["status"] == "fail"
    assert "counterexample: step 3" in out.stdout
    r = result(env)
    assert r["status"] == "fail" and r["category"] == "property" and r["child_exit_code"] == 1


def test_other_nonzero_exit_is_a_failure(env):
    out = run(env, *py("import sys; sys.exit(101)"))
    assert out.returncode == 1
    assert result(env)["status"] == "fail"


def test_timeout_exits_2_as_environment_result(env):
    start = time.monotonic()
    out = run(env, *py("import time; time.sleep(30)"), check_id="slow-check")
    assert time.monotonic() - start < 20
    assert out.returncode == 2
    assert LINE_RE.match(out.stdout.splitlines()[0])["status"] == "timeout"
    r = result(env, "slow-check")
    assert r["status"] == "timeout" and r["category"] == "environment"
    assert r["budget_seconds"] == 1


def test_budget_option_overrides_bounds(env):
    out = run(env, "--budget", "1s", *py("import time; time.sleep(30)"))
    assert out.returncode == 2


def test_seed_is_passed_to_the_check_and_recorded(env):
    out = run(env, *py("import os; print('seed', os.environ['QUINT_SEED'])"), extra_env={"QUINT_SEED": "4242"})
    assert out.returncode == 0
    assert result(env)["seed"] == 4242
    assert "seed 4242" in (env / "results" / "demo-check.log").read_text(encoding="utf-8")


def test_random_seed_is_recorded(env):
    out = run(env, *py("pass"))
    seed = int(LINE_RE.match(out.stdout)["seed"])
    assert result(env)["seed"] == seed


def test_check_gets_profile_and_bounds(env):
    code = "import os, json; b = json.loads(os.environ['VERIFY_BOUNDS']); print(os.environ['VERIFY_PROFILE'], b['runs'])"
    out = run(env, *py(code), profile="full")
    assert out.returncode == 0
    assert "full 6" in (env / "results" / "demo-check.log").read_text(encoding="utf-8")


def test_verify_bin_is_first_on_the_check_path(env):
    """Task ignores a PATH in `env:`, so the Taskfile sets VERIFY_BIN (the cache bin of setup.sh)."""
    bin_dir = env / "bin"
    bin_dir.mkdir()
    tool = bin_dir / "pinned-tool"
    tool.write_text("#!/bin/sh\necho pinned\n", encoding="utf-8")
    tool.chmod(0o755)
    out = run(env, "--", "pinned-tool", extra_env={"VERIFY_BIN": str(bin_dir)})
    assert out.returncode == 0
    assert "pinned" in (env / "results" / "demo-check.log").read_text(encoding="utf-8")


def test_not_run_with_reason_exits_3(env):
    out = run(env, "--not-run", "environment test is undeployed", kind="invariant_probe", profile="runtime")
    assert out.returncode == 3
    assert LINE_RE.match(out.stdout)["status"] == "not_run"
    r = result(env)
    assert r["status"] == "not_run" and r["reason"] == "environment test is undeployed"
    assert r["category"] == "environment"


def test_environment_error_of_the_check_is_not_run(env):
    out = run(env, *py("import sys; sys.exit(3)"))
    assert out.returncode == 3
    r = result(env)
    assert r["status"] == "not_run" and "exit 3" in r["reason"]


def test_missing_command_is_not_run(env):
    out = run(env, "--", "no-such-tool-for-verify")
    assert out.returncode == 3
    assert "not found" in result(env)["reason"]


def test_secret_in_output_fails_and_is_not_shown(env):
    out = run(env, *py("print('token rtk_' + 'abcdef'); import sys; sys.exit(1)"))
    assert out.returncode == 1
    assert "rtk_" not in out.stdout and "rtk_" not in out.stderr
    r = result(env)
    assert r["status"] == "fail" and "secret marker" in r["reason"]
    assert r["log"] is None
    assert not (env / "results" / "demo-check.log").exists()
    assert "rtk_" not in (env / "results" / "demo-check.json").read_text(encoding="utf-8")


def test_secret_in_passing_output_also_fails(env):
    out = run(env, *py("print('sk-' + 'ant-x')"))
    assert out.returncode == 1
    assert result(env)["status"] == "fail"


def test_counterexample_path_is_recorded(env):
    cex = env / "cex.itf.json"
    out = run(env, "--counterexample", str(cex), *py(f"open({str(cex)!r}, 'w').write('{{}}'); import sys; sys.exit(1)"))
    assert out.returncode == 1
    assert result(env)["counterexample"] == str(cex)


@pytest.mark.parametrize(
    "args",
    [
        ["--", sys.executable, "-c", "pass"],  # with a bad profile below
    ],
)
def test_usage_errors_exit_3(env, args):
    assert run(env, *args, profile="staging").returncode == 3
    assert run(env, *args, kind="smoke").returncode == 3
    assert run(env, profile="pr").returncode == 3  # no command and no --not-run
    assert run(env, *args, profile="runtime").returncode == 3  # runtime needs --budget


def test_bad_bounds_file_exits_3(env):
    bad = yaml.safe_load(yaml.safe_dump(BOUNDS))
    bad["profiles"]["full"]["runs"] = 5  # not double of pr
    (env / "bounds.yaml").write_text(yaml.safe_dump(bad), encoding="utf-8")
    out = run(env, *py("pass"))
    assert out.returncode == 3
    assert "runs" in out.stderr


def test_parse_duration():
    assert run_check.parse_duration("90s") == 90
    assert run_check.parse_duration("2m") == 120
    assert run_check.parse_duration("2h") == 7200
    with pytest.raises(ValueError):
        run_check.parse_duration("2 minutes")


def test_committed_bounds_file_is_valid():
    bounds = run_check.load_bounds(TOOL_DIR / "bounds.yaml")
    assert bounds["pr"]["runs"] == 3 and bounds["full"]["runs"] == 6
    assert run_check.parse_duration(bounds["pr"]["time_budget"]["total"]) <= 600
    assert run_check.parse_duration(bounds["full"]["time_budget"]["total"]) <= 7200


@pytest.mark.parametrize(
    "path, value",
    [
        (("pr", "runs"), 2),  # below the FR-012a minimum
        (("full", "retries_per_step"), 3),  # below double of pr
        (("pr", "conformance_traces"), 999),  # SC-003
        (("full", "conformance_traces"), 9999),
        (("full", "kani_input_bytes", "redact"), 8),  # below pr
    ],
)
def test_bounds_rules(env, path, value):
    bad = yaml.safe_load(yaml.safe_dump(BOUNDS))
    node = bad["profiles"]
    for key in path[:-1]:
        node = node[key]
    node[path[-1]] = value
    p = env / "bad.yaml"
    p.write_text(yaml.safe_dump(bad), encoding="utf-8")
    with pytest.raises(run_check.UsageError):
        run_check.load_bounds(p)
