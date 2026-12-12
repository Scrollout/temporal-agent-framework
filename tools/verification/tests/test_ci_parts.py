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


# SC-004 (CI run 48952063583): the four cold release builds in one job took more than its 10 min; the third build
# was still running at 600 s. So each release build is its own PR part (one CI job), as the conformance slices are.
RELEASE_SLICES = {"control-api", "agent-runtime", "credential-broker", "cli"}


def release_builds():
    """The slice names (directory base names) of the `builds` list of release_clean.sh."""
    text = (TOOL_DIR / "release_clean.sh").read_text(encoding="utf-8")
    block = re.search(r"^builds=\(\n(.*?)^\)", text, re.MULTILINE | re.DOTALL)[1]
    return [Path(line.split()[0].strip('"')).name for line in block.splitlines() if line.strip()]


def test_release_clean_is_a_pr_part():
    """T077, FR-015a: CI shows that no release build contains a seeded defect: each release build in a part."""
    assert "release-clean" not in matrix()
    assert "ci-release-clean" not in tasks()
    assert sorted(release_builds()) == sorted(RELEASE_SLICES)
    for slice_ in RELEASE_SLICES:
        part = f"release-clean-{slice_}"
        assert matrix()[part]["rust"] is True, part
        assert set(matrix()[part]["tools"].split()) == {"python", "crates"}, part
        part_vars = tasks()[f"ci-{part}"]["cmds"][0]["vars"]
        assert part_vars["TASKS"].split() == ["release-clean"], part
        assert part_vars["SLICE"] == slice_, part


# SC-004 (CI run 48952063583): the five Kani mutants in one job hit the check budget of 480 s after four of them.
# Each mutant builds its slice with Kani in its own target directory (a cold build each). So the mutants run in
# PR parts: mutants/kani.yaml gives the part of each mutant, and each mutant runs in exactly one part.
def kani_mutant_groups():
    data = yaml.safe_load((TOOL_DIR / "mutants" / "kani.yaml").read_text(encoding="utf-8"))
    return {m["id"]: m.get("part") for m in data["mutants"]}


def test_each_kani_mutant_runs_in_one_pr_part():
    assert "kani-mutants" not in matrix()
    assert "ci-kani-mutants" not in tasks()
    groups = kani_mutant_groups()
    assert all(isinstance(g, str) and re.fullmatch(r"[a-z0-9-]+", g) for g in groups.values()), groups
    parts = {p for p in matrix() if p.startswith("kani-mutants-")}
    assert parts == {f"kani-mutants-{g}" for g in groups.values()}
    for group in set(groups.values()):
        part = f"kani-mutants-{group}"
        assert matrix()[part]["rust"] is True, part
        assert set(matrix()[part]["tools"].split()) == {"python", "kani", "crates"}, part
        part_vars = tasks()[f"ci-{part}"]["cmds"][0]["vars"]
        assert part_vars["TASKS"].split() == ["kani-mutants"], part
        assert part_vars["GROUP"] == group, part


def test_the_part_task_passes_the_group_to_each_task():
    assert "GROUP={{.GROUP}}" in tasks()["part"]["cmd"]


def test_each_split_check_has_its_own_budget_within_its_part():
    """The split checks run as kani-mutants-<group> and release-clean-<slice>; each budget fits its part."""
    pr = run_check.load_bounds(TOOL_DIR / "bounds.yaml")["pr"]
    checks = [f"kani-mutants-{g}" for g in set(kani_mutant_groups().values())]
    checks += [f"release-clean-{s}" for s in RELEASE_SLICES]
    checks += [f"code-defects-{s}" for s in code_defect_slices()]
    for check in checks:
        assert check in pr["time_budget"], check
        assert (run_check.parse_duration(pr["time_budget"][check])
                <= run_check.parse_duration(pr["part_budget"][check])), check
    kani_mutants = tasks()["kani-mutants"]["cmd"]
    assert "--id kani-mutants{{if .GROUP}}-{{.GROUP}}{{end}}" in kani_mutants
    assert "kani_check.py mutants{{if .GROUP}} --part {{.GROUP}}{{end}}" in kani_mutants
    release_clean = tasks()["release-clean"]["cmd"]
    assert "--id release-clean{{if .SLICE}}-{{.SLICE}}{{end}}" in release_clean
    assert "release_clean.sh{{if .SLICE}} --only {{.SLICE}}{{end}}" in release_clean

    code_defects = tasks()["code-defects"]["cmd"]
    assert "--id code-defects{{if .SLICE}}-{{.SLICE}}{{end}}" in code_defects
    assert "code_defects.py{{if .SLICE}} --only {{.SLICE}}{{end}}" in code_defects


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


# SC-004 (CI run 48966676998, job 150607950539): the six seeded code defects in one job hit the 600 s part budget
# after five of them; each slice is a cold build of its conformance test. So each slice of code-mutants/ is its own
# PR part (one CI job), as the conformance slices are. Each defect still runs on each PR.
def code_defect_slices():
    return {p.parent.name for p in (TOOL_DIR / "code-mutants").glob("*/*.patch")}


def test_each_code_defect_slice_is_its_own_pr_part():
    assert "code-defects" not in matrix()
    assert "ci-code-defects" not in tasks()
    assert code_defect_slices() == set(CONFORMANCE_SLICES)
    assert {p for p in matrix() if p.startswith("code-defects")} == {f"code-defects-{s}" for s in code_defect_slices()}
    for slice_ in code_defect_slices():
        part = f"code-defects-{slice_}"
        assert matrix()[part]["rust"] is True, part
        assert set(matrix()[part]["tools"].split()) == {"python", "quint", "crates", CONFORMANCE_SLICES[slice_]}, part
        part_vars = tasks()[f"ci-{part}"]["cmds"][0]["vars"]
        assert part_vars["TASKS"].split() == ["code-defects"], part
        assert part_vars["SLICE"] == slice_, part


def test_the_code_defects_task_checks_only_the_tool_of_its_slice():
    """A part installs only the tools of its slice (temporal or postgres): `setup.sh check` asks for that one."""
    task = tasks()["code-defects"]
    assert "VERIFY_TOOLS='quint crates {{.NEED}}' ./setup.sh check" in task["cmd"]
    assert task["vars"]["NEED"] == tasks()["code-mutants"]["vars"]["NEED"]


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


# release_clean.sh --only <slice>: one release build of the `builds` list (one PR part each, SC-004).
FAKE_RELEASE_CARGO = """#!/usr/bin/env bash
# fake cargo: records the --bin of each build and writes a clean binary into CARGO_TARGET_DIR/release.
while [ $# -gt 0 ]; do [ "$1" = --bin ] && bin=$2; shift; done
echo "$bin" >> "$FAKE_LOG"
mkdir -p "$CARGO_TARGET_DIR/release" && echo "clean binary" > "$CARGO_TARGET_DIR/release/$bin"
"""


def run_release_clean(tmp_path, *args):
    fake = tmp_path / "fakebin"
    fake.mkdir(exist_ok=True)
    (fake / "cargo").write_text(FAKE_RELEASE_CARGO)
    (fake / "cargo").chmod(0o755)
    env = {**os.environ, "PATH": f"{fake}{os.pathsep}{os.environ['PATH']}", "FAKE_LOG": str(tmp_path / "log"),
           "CARGO_TARGET_DIR": str(tmp_path / "target")}
    env.pop("RUSTFLAGS", None)
    r = subprocess.run([str(TOOL_DIR / "release_clean.sh"), *args], capture_output=True, text=True, env=env,
                       timeout=60, check=False)
    log = tmp_path / "log"
    return r, (log.read_text().split() if log.exists() else [])


def test_release_clean_only_builds_one_slice(tmp_path):
    r, built = run_release_clean(tmp_path, "--only", "credential-broker")
    assert r.returncode == 0, r.stdout + r.stderr
    assert built == ["credential-broker"]
    assert "clean " in r.stdout


def test_release_clean_without_only_builds_each_slice(tmp_path):
    r, built = run_release_clean(tmp_path)
    assert r.returncode == 0, r.stdout + r.stderr
    assert built == ["control-api", "worker", "credential-broker", "cli"]


def test_release_clean_with_an_unknown_slice_exits_3(tmp_path):
    r, built = run_release_clean(tmp_path, "--only", "no-such-slice")
    assert r.returncode == 3 and built == []
    assert "no-such-slice" in r.stderr
