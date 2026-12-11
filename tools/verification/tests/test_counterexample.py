"""Tests of the counterexample printer (T024; FR-004)."""

import json

import pytest

import counterexample as cx

TLC_OUTPUT = '''Error: Invariant inv is violated.
Error: The behavior up to this point is:
State 1: <Initial predicate>
/\\ verify_main_S_runs = [r1 |-> [state |-> "none", owner |-> "", lastSeq |-> 0]]
/\\ verify_main_S_chunks = (1 :> "a" @@ 2 :> "b")
/\\ verify_main_S_done = {}
/\\ verify_main_S_log = <<>>
/\\ verify_main_S_lastAction = "init"

State 2: <step line 10, col 1 to line 12, col 3 of module verify_main>
/\\ verify_main_S_runs = [r1 |-> [state |-> "running", owner |-> "o1", lastSeq |-> 0]]
/\\ verify_main_S_chunks = (1 :> "a" @@ 2 :> "b")
/\\ verify_main_S_done = {"r1"}
/\\ verify_main_S_log = <<"start", TRUE>>
/\\ verify_main_S_lastAction = "startInsert"

'''


def test_parse_tlc_reads_records_functions_sets_and_tuples():
    states = cx.parse_tlc(TLC_OUTPUT)
    assert len(states) == 2
    first, second = states
    assert set(first) == {"S::runs", "S::chunks", "S::done", "S::log", "S::lastAction"}
    assert first["S::runs"] == {"r1": {"state": "none", "owner": "", "lastSeq": 0}}
    assert first["S::chunks"] == {"1": "a", "2": "b"} or first["S::chunks"] == {1: "a", 2: "b"}
    assert first["S::done"] == {"#set": []} and second["S::done"] == {"#set": ["r1"]}
    assert first["S::log"] == [] and second["S::log"] == ["start", True]


def test_render_shows_action_component_and_changed_variables():
    table = cx.render(cx.to_itf(cx.parse_tlc(TLC_OUTPUT), "run_store.qnt"))
    assert "Counterexample: 1 steps from the start state" in table
    rows = [r for r in table.splitlines() if r.startswith("| 1 ")]
    assert len(rows) == 1
    assert "| startInsert | S |" in rows[0]
    assert "S::runs[r1].state: none → running" in rows[0]
    assert "S::runs[r1].owner" in rows[0]
    assert "S::chunks" not in rows[0]  # unchanged variables are not shown
    assert "S::lastAction" not in table.split("| 0 |", 1)[1]  # the action ghost is the action column


def test_render_of_itf_json():
    trace = {
        "#meta": {"source": "run_tokens.qnt"},
        "vars": ["count", "lastAction"],
        "states": [
            {"count": {"#bigint": "0"}, "lastAction": "init"},
            {"count": {"#bigint": "1"}, "lastAction": "consume"},
        ],
    }
    table = cx.render(trace, "run_tokens")
    assert "| 1 | consume | run_tokens | count: 0 → 1 |" in table


def test_ghost_variables_are_a_separate_component():
    assert cx.component("S::seenFinal", "m") == "ghost"
    assert cx.component("S::stopProbe", "m") == "ghost"
    assert cx.component("S::runs", "m") == "S"
    assert cx.component("runs", "m") == "m"


def test_short_names():
    assert cx._short("verify_main_run_store_S_runs") == "S::runs"
    assert cx._short("verify_main_api") == "api"


@pytest.mark.parametrize(
    "text, expected",
    [
        ("State 3: ...\nBack to state 2: <step>", "back to step 1"),
        ("State 3: ...\n4: Stuttering", "stutters for ever"),
        ("State 3: ...", ""),
    ],
)
def test_loop_note(text, expected):
    note = cx.loop_note(text)
    assert (expected in note) if expected else note == ""


def test_render_file_reads_tlc_text_and_itf(tmp_path):
    log = tmp_path / "check.log"
    log.write_text(TLC_OUTPUT + "Back to state 1: <step>\n", encoding="utf-8")
    out = cx.render_file(log)
    assert "startInsert" in out and "Loop:" in out
    itf = tmp_path / "check.itf.json"
    itf.write_text(json.dumps(cx.to_itf(cx.parse_tlc(TLC_OUTPUT), "run_store.qnt")), encoding="utf-8")
    assert "startInsert" in cx.render_file(itf)


def test_bad_file_exits_3(tmp_path, capsys):
    bad = tmp_path / "bad.log"
    bad.write_text("no trace here\n", encoding="utf-8")
    assert cx.main([str(bad)]) == 3
    assert cx.main([str(tmp_path / "missing.json")]) == 3
    assert cx.main([]) == 3
    assert "error" in capsys.readouterr().err
