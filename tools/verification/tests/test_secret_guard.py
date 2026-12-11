"""Tests of the secret guard (T012, FR-016a). Test values are canaries, never real credentials."""

import base64
import json
import subprocess
import sys
from pathlib import Path

import secret_guard

TOOL_DIR = Path(__file__).resolve().parent.parent
RTK = "rtk_" + "CanaryOnly"
SK = "sk-" + "ant-canary"


def test_clean_bytes_have_no_marker():
    assert secret_guard.find_markers(b"run r-1 completed; rtk without underscore") == []


def test_markers_in_raw_bytes():
    assert secret_guard.find_markers(f"a {RTK} b".encode()) == ["rtk_"]
    assert secret_guard.find_markers(f"{SK} and {RTK}".encode()) == ["rtk_", "sk-ant-"]


def test_marker_in_base64_json_string():
    """Temporal payload data is base64; the guard decodes JSON strings, as the replay test does."""
    data = json.dumps({"payload": {"data": base64.b64encode(f'"{SK}"'.encode()).decode()}}).encode()
    assert secret_guard.find_markers(data) == ["sk-ant-"]


def test_marker_in_non_utf8_input():
    assert secret_guard.find_markers(b"\xff\xfe" + RTK.encode() + b"\x00") == ["rtk_"]


def test_scan_paths_walks_directories(tmp_path):
    (tmp_path / "a").mkdir()
    (tmp_path / "a" / "trace.itf.json").write_text("{}", encoding="utf-8")
    (tmp_path / "a" / "input.bin").write_bytes(b"\x00" + SK.encode())
    (tmp_path / "result.json").write_text(json.dumps({"x": RTK}), encoding="utf-8")
    found = secret_guard.scan_paths([tmp_path])
    assert sorted((p.name, m) for p, m in found) == [("input.bin", "sk-ant-"), ("result.json", "rtk_")]


def test_hex_escape_prints_every_byte_escaped():
    assert secret_guard.hex_escape(b"rt\x00") == "\\x72\\x74\\x00"
    assert "rtk_" not in secret_guard.hex_escape(RTK.encode())


def cli(*args, stdin=None):
    return subprocess.run(
        [sys.executable, str(TOOL_DIR / "secret_guard.py"), *args],
        input=stdin, capture_output=True, check=False,
    )


def test_cli_scan_exit_codes_and_no_secret_in_output(tmp_path):
    clean = tmp_path / "clean.json"
    clean.write_text("{}", encoding="utf-8")
    assert cli("scan", str(clean)).returncode == 0
    dirty = tmp_path / "dirty.log"
    dirty.write_text(f"value {RTK}\n", encoding="utf-8")
    out = cli("scan", str(clean), str(dirty))
    assert out.returncode == 1
    assert b"dirty.log" in out.stdout and b"rtk_" in out.stdout  # the marker name only
    assert RTK.encode() not in out.stdout + out.stderr
    assert cli("scan", str(tmp_path / "missing")).returncode == 3
    assert cli("bogus").returncode == 3


def test_cli_hex_reads_stdin():
    out = cli("hex", "-", stdin=b"ab\n")
    assert out.returncode == 0
    assert out.stdout.decode().strip() == "\\x61\\x62\\x0a"
