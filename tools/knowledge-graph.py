#!/usr/bin/env python3
"""Write docs/knowledge-graph.md: a Mermaid graph of the OKF bundle that GitHub renders.

Nodes: the concepts of the bundle (Markdown files with a frontmatter `type`), in C4-style notation:
bold title, the type in brackets, one fill colour per type, and a legend.
ADRs (type `Architecture Decision`) show the status from their status line
(`**Status:** <status> · ...`): accepted → solid border, proposed → dashed, superseded → dotted.
An ADR without a status line is an error.
Edges: Markdown links in a concept body to another concept (duplicates and self links dropped).
A status "superseded ... by [ADR](file.md)" gives a dashed edge from the newer ADR, labelled
"supersedes" or "supersedes in part"; it replaces the plain link edge of that pair.
The file lives outside the bundle: a Markdown file without frontmatter inside the bundle is a
non-concept, and the strict OKF validator warns about it (W120).

Usage:
  tools/knowledge-graph.py [--output FILE] [BUNDLE]          write FILE (default: docs/knowledge-graph.md)
  tools/knowledge-graph.py --check [--output FILE] [BUNDLE]  exit 1 if FILE is not current
Needs PyYAML (tools/knowledge-requirements.txt).
"""

import argparse
import posixpath
import re
import sys
from pathlib import Path

import yaml

OUTPUT = "docs/knowledge-graph.md"
LINK = re.compile(r"\]\(([^)\s]+?\.md)(?:#[^)\s]*)?(?:\s+\"[^\"]*\")?\)")
REF_DEF = re.compile(r"^\s*\[[^\]]+\]:\s*(\S+?\.md)(?:#\S*)?\s*$", re.MULTILINE)
ADR_TYPE = "Architecture Decision"
STATUS_LINE = re.compile(r"^\*\*Status:\*\*\s*(.+?)\s*(?:·|$)", re.MULTILINE)
SUPERSEDED_BY = re.compile(r"superseded( in part)? by \[[^\]]*\]\(([^)\s]+?\.md)\)")
# C4 palette: fill, text. Types get colours in sorted order; further types are grey.
FILLS = [("#438dd5", "#ffffff"), ("#85bbf0", "#000000"), ("#1168bd", "#ffffff")]
OTHER_FILL = ("#999999", "#ffffff")
BORDERS = {"accepted": "", "proposed": ",stroke-dasharray:6 3", "superseded": ",stroke-dasharray:2 2", "": ""}
NEUTRAL = "#888888"


def split_frontmatter(text: str) -> tuple[dict | None, str]:
    if not text.startswith("---\n"):
        return None, text
    end = text.find("\n---", 4)
    if end < 0:
        return None, text
    meta = yaml.safe_load(text[4:end])
    body = text[end + 4 :].split("\n", 1)[1] if "\n" in text[end + 4 :] else ""
    return (meta if isinstance(meta, dict) else None), body


def concepts(bundle: Path) -> dict[str, dict]:
    found = {}
    for path in sorted(bundle.rglob("*.md")):
        if path.name in ("index.md", "log.md"):
            continue
        meta, body = split_frontmatter(path.read_text(encoding="utf-8"))
        if not meta or not meta.get("type"):
            continue
        rel = path.relative_to(bundle).as_posix()
        kind = str(meta["type"])
        status, supersedes = "", []
        if kind == ADR_TYPE:
            match = STATUS_LINE.search(body)
            if not match:
                raise ValueError(f"{rel}: ADR without a status line (**Status:** ...)")
            status = match.group(1)
            base = posixpath.dirname(rel)
            for part, target in SUPERSEDED_BY.findall(status):
                newer = posixpath.normpath(posixpath.join(base, target))
                supersedes.append((newer, "supersedes in part" if part else "supersedes"))
            status = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", status)
        found[rel] = {
            "title": str(meta.get("title") or path.stem),
            "type": kind,
            "status": status,
            "superseded_by": supersedes,
            "body": body,
        }
    return found


def border(status: str) -> str:
    if "superseded" in status:
        return "superseded"
    if status.startswith("accepted"):
        return "accepted"
    if status.startswith("proposed"):
        return "proposed"
    return ""


def supersessions(found: dict[str, dict]) -> list[tuple[str, str, str]]:
    """(newer, older, label) for each "superseded ... by" in an ADR status."""
    result = set()
    for older, concept in found.items():
        for newer, text in concept["superseded_by"]:
            if newer in found and newer != older:
                result.add((newer, older, text))
    return sorted(result)


def edges(found: dict[str, dict]) -> list[tuple[str, str]]:
    result = set()
    for source, concept in found.items():
        base = posixpath.dirname(source)
        targets = LINK.findall(concept["body"]) + REF_DEF.findall(concept["body"])
        for target in targets:
            if "://" in target or target.startswith("/"):
                continue
            resolved = posixpath.normpath(posixpath.join(base, target))
            if resolved in found and resolved != source:
                result.add((source, resolved))
    return sorted(result)


def label(text: str) -> str:
    return text.replace('"', "#quot;")


def node_label(concept: dict) -> str:
    kind = concept["type"] + (f": {concept['status']}" if concept["status"] else "")
    return f"<b>{label(concept['title'])}</b><br/>[{label(kind)}]"


def render(bundle: Path, output: Path) -> str:
    found = concepts(bundle)
    replaced = supersessions(found)
    pairs = {(newer, older) for newer, older, _ in replaced}
    links = [link for link in edges(found) if link not in pairs]
    ids = {rel: f"n{i}" for i, rel in enumerate(found, 1)}
    groups: dict[str, list[str]] = {}
    for rel, concept in found.items():
        groups.setdefault(concept["type"], []).append(rel)
    kinds = sorted(groups)
    colours = {kind: FILLS[i] if i < len(FILLS) else OTHER_FILL for i, kind in enumerate(kinds)}

    def class_name(kind: str, status: str) -> str:
        return f"t{kinds.index(kind) + 1}{border(status)}"

    def class_defs(used: set[tuple[str, str]]) -> list[str]:
        result = []
        for kind, style in sorted(used, key=lambda item: class_name(*item)):
            fill, text = colours[kind]
            result.append(
                f"  classDef {class_name(kind, style)} fill:{fill},stroke:{NEUTRAL},"
                f"stroke-width:2px,color:{text}{BORDERS[style]}"
            )
        return result

    lines = [
        "# Knowledge graph",
        "",
        f"Generated by `tools/knowledge-graph.py` from the concepts of the OKF bundle `{bundle.as_posix()}/`."
        " Do not edit.",
        "Regenerate: `task knowledge-graph`. `task knowledge` fails if this file is out of date.",
        "",
        f"{len(found)} concepts, {len(links)} links. A solid arrow points from a concept to a concept it"
        " links to. A dashed arrow points from a newer ADR to the ADR it supersedes."
        " The legend is below the graph. For an interactive view, open"
        f" `{bundle.as_posix()}/viz.html` in a browser.",
        "",
        "```mermaid",
        "flowchart LR",
    ]
    used = set()
    for number, kind in enumerate(kinds, 1):
        lines.append(f'  subgraph g{number}["{label(kind)}"]')
        for rel in groups[kind]:
            style = border(found[rel]["status"])
            used.add((kind, style))
            lines.append(f'    {ids[rel]}["{node_label(found[rel])}"]:::{class_name(kind, style)}')
        lines.append("  end")
    for source, target in links:
        lines.append(f"  {ids[source]} --> {ids[target]}")
    for newer, older, text in replaced:
        lines.append(f'  {ids[newer]} -. "{text}" .-> {ids[older]}')
    lines += class_defs(used)
    lines += [f"  style g{number} fill:none,stroke:{NEUTRAL}" for number in range(1, len(kinds) + 1)]
    lines += ["```", ""]
    lines += legend(kinds, colours, any(kind == ADR_TYPE for kind in kinds))
    lines += ["", "## Concepts", ""]
    prefix = Path(posixpath.relpath(bundle.resolve().as_posix(), output.resolve().parent.as_posix()))
    for rel, concept in found.items():
        status = f", {concept['status']}" if concept["status"] else ""
        lines.append(f"* [{concept['title']}]({(prefix / rel).as_posix()}) - {concept['type']}{status}")
    return "\n".join(lines) + "\n"


def legend(kinds: list[str], colours: dict[str, tuple[str, str]], adrs: bool) -> list[str]:
    lines = ["```mermaid", "flowchart LR", '  subgraph legend["Legend"]']
    chain, defs = [], []
    for number, kind in enumerate(kinds, 1):
        fill, text = colours[kind]
        lines.append(f'    k{number}["{label(kind)}"]:::k{number}')
        defs.append(f"  classDef k{number} fill:{fill},stroke:{NEUTRAL},stroke-width:2px,color:{text}")
        chain.append(f"k{number}")
    if adrs:
        for name, text in (("accepted", "ADR accepted"), ("proposed", "ADR proposed"),
                           ("superseded", "ADR superseded or superseded in part")):
            lines.append(f'    s{name}["{text}"]:::s{name}')
            defs.append(f"  classDef s{name} fill:none,stroke:{NEUTRAL},stroke-width:2px{BORDERS[name]}")
            chain.append(f"s{name}")
    lines.append('    la["A"] -- "A links to B" --> lb["B"]')
    chain.append("la")
    if adrs:
        lines.append('    lc["Newer ADR"] -. "supersedes" .-> ld["Older ADR"]')
        chain.append("lc")
    lines.append("    " + " ~~~ ".join(chain))
    lines.append("  end")
    plain = "la,lb" + (",lc,ld" if adrs else "")
    lines += defs + [
        f"  classDef plain fill:none,stroke:{NEUTRAL}",
        f"  class {plain} plain",
        f"  style legend fill:none,stroke:{NEUTRAL},stroke-dasharray:2 2",
        "```",
    ]
    return lines


def main() -> int:
    parser = argparse.ArgumentParser(description=(__doc__ or "").strip().splitlines()[0])
    parser.add_argument("--check", action="store_true", help="fail if the output is not current")
    parser.add_argument("--output", default=OUTPUT, help=f"output file (default: {OUTPUT})")
    parser.add_argument("bundle", nargs="?", default="knowledge")
    args = parser.parse_args()
    bundle = Path(args.bundle)
    target = Path(args.output)
    content = render(bundle, target)
    if args.check:
        current = target.read_text(encoding="utf-8") if target.exists() else ""
        if current != content:
            print(f"{target} is out of date. Run: task knowledge-graph", file=sys.stderr)
            return 1
        print(f"{target} is current.")
        return 0
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(content, encoding="utf-8")
    print(f"Wrote {target}.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
