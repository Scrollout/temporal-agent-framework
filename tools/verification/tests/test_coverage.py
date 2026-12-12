"""Tests of the coverage check (T006; data-model.md "Property", FR-010, FR-021)."""

import copy
import subprocess
import sys
from pathlib import Path

import pytest
import yaml

import coverage

TOOL_DIR = Path(__file__).resolve().parent.parent

README = """# Verification

<!-- levels-table:start -->
| Level | Proofs (`model_safety`, `model_liveness`, `function_proof`, `bounded_test`) | Mutants (`mutation`) | Conformance (`conformance`) | History validation (`history_trace`) | Invariant probes (`invariant_probe`) | Dependency health (`dependency_health`) | Synthetic runs |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `local` | PR bounds | model + Kani | yes | committed histories | — | — | — |
| `pr` | PR bounds | model + Kani | yes | committed histories | — | — | — |
| `weekly` | full bounds | model + Kani + code | yes | committed histories | — | — | — |
| `dev` | inherited (digest → commit) | — | — | exported e2e histories | yes | yes | yes |
| `test` | inherited | — | — | exported eval histories | yes | yes | yes |
| `prod` | inherited + weekly gate | — | — | — | **yes, light only** | yes | **no** |
<!-- levels-table:end -->
"""

VALID = {
    "checks": [
        {
            "id": "quint-safety-run-store",
            "kind": "model_safety",
            "task": "task verify:model",
            "properties": ["P-RUN-01"],
        },
        {
            "id": "probe-control-api",
            "kind": "invariant_probe",
            "task": "task verify:probe",
            "properties": ["P-RUN-01"],
        },
    ],
    "properties": [
        {
            "id": "P-RUN-01",
            "statement": "A final state never changes.",
            "kind": "safety",
            "source": "specs/001-tracer-bullet/data-model.md#state-transitions",
            "checks": ["quint-safety-run-store", "probe-control-api"],
            "code": ["services/control-api/queries/runs/set_final_state.sql"],
            "mutants": ["tools/verification/mutants/P-RUN-01/stop-overwrites-final.qnt"],
            "bounds": {"quint-safety-run-store": "3 runs, limit 2"},
            "levels": ["pr", "weekly", "prod"],
            "status": "proved",
        }
    ],
}


@pytest.fixture
def repo(tmp_path):
    """A temp repository root with the README table and the files that VALID names."""
    (tmp_path / "README.md").write_text(README, encoding="utf-8")
    for rel in VALID["properties"][0]["code"] + VALID["properties"][0]["mutants"]:
        (tmp_path / rel).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / rel).write_text("x\n", encoding="utf-8")
    return tmp_path


def errors_of(data, root):
    table = coverage.load_levels_table(root / "README.md")
    return coverage.validate(data, table, root)


def with_property(**changes):
    data = copy.deepcopy(VALID)
    data["properties"][0].update(changes)
    return data


def test_valid_coverage_passes(repo):
    assert errors_of(VALID, repo) == []


def test_levels_table_is_parsed(repo):
    table = coverage.load_levels_table(repo / "README.md")
    assert table["pr"] >= {"model_safety", "model_liveness", "function_proof", "mutation", "conformance"}
    assert "invariant_probe" not in table["pr"]
    assert table["prod"] == {"invariant_probe", "dependency_health"}
    assert "model_safety" not in table["dev"]  # "inherited" runs no proof at the level
    assert "bounded_test" in table["pr"] and "bounded_test" not in table["prod"]


def test_bounded_status_with_a_bounded_test_passes(repo):
    """FR-007: a bounded exhaustive test where Kani does not fit; the status is `bounded`, not `proved`."""
    data = with_property(status="bounded", checks=["exhaustive-redact"], levels=["pr", "weekly"],
                         bounds={"exhaustive-redact": "5 symbols of 19; Kani does not fit"})
    data["checks"] = [{"id": "exhaustive-redact", "kind": "bounded_test", "task": "task verify:exhaustive",
                       "properties": ["P-RUN-01"]}]
    assert errors_of(data, repo) == []


def test_missing_levels_table_is_a_usage_error(tmp_path):
    (tmp_path / "README.md").write_text("# no table\n", encoding="utf-8")
    with pytest.raises(coverage.CoverageError):
        coverage.load_levels_table(tmp_path / "README.md")


@pytest.mark.parametrize(
    "field, message",
    [("checks", "no check"), ("mutants", "no mutant"), ("levels", "no level"), ("code", "no code")],
)
def test_property_without_required_field_fails(repo, field, message):
    data = with_property(**{field: []})
    if field == "checks":
        for check in data["checks"]:
            check["properties"] = []
            check["kind"] = "dependency_health"  # the only kind that may name no property
    errs = errors_of(data, repo)
    assert any("P-RUN-01" in e and message in e for e in errs), errs


def test_unknown_property_in_check_fails(repo):
    data = copy.deepcopy(VALID)
    data["checks"][0]["properties"].append("P-NOPE-99")
    errs = errors_of(data, repo)
    assert any("quint-safety-run-store" in e and "unknown property P-NOPE-99" in e for e in errs), errs


def test_unknown_check_in_property_fails(repo):
    errs = errors_of(with_property(checks=["quint-safety-run-store", "probe-control-api", "no-such-check"]), repo)
    assert any("unknown check no-such-check" in e for e in errs), errs


def test_level_not_given_to_any_check_fails(repo):
    # dev gives no model_safety (inherited) and P-RUN-01 has no probe at dev in this case.
    data = with_property(checks=["quint-safety-run-store"], levels=["pr", "dev"])
    data["checks"] = data["checks"][:1]
    errs = errors_of(data, repo)
    assert any("P-RUN-01" in e and "level dev" in e for e in errs), errs


def test_level_not_in_table_fails(repo):
    errs = errors_of(with_property(levels=["pr", "staging"]), repo)
    assert any("staging" in e for e in errs), errs


def test_cred_property_not_covered_passes(repo):
    data = copy.deepcopy(VALID)
    data["properties"].append(
        {
            "id": "P-CRED-01",
            "statement": "An agent cannot read the credential.",
            "kind": "safety",
            "source": "specs/002-formal-verification/spec.md",
            "checks": [],
            "code": [],
            "mutants": [],
            "levels": [],
            "bounds": {},
            "status": "not_covered",
        }
    )
    assert errors_of(data, repo) == []


# T113, FR-010: each property gives its bounds with their reason, one entry per bounded check of the property.
def test_property_without_bounds_fails(repo):
    data = copy.deepcopy(VALID)
    del data["properties"][0]["bounds"]
    errs = errors_of(data, repo)
    assert any("P-RUN-01" in e and "no bounds" in e for e in errs), errs


def test_property_with_empty_bounds_fails(repo):
    errs = errors_of(with_property(bounds={}), repo)
    assert any("P-RUN-01" in e and "no bounds" in e for e in errs), errs


def test_bounds_of_a_check_that_the_property_does_not_name_fail(repo):
    errs = errors_of(with_property(bounds={"quint-safety-run-store": "3 runs", "mbt-run-store": "1,000 traces"}), repo)
    assert any("P-RUN-01" in e and "bounds" in e and "mbt-run-store" in e for e in errs), errs


def test_empty_bound_text_fails(repo):
    errs = errors_of(with_property(bounds={"quint-safety-run-store": " "}), repo)
    assert any("P-RUN-01" in e and "quint-safety-run-store" in e and "reason" in e for e in errs), errs


def test_cred_property_without_bounds_field_fails(repo):
    """The P-CRED exemption allows empty bounds, not a missing field: the coverage list states each bound."""
    data = copy.deepcopy(VALID)
    data["properties"].append(
        {
            "id": "P-CRED-01", "statement": "x", "kind": "safety", "source": "s", "checks": [], "code": [],
            "mutants": [], "levels": [], "status": "not_covered",
        }
    )
    errs = errors_of(data, repo)
    assert any("P-CRED-01" in e and "no bounds" in e for e in errs), errs


def test_non_cred_property_not_covered_without_checks_fails(repo):
    data = with_property(status="not_covered", checks=[])
    data["checks"] = []
    errs = errors_of(data, repo)
    assert any("P-RUN-01" in e and "no check" in e for e in errs), errs


def test_check_and_property_must_name_each_other(repo):
    data = copy.deepcopy(VALID)
    data["checks"][1]["properties"] = []
    data["checks"][1]["kind"] = "dependency_health"
    errs = errors_of(data, repo)
    assert any("probe-control-api" in e and "P-RUN-01" in e for e in errs), errs


@pytest.mark.parametrize(
    "changes, message",
    [
        ({"id": "RUN-01"}, "id"),
        ({"kind": "progress"}, "kind"),
        ({"status": "done"}, "status"),
        ({"statement": ""}, "statement"),
        ({"source": ""}, "source"),
        ({"bounds": "12 bytes"}, "bounds"),
        ({"extra": 1}, "unknown field"),
    ],
)
def test_property_field_rules(repo, changes, message):
    errs = errors_of(with_property(**changes), repo)
    assert any(message in e for e in errs), errs


def test_duplicate_property_id_fails(repo):
    data = copy.deepcopy(VALID)
    data["properties"].append(copy.deepcopy(data["properties"][0]))
    errs = errors_of(data, repo)
    assert any("duplicate" in e for e in errs), errs


def test_missing_code_or_mutant_path_fails(repo):
    errs = errors_of(with_property(code=["services/none/missing.rs"]), repo)
    assert any("services/none/missing.rs" in e and "not found" in e for e in errs), errs


def test_unknown_check_kind_fails(repo):
    data = copy.deepcopy(VALID)
    data["checks"][0]["kind"] = "smoke"
    errs = errors_of(data, repo)
    assert any("smoke" in e for e in errs), errs


def run_cli(root, data):
    props = root / "properties.yaml"
    props.write_text(yaml.safe_dump(data, sort_keys=False), encoding="utf-8")
    return subprocess.run(
        [sys.executable, str(TOOL_DIR / "coverage.py"), "--properties", str(props),
         "--readme", str(root / "README.md"), "--root", str(root)],
        capture_output=True, text=True, check=False,
    )


def test_cli_exit_codes(repo):
    assert run_cli(repo, VALID).returncode == 0
    failed = run_cli(repo, with_property(mutants=[]))
    assert failed.returncode == 1
    assert "no mutant" in failed.stdout
    (repo / "README.md").write_text("# none\n", encoding="utf-8")
    assert run_cli(repo, VALID).returncode == 3


def test_cli_explains_not_covered_state(repo):
    data = with_property(status="not_covered", checks=[], mutants=[])
    data["checks"] = []
    out = run_cli(repo, data)
    assert out.returncode == 1
    assert "not_covered" in out.stdout


def test_committed_files_pass():
    """The committed properties.yaml and README table load and pass (User Stories 1 to 3 are done)."""
    table = coverage.load_levels_table(TOOL_DIR / "README.md")
    assert set(table) == set(coverage.LEVELS)
    data = yaml.safe_load((TOOL_DIR / "properties.yaml").read_text(encoding="utf-8"))
    ids = [p["id"] for p in data["properties"]]
    assert len(ids) == len(set(ids))
    assert coverage.validate(data, table, TOOL_DIR.parent.parent) == []


def test_committed_cred_properties_are_not_covered():
    """T087: the deferred User Story 4 properties are listed as not_covered (edge case, FR-010)."""
    data = yaml.safe_load((TOOL_DIR / "properties.yaml").read_text(encoding="utf-8"))
    cred = [p for p in data["properties"] if p["id"].startswith("P-CRED-")]
    assert cred, "no P-CRED property in properties.yaml"
    for p in cred:
        assert p["status"] == "not_covered", p["id"]
        assert p["checks"] == [] and p["mutants"] == [], p["id"]


def test_committed_audit_03_has_a_model_check_and_a_seeded_defect():
    """T095 (Constitution VII): the broker sweeper ends old pending records, so P-AUDIT-03 has a model check, a model
    mutant, and the conformance check of the sweeper; it is no longer not_covered."""
    data = yaml.safe_load((TOOL_DIR / "properties.yaml").read_text(encoding="utf-8"))
    prop = next(p for p in data["properties"] if p["id"] == "P-AUDIT-03")
    kinds = {c["id"]: c["kind"] for c in data["checks"]}
    assert "model_safety" in {kinds[c] for c in prop["checks"]}
    assert "mbt-run-tokens" in prop["checks"] and "quint-mutants" in prop["checks"]
    assert any(m.startswith("tools/verification/mutants/P-AUDIT-03/") for m in prop["mutants"])
    assert prop["status"] != "not_covered"
    assert {"pr", "weekly"} <= set(prop["levels"])
    assert "services/credential-broker/internal/sweep.rs" in prop["code"]


def test_readme_coverage_state_matches_properties():
    """The README line "Now: ..." gives the status counts of properties.yaml (Constitution VII)."""
    import re
    data = yaml.safe_load((TOOL_DIR / "properties.yaml").read_text(encoding="utf-8"))
    text = (TOOL_DIR / "README.md").read_text(encoding="utf-8")
    m = re.search(
        r"Now: (?:(\d+) properties: )?(\d+) proved, (\d+) bounded, (\d+) conformance_checked, (\d+) not_covered", text
    )
    assert m, "README.md: no line `Now: [<n> properties: ]<n> proved, <n> bounded, <n> conformance_checked, <n> not_covered`"
    counts = [sum(1 for p in data["properties"] if p["status"] == s) for s in coverage.STATUSES]
    assert [int(g) for g in m.groups()[1:]] == counts
    if m[1] is not None:
        assert int(m[1]) == len(data["properties"])


# T078, FR-015: a mutant registry (mutants/kani.yaml, mutants/exhaustive.yaml) counts for a property only if one of
# its entries names the property and a check of the property.
def registry_property(repo, entries):
    reg = repo / "tools/verification/mutants/kani.yaml"
    reg.parent.mkdir(parents=True, exist_ok=True)
    reg.write_text(yaml.safe_dump({"mutants": entries}), encoding="utf-8")
    data = with_property(mutants=["tools/verification/mutants/kani.yaml"])
    return data


def test_registry_with_a_mutant_of_the_property_passes(repo):
    data = registry_property(repo, [{"id": "m1", "property": "P-RUN-01", "check": "quint-safety-run-store"}])
    assert errors_of(data, repo) == []


def test_registry_without_a_mutant_of_the_property_fails(repo):
    data = registry_property(repo, [{"id": "m1", "property": "P-RUN-02", "check": "quint-safety-run-store"}])
    errs = errors_of(data, repo)
    assert any("P-RUN-01" in e and "registers no mutant" in e for e in errs), errs


def test_registry_mutant_of_another_check_fails(repo):
    data = registry_property(repo, [{"id": "m1", "property": "P-RUN-01", "check": "kani-other"}])
    errs = errors_of(data, repo)
    assert any("P-RUN-01" in e and "kani-other" in e for e in errs), errs


def test_registry_that_does_not_parse_fails(repo):
    data = registry_property(repo, [])
    (repo / "tools/verification/mutants/kani.yaml").write_text("mutants: [", encoding="utf-8")
    errs = errors_of(data, repo)
    assert any("P-RUN-01" in e and "kani.yaml" in e for e in errs), errs


# T114, FR-002: each property in a model links its source requirement: a comment line `// Source: <source>` right
# above its `val P_...` or `temporal P_..._LIVE` (the source of properties.yaml). A model check needs the statement.
MODEL = """module m {
  // P-RUN-01: a final state never changes.
  // Source: specs/001-tracer-bullet/data-model.md#state-transitions
  val P_RUN_01 = true
%s
}
"""


def model_repo(repo, text):
    path = repo / "services/control-api/verification/run_store.qnt"
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


def test_model_property_with_its_source_link_passes(repo):
    model_repo(repo, MODEL % "")
    assert errors_of(VALID, repo) == []


def test_model_property_without_a_source_link_fails(repo):
    model_repo(repo, MODEL.replace("  // Source: specs/001-tracer-bullet/data-model.md#state-transitions\n", "") % "")
    errs = errors_of(VALID, repo)
    assert any("run_store.qnt" in e and "P_RUN_01" in e and "Source" in e for e in errs), errs


def test_model_property_with_another_source_fails(repo):
    model_repo(repo, MODEL.replace("#state-transitions", "#other") % "")
    errs = errors_of(VALID, repo)
    assert any("P_RUN_01" in e and "specs/001-tracer-bullet/data-model.md#state-transitions" in e for e in errs), errs


def test_liveness_form_links_the_source_of_its_property(repo):
    model_repo(repo, MODEL % "  temporal P_RUN_01_LIVE = true")
    errs = errors_of(VALID, repo)
    assert any("P_RUN_01_LIVE" in e for e in errs), errs
    model_repo(repo, MODEL % "  // Source: specs/001-tracer-bullet/data-model.md#state-transitions\n"
                             "  temporal P_RUN_01_LIVE = true")
    assert errors_of(VALID, repo) == []


def test_model_property_of_an_unknown_property_fails(repo):
    model_repo(repo, MODEL % "  // Source: x\n  val P_RUN_09 = true")
    errs = errors_of(VALID, repo)
    assert any("P_RUN_09" in e and "properties.yaml" in e for e in errs), errs


def test_property_with_a_model_check_needs_a_model_statement(repo):
    model_repo(repo, "module m {\n}\n")
    errs = errors_of(VALID, repo)
    assert any("P-RUN-01" in e and "stated in no model" in e for e in errs), errs
