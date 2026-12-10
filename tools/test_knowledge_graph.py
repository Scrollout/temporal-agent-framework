#!/usr/bin/env python3
"""Tests of tools/knowledge-graph.py. Run: python3 tools/test_knowledge_graph.py"""

import importlib.util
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
        self.assertIn('n1["A #quot;quoted#quot;"]', text)
        self.assertIn('subgraph g1["Decision"]', text)
        self.assertIn("  n1 --> n2\n  n2 --> n1\n", text)
        self.assertIn("2 concepts, 2 links.", text)
        self.assertIn("(../kb/sub/b.md) - Decision", text)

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
