"""code_defects.py copies the slice so that Cargo rebuilds it for each defect (T095)."""

import os

import code_defects


def test_the_slice_copy_gets_new_mtimes_and_no_target(tmp_path):
    """A copy with the old mtimes let Cargo reuse the build of an earlier defect in the shared target directory
    (the patched lib of that defect, and its CARGO_MANIFEST_DIR): a migration-only defect then ran stale code."""
    src = tmp_path / "src"
    (src / "internal").mkdir(parents=True)
    (src / "target").mkdir()
    old = src / "internal" / "lib.rs"
    old.write_text("x", encoding="utf-8")
    (src / "target" / "junk").write_text("y", encoding="utf-8")
    os.utime(old, (1_000_000, 1_000_000))
    dst = tmp_path / "dst"
    code_defects.copy_slice(src, dst)
    copied = dst / "internal" / "lib.rs"
    assert copied.read_text(encoding="utf-8") == "x"
    assert copied.stat().st_mtime > 1_000_000
    assert not (dst / "target").exists()
