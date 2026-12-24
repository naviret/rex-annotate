"""The manager's tree: session, then window, then block (or paste), then annotations."""
from __future__ import annotations

from dataclasses import dataclass, field

from . import app, names
from .store import time_key


@dataclass
class Node:
    kind: str  # session, window, block, paste, ann
    key: tuple
    label: str
    doc: dict
    depth: int = 0
    detail: str = ""
    ann: dict | None = None
    entry: dict | None = None
    window_id: str | None = None
    block_id: str | None = None
    closed: bool = False
    index: int = 0
    children: list = field(default_factory=list)
    pairs: list = field(default_factory=list)  # every (doc, ann) at or under this node

    @property
    def session_id(self) -> str:
        return self.doc["session"]["id"]


def matches(doc: dict, ann: dict, needle: str) -> bool:
    if not needle:
        return True
    block = doc.get("blocks", {}).get(ann["block"], {})
    hay = "\n".join(
        [ann.get("selection") or "", ann.get("comment") or "", names.location(doc.get("session"), block, ann["block"]),
         block.get("cwd") or ""]
    )
    return needle.lower() in hay.lower()


def _ann_node(doc, ann, depth, entry=None) -> Node:
    first = next((ln.strip() for ln in (ann.get("selection") or "").split("\n") if ln.strip()), "")
    comment = next((ln.strip() for ln in (ann.get("comment") or "").split("\n") if ln.strip()), "")
    label = f'"{first}"' if first else "(no selection)"
    if comment:
        label += f"  - {comment}"
    return Node(
        "ann", (doc["session"]["id"], "ann", ann["id"]), label, doc, depth,
        detail=app.when(ann.get("captured_at", "")), ann=ann, entry=entry, block_id=ann["block"], pairs=[(doc, ann)],
    )


def _last_activity(doc: dict) -> tuple:
    stamps = [a.get("captured_at", "") for a in doc.get("pending", [])]
    stamps += [e.get("pasted_at", "") for e in doc.get("history", [])]
    return max((time_key(s) for s in stamps), default=time_key(""))


def build(docs, tab: str, current: str | None, live: dict | None, needle: str = "") -> list[Node]:
    """Root session nodes for the pending or history tab."""
    roots = []
    for doc in docs:
        sid = doc["session"]["id"]
        session = dict(doc["session"])
        if live and live.get(sid):
            session["label"] = live[sid]
        closed = live is not None and sid not in live
        label = names.session_name(session) + ("  (closed)" if closed else "")
        root = Node("session", (sid,), label, doc, closed=closed)
        if tab == "pending":
            _pending_children(root, doc, needle)
        else:
            _history_children(root, doc, needle)
        if root.pairs:
            roots.append(root)

    roots.sort(key=lambda n: _last_activity(n.doc), reverse=True)
    return sorted(roots, key=lambda n: (n.session_id != current, n.closed))


def _pending_children(root: Node, doc: dict, needle: str) -> None:
    sid = doc["session"]["id"]
    windows: dict = {}
    for ann in doc.get("pending", []):
        if not matches(doc, ann, needle):
            continue
        block = doc.get("blocks", {}).get(ann["block"], {})
        win = block.get("window") or {}
        wkey = win.get("id") or "?"
        if wkey not in windows:
            windows[wkey] = Node("window", (sid, "w", wkey), names.window_name(win) if win else "window ?", doc, 1,
                                 window_id=win.get("id"), index=win.get("index") or 10**6)
        wnode = windows[wkey]
        bnode = next((b for b in wnode.children if b.block_id == ann["block"]), None)
        if bnode is None:
            bnode = Node("block", (sid, "b", ann["block"]), names.block_name(block, ann["block"]), doc, 2,
                         detail=names.tilde(block.get("cwd")), window_id=win.get("id"), block_id=ann["block"])
            wnode.children.append(bnode)
        bnode.children.append(_ann_node(doc, ann, 3))
        for n in (root, wnode, bnode):
            n.pairs.append((doc, ann))
    root.children = sorted(windows.values(), key=lambda w: w.index)


def _history_children(root: Node, doc: dict, needle: str) -> None:
    sid = doc["session"]["id"]
    for entry in reversed(doc.get("history", [])):
        anns = [a for a in entry.get("annotations", []) if matches(doc, a, needle)]
        if not anns:
            continue
        target = entry.get("into_name") or names.short_id(entry.get("into"))
        how = "pasted + Enter" if entry.get("sent") else "pasted only"
        label = f"Pasted {app.when(entry.get('pasted_at', ''))} → {target} ({how})"
        pnode = Node("paste", (sid, "p", entry["id"]), label, doc, 1, entry=entry)
        for ann in anns:
            pnode.children.append(_ann_node(doc, ann, 2, entry))
            pnode.pairs.append((doc, ann))
            root.pairs.append((doc, ann))
        root.children.append(pnode)


def flatten(roots, expanded: dict, default_open) -> list[Node]:
    """Visible nodes in order. expanded maps node key to open or closed."""
    out = []

    def walk(n: Node):
        out.append(n)
        if n.children and expanded.get(n.key, default_open(n)):
            for c in n.children:
                walk(c)

    for r in roots:
        walk(r)
    return out
