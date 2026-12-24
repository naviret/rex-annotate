"""Operations shared by the command line and the TUI windows."""
from __future__ import annotations

import datetime as _dt

from . import markdown, names, trace
from .store import from_iso
from .rexcli import RexError


def into_name(rex, session_id: str, block_id: str) -> tuple[str, dict | None]:
    """Display name for a paste target, and its block record when Rex knows it."""
    try:
        session, block = rex.context(session_id, block_id)
    except RexError:
        return names.short_id(block_id), None
    return names.location(session, block, block_id), block


def paste(store, rex, pairs, session_id: str, block_id: str, send: bool) -> dict:
    """Paste (doc, annotation) pairs into a block and move them to history.

    Nothing moves if the paste fails.
    """
    pairs = list(pairs)
    if not pairs:
        return {"pasted": 0}
    text = markdown.render(pairs)
    rex.deliver(session_id, block_id, text, send)
    trace.mark("pasted", bytes=len(text.encode()))
    name, block = into_name(rex, session_id, block_id)
    by_session: dict[str, list[str]] = {}
    for doc, ann in pairs:
        by_session.setdefault(doc["session"]["id"], []).append(ann["id"])
    moved = 0
    for sid, ids in by_session.items():
        entry = store.move_to_history(
            sid, ids, into=block_id, sent=send, into_name=name, into_block=block if sid == session_id else None
        )
        moved += len(entry["annotations"]) if entry else 0
    trace.mark("moved to history", count=moved)
    return {"pasted": moved, "into": block_id, "into_name": name, "sent": send, "bytes": len(text.encode())}


def paste_pending(store, rex, session_id: str, block_id: str, send: bool) -> dict:
    doc = store.load(session_id)
    return paste(store, rex, markdown.pending_items(doc), session_id, block_id, send)


def when(iso: str, now: _dt.datetime | None = None) -> str:
    """Short local time: "14:03" today, "yesterday 14:03", else "Dec 18 14:03"."""
    try:
        t = from_iso(iso).astimezone()
    except (TypeError, ValueError):
        return iso or "?"
    now = (now or _dt.datetime.now()).astimezone()
    if t.date() == now.date():
        return t.strftime("%H:%M")
    if (now.date() - t.date()).days == 1:
        return "yesterday " + t.strftime("%H:%M")
    if t.year == now.year:
        return t.strftime("%b %d %H:%M")
    return t.strftime("%Y-%m-%d %H:%M")
