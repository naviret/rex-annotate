"""Render annotations as Markdown for pasting into a terminal program."""
from __future__ import annotations

import re

from . import names
from .store import time_key

HEADING = "## Annotations on terminal selections"


def fence_for(text: str) -> str:
    longest = max((len(m) for m in re.findall(r"`+", text)), default=0)
    return "`" * max(3, longest + 1)


def group_by_block(items):
    """Order (doc, ann) pairs by block, blocks in order of first capture."""
    order, groups = [], {}
    for doc, ann in sorted(items, key=lambda p: time_key(p[1].get("captured_at", ""))):
        key = (doc["session"]["id"], ann["block"])
        if key not in groups:
            groups[key] = []
            order.append(key)
        groups[key].append((doc, ann))
    return [pair for key in order for pair in groups[key]]


def annotation_md(n: int, doc: dict, ann: dict, home: str | None = None) -> str:
    block = doc.get("blocks", {}).get(ann["block"], {})
    where = names.location(doc.get("session"), block, ann["block"])
    cwd = names.tilde(block.get("cwd"), home)
    out = [f"### Annotation {n} ({where}{', ' + cwd if cwd else ''})"]
    selection = (ann.get("selection") or "").rstrip("\n")
    if selection:
        fence = fence_for(selection)
        out += ["Comment on:", fence, selection, fence]
    comment = (ann.get("comment") or "").strip("\n")
    if comment:
        out += ["> " + line if line else ">" for line in comment.split("\n")]
    return "\n".join(out)


def render(items, home: str | None = None) -> str:
    """Markdown for (doc, annotation) pairs, grouped by block."""
    pairs = group_by_block(items)
    if not pairs:
        return ""
    parts = [HEADING]
    parts += [annotation_md(i, doc, ann, home) for i, (doc, ann) in enumerate(pairs, 1)]
    return "\n\n".join(parts)


def pending_items(doc: dict):
    return [(doc, a) for a in doc.get("pending", [])]


def collapse(text: str, max_lines: int) -> list[str]:
    """First and last lines of a long text with a "+N lines" marker between."""
    lines = (text or "").rstrip("\n").split("\n")
    if max_lines < 3:
        max_lines = 3
    if len(lines) <= max_lines:
        return lines
    head = (max_lines - 1) // 2
    tail = max_lines - 1 - head
    hidden = len(lines) - head - tail
    return lines[:head] + [f"… +{hidden} lines …"] + lines[len(lines) - tail:]
