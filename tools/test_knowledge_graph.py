#!/usr/bin/env python3
"""Tests of tools/knowledge-graph.py. Run: python3 tools/test_knowledge_graph.py"""

import importlib.util
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("knowledge-graph.py")
spec = importlib.util.spec_from_file_location("knowledge_graph", SCRIPT)
assert spec is not None and spec.loader is not None
kg = importlib.util.module_from_spec(spec)
spec.loader.exec_module(kg)


def concept(title: str, body: str, kind: str = "Note") -> str:
    return f"---\ntype: {kind}\ntitle: '{title}'\n---\n\n{body}\n"


class Graph(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.bundle = root / "kb"
        (self.bundle / "sub").mkdir(parents=True)
        (self.bundle / "index.md").write_text("# Index\n\n* [A](a.md)\n")
        (self.bundle / "log.md").write_text("# Log\n\n[A](a.md)\n")
        (self.bundle / "README.md").write_text("No frontmatter: [A](a.md)\n")
        (self.bundle / "a.md").write_text(
            concept(
                'A "quoted"',
                "[B](sub/b.md#part) [self](a.md) [web](https://x.test/c.md) [B again](sub/b.md)",
            )
        )
        (self.bundle / "sub" / "b.md").write_text(
            concept("B", "[^r]\n\n[^r]: [A](../a.md)", kind="Decision")
        )
        self.output = root / "docs" / "graph.md"

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def test_nodes_are_concepts_only(self) -> None:
        self.assertEqual(sorted(kg.concepts(self.bundle)), ["a.md", "sub/b.md"])

    def test_edges_resolve_relative_links_and_drop_self_external_and_duplicates(self) -> None:
        found = kg.concepts(self.bundle)
        self.assertEqual(kg.edges(found), [("a.md", "sub/b.md"), ("sub/b.md", "a.md")])

    def test_render_quotes_labels_groups_by_type_and_links_from_the_output(self) -> None:
        text = kg.render(self.bundle, self.output)
        self.assertIn('n1["<b>A #quot;quoted#quot;</b><br/>[Note]"]:::t2', text)
        self.assertIn('subgraph g1["Decision"]', text)
        self.assertIn("  n1 --> n2\n  n2 --> n1\n", text)
        self.assertIn("2 concepts, 2 links.", text)
        self.assertIn("(../kb/sub/b.md) - Decision", text)
        self.assertIn("  style g1 fill:none,stroke:#888888", text)
        self.assertIn('subgraph legend["Legend"]', text)
        self.assertIn("k1 ~~~ k2 ~~~ la", text)

    def adr(self, name: str, status: str, body: str = "") -> None:
        text = f"Summary.\n\n**Status:** {status} · **Date:** 2026-12-10\n\n{body}" if status else "Summary."
        (self.bundle / "sub" / name).write_text(concept(name, text, kind="Architecture Decision"))

    def test_adr_status_sets_label_and_border(self) -> None:
        self.adr("new.md", "accepted")
        self.adr("old.md", "proposed")
        text = kg.render(self.bundle, self.output)
        self.assertRegex(text, r'\["<b>new\.md</b><br/>\[Architecture Decision: accepted\]"\]:::t1accepted')
        self.assertRegex(text, r"classDef t1proposed [^\n]*stroke-dasharray:6 3")
        self.assertIn("sub/old.md) - Architecture Decision, proposed", text)
        self.assertIn('sproposed["ADR proposed"]', text)

    def test_adr_without_status_line_is_an_error(self) -> None:
        self.adr("bare.md", "")
        with self.assertRaisesRegex(ValueError, "sub/bare.md: ADR without a status line"):
            kg.concepts(self.bundle)

    def test_supersession_gives_a_dashed_edge_that_replaces_the_plain_link(self) -> None:
        self.adr("new.md", "accepted", "[old](old.md)")
        self.adr("old.md", "proposed, superseded in part by [new](new.md) (2026-12-10)", "[new](new.md)")
        found = kg.concepts(self.bundle)
        self.assertEqual(kg.supersessions(found), [("sub/new.md", "sub/old.md", "supersedes in part")])
        self.assertEqual(found["sub/old.md"]["status"], "proposed, superseded in part by new (2026-12-10)")
        text = kg.render(self.bundle, self.output)
        ids = dict(re.findall(r'    (n\d+)\["<b>(\w+)\.md', text))
        new, old = (next(k for k, v in ids.items() if v == name) for name in ("new", "old"))
        self.assertIn(f'  {new} -. "supersedes in part" .-> {old}', text)
        self.assertNotIn(f"  {new} --> {old}\n", text)
        self.assertIn(f"  {old} --> {new}\n", text)
        self.assertRegex(text, rf"{old}\[[^\n]*:::t1superseded")

    def test_check_fails_if_out_of_date_and_passes_after_write(self) -> None:
        def run(*args: str) -> int:
            cmd = [sys.executable, str(SCRIPT), *args, "--output", str(self.output), str(self.bundle)]
            return subprocess.run(cmd, capture_output=True, check=False).returncode

        self.assertEqual(run("--check"), 1)
        self.assertEqual(run(), 0)
        self.assertEqual(run("--check"), 0)
        (self.bundle / "c.md").write_text(concept("C", ""))
        self.assertEqual(run("--check"), 1)


if __name__ == "__main__":
    unittest.main()
