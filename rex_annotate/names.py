"""Display names for Rex sessions, windows and blocks."""
from __future__ import annotations

import os
import re

DEFAULT_BLOCK_LABEL = "shell"
_DEFAULT_WINDOW = re.compile(r"^Window [0-9a-fA-F]+$")


def short_id(rex_id: str | None) -> str:
    """Last 6 hex digits of a Rex ID, the way Rex shows short IDs."""
    hexes = re.sub(r"[^0-9a-fA-F]", "", (rex_id or "").split(":")[-1])
    return hexes[-6:].lower() if hexes else (rex_id or "?")


def block_name(block: dict | None, block_id: str | None = None) -> str:
    block = block or {}
    label = (block.get("label") or "").strip()
    if label and label != DEFAULT_BLOCK_LABEL:
        return label
    title = (block.get("title") or "").strip()
    if title:
        return title
    return short_id(block.get("id") or block_id)


def window_name(window: dict | None) -> str:
    window = window or {}
    label = (window.get("label") or "").strip()
    if label and not _DEFAULT_WINDOW.match(label):
        return label
    if window.get("index"):
        return f"tab {window['index']}"
    return f"window {short_id(window.get('id'))}" if window.get("id") else "window ?"


def session_name(session: dict | None) -> str:
    session = session or {}
    return (session.get("label") or "").strip() or short_id(session.get("id"))


def tilde(path: str | None, home: str | None = None) -> str:
    if not path:
        return ""
    home = home if home is not None else os.path.expanduser("~")
    if home and (path == home or path.startswith(home.rstrip("/") + "/")):
        return "~" + path[len(home.rstrip("/")):]
    return path


def location(session: dict | None, block: dict | None, block_id: str | None = None) -> str:
    """Return "session / window / block" for a block record."""
    block = block or {}
    return " / ".join([session_name(session), window_name(block.get("window")), block_name(block, block_id)])
