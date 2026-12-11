#!/usr/bin/env python3
"""Secret guard of the verification tools (T012, FR-016a).

A check output must not contain a credential or a token. The guard fails on a secret marker in a
result, a trace, a log, or an input file:
  rtk_     run token prefix (credential-broker)
  sk-ant-  provider key prefix
It also decodes each base64 JSON string (Temporal payload data), as the replay test does
(services/agent-runtime/tests/replay/run_workflow_replay.rs).

It never prints the matched value: only the path and the marker name.
Byte inputs (e.g. a Kani failing input) are printed as escaped hex, never as raw text.

Usage:
  secret_guard.py scan <path>...   exit 0 clean, 1 marker found, 3 missing path
  secret_guard.py hex <file|->     print the bytes as escaped hex (\\xNN)
"""

from __future__ import annotations

import base64
import binascii
import json
import sys
from pathlib import Path

MARKERS = (b"rtk_", b"sk-ant-")


def _json_strings(value, out: list[str]) -> None:
    if isinstance(value, str):
        out.append(value)
    elif isinstance(value, list):
        for v in value:
            _json_strings(v, out)
    elif isinstance(value, dict):
        for k, v in value.items():
            out.append(k)
            _json_strings(v, out)


def _decoded_strings(data: bytes) -> list[bytes]:
    """Base64-decoded JSON strings of the data, if the data is JSON."""
    try:
        value = json.loads(data)
    except (ValueError, UnicodeDecodeError):
        return []
    strings: list[str] = []
    _json_strings(value, strings)
    decoded = []
    for s in strings:
        try:
            decoded.append(base64.b64decode(s, validate=True))
        except (binascii.Error, ValueError):
            continue
    return decoded


def find_markers(data: bytes) -> list[str]:
    """The secret markers in the data (sorted, unique), raw or in a base64 JSON string."""
    blobs = [data, *_decoded_strings(data)]
    return sorted({m.decode() for m in MARKERS for b in blobs if m in b})


def _files(path: Path):
    if path.is_dir():
        yield from sorted(p for p in path.rglob("*") if p.is_file())
    else:
        yield path


def scan_paths(paths) -> list[tuple[Path, str]]:
    """(file, marker) for each marker in each file. Directories are walked. Raises FileNotFoundError."""
    found = []
    for path in map(Path, paths):
        if not path.exists():
            raise FileNotFoundError(str(path))
        for f in _files(path):
            found += [(f, m) for m in find_markers(f.read_bytes())]
    return found


def hex_escape(data: bytes) -> str:
    """Each byte as \\xNN. Readable for a person, and never the raw text."""
    return "".join(f"\\x{b:02x}" for b in data)


def main(argv: list[str]) -> int:
    if len(argv) >= 2 and argv[0] == "scan":
        try:
            found = scan_paths(argv[1:])
        except FileNotFoundError as e:
            print(f"secret_guard: not found: {e}", file=sys.stderr)
            return 3
        for path, marker in found:
            print(f"secret_guard: {path}: contains the secret marker {marker} (FR-016a)")
        return 1 if found else 0
    if len(argv) == 2 and argv[0] == "hex":
        try:
            data = sys.stdin.buffer.read() if argv[1] == "-" else Path(argv[1]).read_bytes()
        except OSError as e:
            print(f"secret_guard: {e}", file=sys.stderr)
            return 3
        print(hex_escape(data))
        return 0
    print(__doc__.split("Usage:", 1)[1].rstrip(), file=sys.stderr)
    return 3


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
