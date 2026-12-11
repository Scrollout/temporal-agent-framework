#!/usr/bin/env python3
"""Readable counterexample of a Quint model check (T024; FR-004; data-model.md "Counterexample").

Input: an ITF trace (JSON, https://apalache-mc.org/docs/adr/015adr-trace.html), as `quint verify --out-itf`
writes it. Output: one table row per step: the step number, the action, and the changed variables
of each component. The first row is the start state; it lists every value.

Rules:
- Action: the value of the ghost variable `lastAction` (or `<prefix>::lastAction`), else `mbt::actionTaken`.
  Its own change is not listed again.
- Component: the prefix of a variable name before `::` (e.g. `S::runs` → `S`); without a prefix the
  model name. Ghost variables (`seen*`, `prev*`, `*Probe`, `lastAction`) are listed under `ghost`.
- A changed variable is shown by path, e.g. `runs[r1].state: running → stopped`.

TLC text traces: the Quint TLC backend (Quint 0.35.0) writes no ITF file. `parse_tlc` reads the
trace that TLC prints (`State N: ...` blocks of TLA+ values) and `to_itf` turns it into ITF JSON, so
each counterexample is stored as ITF. TLC names a variable `<main>_<instance>_..._<var>`; the
table shows `<var>`, and the instance alias (e.g. `S`) as the component.

Usage: counterexample.py <trace.itf.json | tlc-output.log>   (exit 0; exit 3 if no trace is found)
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

GHOST_PREFIXES = ("seen", "prev", "final", "lastAction", "mbt::")
GHOST_SUFFIXES = ("Probe",)
MAX_CELL = 160


def decode(value):
    """ITF value → plain Python value (ints, str, bool, list, dict, frozenset as sorted list)."""
    if isinstance(value, dict):
        if "#bigint" in value:
            return int(value["#bigint"])
        if "#set" in value:
            return {"#set": sorted((decode(v) for v in value["#set"]), key=repr)}
        if "#tup" in value:
            return [decode(v) for v in value["#tup"]]
        if "#map" in value:
            return {_key(decode(k)): decode(v) for k, v in value["#map"]}
        if "#unserializable" in value:
            return value["#unserializable"]
        return {k: decode(v) for k, v in value.items() if k != "#meta"}
    if isinstance(value, list):
        return [decode(v) for v in value]
    return value


def _key(k) -> str:
    return k if isinstance(k, str) else json.dumps(k, sort_keys=True)


def show(value) -> str:
    if isinstance(value, dict) and "#set" in value:
        return "{" + ", ".join(show(v) for v in value["#set"]) + "}"
    if isinstance(value, dict):
        return "{" + ", ".join(f"{k}: {show(v)}" for k, v in value.items()) + "}"
    if isinstance(value, list):
        return "(" + ", ".join(show(v) for v in value) + ")"
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, str):
        return value if value else '""'
    return str(value)


def changes(path: str, old, new) -> list[str]:
    """The changed leaves between two decoded values, as `path: old → new`."""
    if old == new:
        return []
    if isinstance(old, dict) and isinstance(new, dict) and "#set" not in old and "#set" not in new:
        out = []
        for k in list(old) + [k for k in new if k not in old]:
            sub = f"{path}[{k}]" if _is_map_key(k) else f"{path}.{k}"
            if k not in new:
                out.append(f"{sub}: {show(old[k])} → (removed)")
            elif k not in old:
                out.append(f"{sub}: (none) → {show(new[k])}")
            else:
                out.extend(changes(sub, old[k], new[k]))
        return out
    return [f"{path}: {show(old)} → {show(new)}"]


def _is_map_key(k: str) -> bool:
    # Record fields are identifiers in lower camel case; map keys here are ids like r1, o1, or numbers.
    return bool(re.fullmatch(r"\d+|[ro]\d+", k))


def component(name: str, model: str) -> str:
    base = name.split("::")[-1]
    if name.startswith("mbt::") or base.startswith(GHOST_PREFIXES) or base.endswith(GHOST_SUFFIXES):
        return "ghost"
    return name.split("::")[0] if "::" in name else model


def action_of(state: dict) -> str | None:
    # The top-level ghost first (the protocol `event`), then a component's.
    names = sorted(state, key=lambda n: (n.split("::")[-1] != "event", "::" in n))
    for name in names:
        value = state[name]
        if name.split("::")[-1] == "event":
            v = decode(value)
            return " ".join(show(x) for x in v.values() if x != "") if isinstance(v, dict) else show(v)
        if name.split("::")[-1] == "lastAction" or name == "mbt::actionTaken":
            v = decode(value)
            if isinstance(v, dict):
                return " ".join(show(x) for x in v.values())
            return show(v)
    return None


def render(trace: dict, model: str = "model") -> str:
    states = trace.get("states")
    if not isinstance(states, list) or not states:
        raise ValueError("not an ITF trace: no states")
    variables = trace.get("vars") or [k for k in states[0] if k != "#meta"]
    rows = []
    prev = None
    for i, state in enumerate(states):
        action = action_of(state) or ("init" if i == 0 else "?")
        cells: dict[str, list[str]] = {}
        for name in variables:
            if name.split("::")[-1] in ("lastAction", "event") or name == "mbt::actionTaken":
                continue
            new = decode(state.get(name))
            if prev is None:
                lines = [f"{name}: {show(new)}"]
            else:
                lines = changes(name, decode(prev.get(name)), new)
            if lines:
                cells.setdefault(component(name, model), []).extend(lines)
        rows.append((i, action, cells))
        prev = state
    out = [f"Counterexample: {len(states) - 1} steps from the start state (FR-004).", ""]
    out.append("| step | action | component | changed variables |")
    out.append("| --- | --- | --- | --- |")
    for i, action, cells in rows:
        if not cells:
            out.append(f"| {i} | {action} | — | (no change) |")
        first = True
        for comp in sorted(cells, key=lambda c: (c == "ghost", c)):
            text = "; ".join(cells[comp])
            if len(text) > MAX_CELL and i == 0:
                text = text[:MAX_CELL - 3] + "..."
            out.append(f"| {i if first else ''} | {action if first else ''} | {comp} | {text} |")
            first = False
    return "\n".join(out)


class _Tla:
    """Recursive-descent parser of the TLA+ values that TLC prints."""

    TOKEN = re.compile(r'\s*(<<|>>|\|->|:>|@@|[\[\]{}(),]|"(?:[^"\\]|\\.)*"|-?\d+|[A-Za-z_][A-Za-z0-9_]*)')

    def __init__(self, text: str):
        self.tokens = [t for t in self.TOKEN.findall(text)]
        self.i = 0

    def peek(self):
        return self.tokens[self.i] if self.i < len(self.tokens) else None

    def take(self, expected: str | None = None) -> str:
        tok = self.peek()
        if tok is None or (expected is not None and tok != expected):
            raise ValueError(f"TLA+ value: expected {expected!r}, got {tok!r}")
        self.i += 1
        return tok

    def value(self):
        tok = self.take()
        if tok.startswith('"'):
            return json.loads(tok)
        if re.fullmatch(r"-?\d+", tok):
            return int(tok)
        if tok in ("TRUE", "FALSE"):
            return tok == "TRUE"
        if tok == "{":
            items = self._list("}")
            return {"#set": sorted(items, key=repr)}
        if tok == "<<":
            return self._list(">>")
        if tok == "[":
            out = {}
            while self.peek() != "]":
                key = self.take()
                key = json.loads(key) if key.startswith('"') else key
                self.take("|->")
                out[_key(key)] = self.value()
                if self.peek() == ",":
                    self.take(",")
            self.take("]")
            return out
        if tok == "(":
            out = {}
            while self.peek() != ")":
                key = self.value()
                self.take(":>")
                out[_key(key)] = self.value()
                if self.peek() == "@@":
                    self.take("@@")
            self.take(")")
            return out
        return tok

    def _list(self, close: str) -> list:
        items = []
        while self.peek() != close:
            items.append(self.value())
            if self.peek() == ",":
                self.take(",")
        self.take(close)
        return items


def _short(name: str) -> str:
    """`verify_main_mod_S_runs` → `S::runs`; `verify_main_runs` → `runs`."""
    parts = name.split("_")
    var = parts[-1]
    alias = parts[-2] if len(parts) >= 2 and re.fullmatch(r"[A-Z][A-Za-z]{0,2}", parts[-2]) else None
    return f"{alias}::{var}" if alias else var


def parse_tlc(text: str) -> list[dict]:
    """The states of the last trace that TLC printed, as {short variable name: value}."""
    blocks = re.split(r"^State \d+: .*$", text, flags=re.MULTILINE)
    if len(blocks) < 2:
        raise ValueError("no TLC trace (no `State N:` line)")
    states = []
    for block in blocks[1:]:
        body = block.lstrip("\n").split("\n\n")[0]
        state = {}
        for m in re.finditer(r"^/\\ (\w+) = (.*?)(?=^/\\ |\Z)", body.strip("\n") + "\n", re.MULTILINE | re.DOTALL):
            state[_short(m[1])] = _Tla(m[2]).value()
        if state:
            states.append(state)
    if not states:
        raise ValueError("no TLC trace (no variables)")
    return states


def _itf_value(v):
    if isinstance(v, bool) or isinstance(v, str):
        return v
    if isinstance(v, int):
        return {"#bigint": str(v)}
    if isinstance(v, list):
        return {"#tup": [_itf_value(x) for x in v]}
    if isinstance(v, dict) and "#set" in v:
        return {"#set": [_itf_value(x) for x in v["#set"]]}
    if isinstance(v, dict):
        return {k: _itf_value(x) for k, x in v.items()}
    return v


def to_itf(states: list[dict], source: str) -> dict:
    """ITF JSON of decoded states. Functions keep the record form that TLC prints."""
    return {
        "#meta": {"format": "ITF", "source": source, "description": "TLC counterexample (model_check.py)"},
        "vars": list(states[0]),
        "states": [dict({"#meta": {"index": i}}, **{k: _itf_value(v) for k, v in s.items()})
                   for i, s in enumerate(states)],
    }


def loop_note(text: str) -> str:
    """The loop of a liveness counterexample (a lasso), as TLC prints it."""
    m = re.findall(r"Back to state:? ?(\d+)", text)
    if m:
        return f"\nLoop: after the last step the behaviour goes back to step {int(m[-1]) - 1} and repeats for ever."
    if re.search(r"^\d+: Stuttering", text, re.MULTILINE):
        return "\nLoop: after the last step the behaviour stutters for ever (no step happens)."
    return ""


def render_file(path: Path) -> str:
    text = Path(path).read_text(encoding="utf-8")
    if not text.lstrip().startswith("{"):
        table = render(to_itf(parse_tlc(text), str(path)))
        return table + loop_note(text)
    data = json.loads(text)
    meta = data.get("#meta", {})
    model = Path(str(meta.get("source", "model"))).stem or "model"
    return render(data, model)


def main(argv: list[str]) -> int:
    if len(argv) != 1:
        print(__doc__, file=sys.stderr)
        return 3
    try:
        print(render_file(Path(argv[0])))
    except (OSError, ValueError, json.JSONDecodeError) as e:
        print(f"counterexample: error: {e}", file=sys.stderr)
        return 3
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
