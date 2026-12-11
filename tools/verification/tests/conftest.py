"""Puts tools/verification first on the import path, so `coverage` is the local tool, not the PyPI package."""

import sys
from pathlib import Path

TOOL_DIR = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(TOOL_DIR))
