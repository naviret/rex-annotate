"""Curses windows: the annotate window and the manager."""
from __future__ import annotations

import curses
import os
import time

from . import app, clipboard, markdown, names, trace, tree
from .editor import TextBuffer
from .rexcli import RexError

CTRL_A, CTRL_C, CTRL_E, CTRL_R, CTRL_S, CTRL_U, CTRL_W = 1, 3, 5, 18, 19, 21, 23
ESC = 27
ENTER_KEYS = ("\n", "\r", curses.KEY_ENTER)
BACKSPACE_KEYS = ("\x7f", "\b", curses.KEY_BACKSPACE)


# Option+key arrives as ESC followed by the key (Option acts as Meta), or as a
# modified escape sequence that curses names (kLFT3 = Option+Left).
META_BACKSPACE, META_DELETE, META_LEFT, META_RIGHT = "M-Backspace", "M-Delete", "M-Left", "M-Right"
META_AFTER_ESC = {"\x7f": META_BACKSPACE, "\b": META_BACKSPACE, "b": META_LEFT, "f": META_RIGHT, "d": META_DELETE}
META_KEYNAMES = {
    b"kLFT3": META_LEFT, b"kRIT3": META_RIGHT, b"kLFT9": META_LEFT, b"kRIT9": META_RIGHT,
    b"kDC3": META_DELETE, b"kDC9": META_DELETE,
}
ESC_WAIT_MS = 50


def _named(key):
    if isinstance(key, int) and key > 255:
        try:
            return META_KEYNAMES.get(curses.keyname(key), key)
        except (ValueError, curses.error):
            return key
    return key


def read_key(scr):
    """Next key. A lone ESC stays ESC; ESC + key becomes an Option key name, or
    None when that Option key means nothing here (so it never cancels)."""
    key = _named(scr.get_wch())
    if _code(key) != ESC:
        return key
    scr.timeout(ESC_WAIT_MS)
    try:
        nxt = scr.get_wch()
    except curses.error:
        return key
    finally:
        scr.timeout(-1)
    if nxt == curses.KEY_BACKSPACE:
        return META_BACKSPACE
    if _code(nxt) == ESC:
        return key
    return META_AFTER_ESC.get(nxt) if isinstance(nxt, str) else None


def _code(key) -> int | None:
    if isinstance(key, str) and len(key) == 1:
        return ord(key)
    return key if isinstance(key, int) else None


class Screen:
    """Thin wrapper so drawing never raises when text runs off the window."""

    def __init__(self, scr):
        self.scr = scr
        self.colors = {}
        if curses.has_colors():
            try:
                curses.use_default_colors()
                bg = -1
            except curses.error:
                bg = curses.COLOR_BLACK
            for i, (name, fg) in enumerate(
                [("accent", curses.COLOR_CYAN), ("dim", curses.COLOR_WHITE), ("warn", curses.COLOR_YELLOW),
                 ("ok", curses.COLOR_GREEN), ("mark", curses.COLOR_MAGENTA)], 1
            ):
                curses.init_pair(i, fg, bg)
                self.colors[name] = curses.color_pair(i)

    def attr(self, name: str, extra: int = 0) -> int:
        return self.colors.get(name, 0) | extra | (curses.A_DIM if name == "dim" else 0)

    @property
    def size(self):
        return self.scr.getmaxyx()

    def put(self, y: int, x: int, text: str, attr: int = 0) -> None:
        h, w = self.size
        if y < 0 or y >= h or x >= w:
            return
        text = text.replace("\t", "    ")
        if len(text) > w - x:
            text = text[: max(0, w - x - 1)] + "…"
        try:
            self.scr.addstr(y, x, text, attr)
        except curses.error:
            pass

    def rule(self, y: int, title: str = "", attr: int = 0) -> None:
        _, w = self.size
        head = f"─ {title} " if title else ""
        self.put(y, 0, head + "─" * max(0, w - len(head) - 1), attr)


def _setup(scr) -> None:
    curses.raw()
    curses.noecho()
    scr.keypad(True)
    try:
        curses.curs_set(1)
    except curses.error:
        pass


def _edit_key(buf: TextBuffer, key) -> bool:
    """Apply an editing key to buf. False if the key is not an editing key."""
    code = _code(key)
    if key in ENTER_KEYS:
        buf.newline()
    elif key in BACKSPACE_KEYS:
        buf.backspace()
    elif key == curses.KEY_DC:
        buf.delete()
    elif key == curses.KEY_LEFT:
        buf.left()
    elif key == curses.KEY_RIGHT:
        buf.right()
    elif key == curses.KEY_UP:
        buf.up()
    elif key == curses.KEY_DOWN:
        buf.down()
    elif key == curses.KEY_HOME or code == CTRL_A:
        buf.home()
    elif key == curses.KEY_END or code == CTRL_E:
        buf.end()
    elif code == CTRL_U:
        buf.kill_to_start()
    elif code == CTRL_W or key == META_BACKSPACE:
        buf.delete_word()
    elif key == META_DELETE:
        buf.delete_word_forward()
    elif key == META_LEFT:
        buf.word_left()
    elif key == META_RIGHT:
        buf.word_right()
    elif isinstance(key, str) and len(key) == 1 and (key.isprintable() or key == "\t"):
        buf.insert(key)
    else:
        return False
    return True


def _draw_editor(s: Screen, buf: TextBuffer, top: int, height: int, prefix: str = "┃ ") -> tuple[int, int]:
    """Draw buf in rows top..top+height and return the cursor position."""
    _, w = s.size
    lines, crow, ccol = buf.wrapped(max(1, w - len(prefix) - 1))
    first = max(0, crow - height + 1)
    for i in range(height):
        n = first + i
        s.put(top + i, 0, prefix, s.attr("accent"))
        if n < len(lines):
            s.put(top + i, len(prefix), lines[n])
    return top + crow - first, len(prefix) + ccol


# Annotate window

class Annotate:
    def __init__(self, store, rex, session_id: str, block_id: str, where: dict | None = None, delay: float = 0.0):
        self.store, self.rex = store, rex
        self.session_id, self.block_id = session_id, block_id
        self.where, self.delay = where, delay
        self.session, self.block = {"id": session_id}, {"id": block_id}
        self.selection, self.source, self.clip_error = "", "", ""
        self.buf = TextBuffer()
        self.message = ""
        self.result = None

    def read_clipboard(self) -> None:
        try:
            with trace.span("clipboard read"):
                self.selection, self.source = clipboard.read()
            self.clip_error = ""
        except clipboard.ClipboardError as e:
            self.selection, self.source, self.clip_error = "", "", str(e)

    def pending_count(self) -> int:
        try:
            return len(self.store.load(self.session_id)["pending"])
        except Exception:  # noqa: BLE001 - only used for a status line
            return 0

    def run(self, scr) -> dict | None:
        _setup(scr)
        s = Screen(scr)
        s.put(0, 1, "rex-annotate: reading the selection…")
        scr.refresh()
        trace.mark("window drawn")
        if self.delay:
            with trace.span("wait for copy"):
                time.sleep(self.delay)
        self.read_clipboard()
        if self.where:
            # The Lua module looked these up before opening the window.
            self.session = dict(self.where.get("session") or {}, id=self.session_id)
            self.block = dict(self.where.get("block") or {}, id=self.block_id)
        else:
            try:
                self.session, self.block = self.rex.context(self.session_id, self.block_id)
            except RexError as e:
                self.message = f"Rex: {e}"
        count = self.pending_count()
        shown = False
        while True:
            self.draw(s, count)
            if not shown:
                shown = True
                trace.mark("selection shown")
            key = read_key(scr)
            if key is None:
                continue
            code = _code(key)
            if code == CTRL_S:
                if self.save():
                    return self.result
            elif code in (ESC, CTRL_C):
                return None
            elif code == CTRL_R:
                self.read_clipboard()
                self.message = "Re-read the clipboard."
            elif key == curses.KEY_RESIZE:
                pass
            else:
                _edit_key(self.buf, key)

    def save(self) -> bool:
        comment = self.buf.text.strip("\n")
        if not comment.strip() and not self.selection.strip():
            self.message = "Nothing to save: the selection and the comment are both empty."
            return False
        self.result = self.store.add(self.session_id, self.block, self.selection, comment, session=self.session)
        return True

    def draw(self, s: Screen, count: int) -> None:
        s.scr.erase()
        h, w = s.size
        where = names.location(self.session, self.block, self.block_id)
        cwd = names.tilde(self.block.get("cwd"))
        s.put(0, 1, "Annotate", s.attr("accent", curses.A_BOLD))
        s.put(0, 11, where + ("   " + cwd if cwd else ""), curses.A_BOLD)
        sel_lines = self.selection.rstrip("\n").split("\n") if self.selection else []
        if self.selection.strip():
            info = f"{len(self.selection)} chars, {len(sel_lines)} line{'s' if len(sel_lines) != 1 else ''}, from the clipboard"
        else:
            info = "empty"
        s.rule(2, f"Selection ({info})", s.attr("dim"))
        room = max(3, (h - 9) // 2)
        y = 3
        if self.selection.strip():
            for line in markdown.collapse(self.selection, room):
                marker = line.startswith("… +") and line.endswith(" lines …")
                s.put(y, 0, "┃ ", s.attr("dim"))
                s.put(y, 2, line, s.attr("warn") if marker else 0)
                y += 1
        else:
            msg = self.clip_error or "The clipboard is empty."
            s.put(y, 2, msg, s.attr("warn", curses.A_BOLD))
            s.put(y + 1, 2, "Select text in the block (Copy on Selection copies it), then press ⌘A again.", s.attr("warn"))
            s.put(y + 2, 2, "You can still save a comment on its own, or press ^R after copying.", s.attr("dim"))
            y += 3
        y += 1
        s.rule(y, "Comment", s.attr("dim"))
        footer = h - 2
        cy, cx = _draw_editor(s, self.buf, y + 1, max(1, footer - y - 2))
        s.rule(footer - 1, "", s.attr("dim"))
        keys = "⌘S save   Esc cancel   ^R re-read clipboard"
        s.put(footer, 1, keys, s.attr("accent"))
        status = self.message or f"{count} pending in this session"
        s.put(footer + 1, 1, status, s.attr("dim"))
        try:
            s.scr.move(cy, min(cx, w - 1))
        except curses.error:
            pass
        s.scr.refresh()


# Manager

HELP = ["e edit", "y copy", "c copy all", "C copy+history", "d delete", "D clear", "space mark",
        "p paste marked", "r restore", "/ filter", "Tab history", "q quit"]


def wrap_items(items, width: int, sep: str = " · ") -> list[str]:
    lines, cur = [], ""
    for item in items:
        cand = cur + sep + item if cur else item
        if cur and len(cand) > width:
            lines.append(cur)
            cur = item
        else:
            cur = cand
    return lines + ([cur] if cur else [])


class Manager:
    def __init__(self, store, rex, session_id: str, block_id: str):
        self.store, self.rex = store, rex
        self.session_id, self.block_id = session_id, block_id
        self.tab = "pending"
        self.expanded: dict = {}
        self.marks: set = set()
        self.needle = ""
        self.cursor = 0
        self.top = 0
        self.message = ""
        self.mode = "browse"  # browse, edit, filter, confirm
        self.buf = TextBuffer()
        self.editing = None
        self.confirm = None
        self.live = None
        self.docs = []
        self.roots = []
        self.rows = []
        self.result = None

    # Data

    def reload(self, keep=None) -> None:
        self.docs = self.store.load_all()
        self.roots = tree.build(self.docs, self.tab, self.session_id, self.live, self.needle)
        self.rows = tree.flatten(self.roots, self.expanded, self.default_open)
        if keep is not None:
            for i, n in enumerate(self.rows):
                if n.key == keep:
                    self.cursor = i
                    break
        self.cursor = max(0, min(self.cursor, len(self.rows) - 1))

    def default_open(self, node) -> bool:
        return bool(self.needle) or node.session_id == self.session_id or node.kind != "session"

    @property
    def node(self):
        return self.rows[self.cursor] if self.rows else None

    def current_pairs(self):
        doc = next((d for d in self.docs if d["session"]["id"] == self.session_id), None)
        return markdown.pending_items(doc) if doc else []

    # Actions

    def toggle(self, node, open_: bool | None = None) -> None:
        if node.children:
            now = self.expanded.get(node.key, self.default_open(node))
            self.expanded[node.key] = (not now) if open_ is None else open_
            self.reload(keep=node.key)

    def copy(self, pairs, what: str) -> bool:
        if not pairs:
            self.message = "Nothing to copy."
            return False
        try:
            clipboard.write(markdown.render(pairs))
        except clipboard.ClipboardError as e:
            self.message = str(e)
            return False
        self.message = f"Copied {what}."
        return True

    def mark(self, node) -> None:
        if self.tab != "pending":
            self.message = "Marks are for pending annotations."
            return
        keys = {(d["session"]["id"], a["id"]) for d, a in node.pairs}
        if keys <= self.marks:
            self.marks -= keys
        else:
            self.marks |= keys
        if node.kind == "ann":
            self.cursor = min(self.cursor + 1, len(self.rows) - 1)

    def marked_pairs(self):
        return [(d, a) for d in self.docs for a in d.get("pending", []) if (d["session"]["id"], a["id"]) in self.marks]

    def paste_marked(self) -> bool:
        pairs = self.marked_pairs()
        if not pairs and self.node is not None and self.node.kind == "ann" and self.tab == "pending":
            pairs = self.node.pairs
        if not pairs:
            self.message = "Mark annotations with space first."
            return False
        try:
            self.result = app.paste(self.store, self.rex, pairs, self.session_id, self.block_id, send=False)
        except RexError as e:
            self.message = f"Paste failed: {e}"
            return False
        return True

    def ask(self, prompt: str, action) -> None:
        self.mode, self.confirm, self.message = "confirm", action, prompt + "  y/n"

    def clear_scope(self, node) -> None:
        if self.tab != "pending":
            self.message = "D clears pending annotations; press Tab to go back to them."
            return
        if node.kind == "session":
            scope, kw = node.label, {}
        elif node.kind == "window":
            scope, kw = f"{node.label}", {"window_id": node.window_id} if node.window_id else {}
        else:
            scope, kw = names.block_name(node.doc["blocks"].get(node.block_id), node.block_id), {"block_id": node.block_id}
        if node.kind == "window" and not node.window_id:
            ids = [a["id"] for _, a in node.pairs]
            run = lambda: self.store.delete(node.session_id, ids)  # noqa: E731
        else:
            run = lambda: self.store.clear(node.session_id, **kw)  # noqa: E731
        n = len(node.pairs)
        self.ask(f"Clear {n} pending annotation{'s' if n != 1 else ''} in {scope}?", lambda: (run(), f"Cleared {n}."))

    def restore(self, node) -> None:
        if self.tab != "history":
            self.message = "r restores from history; press Tab to see it."
            return
        if node.kind == "paste":
            n = self.store.restore(node.session_id, paste_id=node.entry["id"])
        elif node.kind == "ann":
            n = self.store.restore(node.session_id, ann_ids=[node.ann["id"]])
        else:
            self.message = "Pick a paste or an annotation to restore."
            return
        self.message = f"Restored {n} to pending."
        self.reload()

    def delete(self, node) -> None:
        if node.kind != "ann":
            self.message = "d deletes one annotation; D clears everything pending in a scope."
            return
        self.store.delete(node.session_id, [node.ann["id"]])
        self.marks.discard((node.session_id, node.ann["id"]))
        self.message = "Deleted."
        self.reload()

    def start_edit(self, node) -> None:
        if self.tab != "pending":
            self.message = "Only pending annotations can be edited."
            return
        self.mode, self.editing = "edit", node
        self.buf = TextBuffer(node.ann.get("comment") or "")
        self.message = "Editing the comment: ⌘S save, Esc cancel"

    # Loop

    def run(self, scr):
        _setup(scr)
        s = Screen(scr)
        try:
            self.live = self.rex.live_sessions()
        except RexError:
            self.live = None
        self.reload(keep=(self.session_id,))
        while True:
            self.draw(s)
            key = read_key(scr)
            if self.handle(key) == "quit":
                return self.result

    def handle(self, key):
        code = _code(key)
        if key is None or key == curses.KEY_RESIZE:
            return None
        if self.mode == "edit":
            if code == CTRL_S:
                self.store.set_comment(self.editing.session_id, self.editing.ann["id"], self.buf.text.strip("\n"))
                self.mode, self.message = "browse", "Saved."
                self.reload(keep=self.editing.key)
            elif code in (ESC, CTRL_C):
                self.mode, self.message = "browse", "Edit cancelled."
            else:
                _edit_key(self.buf, key)
            return None
        if self.mode == "filter":
            if key in ENTER_KEYS:
                self.mode, self.needle = "browse", self.buf.text
                self.reload()
            elif code in (ESC, CTRL_C):
                self.mode = "browse"
            elif key not in ENTER_KEYS:
                _edit_key(self.buf, key)
            return None
        if self.mode == "confirm":
            action, self.mode, self.confirm = self.confirm, "browse", None
            if key in ("y", "Y"):
                _, self.message = action()
                self.reload()
            else:
                self.message = "Cancelled."
            return None
        return self.browse(key, code)

    def browse(self, key, code):
        node = self.node
        if key in ("q",) or code in (ESC, CTRL_C):
            if code == ESC and self.needle:
                self.needle, self.message = "", "Filter cleared."
                self.reload()
                return None
            return "quit"
        if key == "\t":
            self.tab = "history" if self.tab == "pending" else "pending"
            self.cursor = 0
            self.reload(keep=(self.session_id,))
        elif key in (curses.KEY_DOWN, "j"):
            self.cursor = min(self.cursor + 1, max(0, len(self.rows) - 1))
        elif key in (curses.KEY_UP, "k"):
            self.cursor = max(self.cursor - 1, 0)
        elif key == curses.KEY_NPAGE:
            self.cursor = min(self.cursor + 10, max(0, len(self.rows) - 1))
        elif key == curses.KEY_PPAGE:
            self.cursor = max(self.cursor - 10, 0)
        elif key in (curses.KEY_HOME, "g"):
            self.cursor = 0
        elif key in (curses.KEY_END, "G"):
            self.cursor = max(0, len(self.rows) - 1)
        elif key == "/":
            self.mode, self.buf = "filter", TextBuffer(self.needle)
        elif key == "c":
            self.copy(self.current_pairs(), "all pending in this session")
        elif key == "C":
            pairs = self.current_pairs()
            if self.copy(pairs, "all pending in this session and moved them to history"):
                self.store.move_to_history(self.session_id, [a["id"] for _, a in pairs], into="clipboard",
                                           sent=False, into_name="clipboard")
                self.reload()
        elif node is None:
            self.message = "Nothing here yet. Press ⌘A in a block to annotate a selection."
        elif key in (curses.KEY_RIGHT, "l"):
            self.toggle(node, True)
        elif key in (curses.KEY_LEFT, "h"):
            if node.children and self.expanded.get(node.key, self.default_open(node)):
                self.toggle(node, False)
            else:
                for i in range(self.cursor - 1, -1, -1):
                    if self.rows[i].depth < node.depth:
                        self.cursor = i
                        break
        elif key in ENTER_KEYS or key == "e":
            if node.kind == "ann" and (key == "e" or self.tab == "pending"):
                self.start_edit(node)
            else:
                self.toggle(node)
        elif key == "y":
            self.copy(node.pairs, f"{len(node.pairs)} annotation{'s' if len(node.pairs) != 1 else ''}")
        elif key == "d":
            self.delete(node)
        elif key == "D":
            self.clear_scope(node)
        elif key == " ":
            self.mark(node)
        elif key == "p":
            if self.paste_marked():
                return "quit"
        elif key == "r":
            self.restore(node)
        return None

    def draw(self, s: Screen) -> None:
        s.scr.erase()
        h, w = s.size
        npend = sum(len(d.get("pending", [])) for d in self.docs)
        nhist = sum(len(e.get("annotations", [])) for d in self.docs for e in d.get("history", []))
        s.put(0, 1, "rex-annotate", s.attr("accent", curses.A_BOLD))
        x = 15
        for tab, label in (("pending", f" Pending {npend} "), ("history", f" History {nhist} ")):
            s.put(0, x, label, curses.A_REVERSE | curses.A_BOLD if self.tab == tab else s.attr("dim"))
            x += len(label) + 1
        if self.needle:
            s.put(0, x + 2, f"filter: {self.needle}", s.attr("warn"))
        if self.marks:
            s.put(0, max(x + 2, w - 14), f"{len(self.marks)} marked", s.attr("mark", curses.A_BOLD))
        help_lines = wrap_items(HELP, max(20, w - 2))[:2]
        preview_h = max(4, min(10, h // 3))
        list_top, list_bottom = 2, h - preview_h - 3 - len(help_lines)
        height = max(1, list_bottom - list_top)
        if self.cursor < self.top:
            self.top = self.cursor
        elif self.cursor >= self.top + height:
            self.top = self.cursor - height + 1
        if not self.rows:
            empty = "No pending annotations." if self.tab == "pending" else "No paste history yet."
            s.put(list_top, 2, empty + ("" if self.needle else "  Press ⌘A in a block to annotate a selection."), s.attr("dim"))
        for i, node in enumerate(self.rows[self.top:self.top + height]):
            self.draw_row(s, list_top + i, node, self.top + i == self.cursor)
        y = list_bottom + 1
        s.rule(y, "Preview" if self.mode != "edit" else "Edit comment", s.attr("dim"))
        cursor_at = self.draw_preview(s, y + 1, preview_h)
        s.rule(h - 2 - len(help_lines), "", s.attr("dim"))
        for i, line in enumerate(help_lines):
            s.put(h - 1 - len(help_lines) + i, 1, line, s.attr("accent"))
        if self.mode == "filter":
            s.put(h - 1, 1, "/ ", s.attr("warn", curses.A_BOLD))
            s.put(h - 1, 3, self.buf.text)
            cursor_at = (h - 1, 3 + self.buf.col)
        else:
            s.put(h - 1, 1, self.message, s.attr("warn" if self.mode == "confirm" else "dim"))
        try:
            curses.curs_set(1 if cursor_at else 0)
            if cursor_at:
                s.scr.move(cursor_at[0], min(cursor_at[1], w - 1))
        except curses.error:
            pass
        s.scr.refresh()

    def draw_row(self, s: Screen, y: int, node, selected: bool) -> None:
        indent = "  " * node.depth
        if node.children:
            open_ = self.expanded.get(node.key, self.default_open(node))
            arrow = "▾ " if open_ else "▸ "
        else:
            arrow = "  "
        attr = curses.A_REVERSE if selected else 0
        if node.kind == "ann":
            marked = (node.session_id, node.ann["id"]) in self.marks
            bullet = "● " if marked else "  "
            text = f"{indent}{bullet}{node.ann['id']:<4} {node.detail:>14}  {node.label}"
            color = s.attr("mark", curses.A_BOLD) if marked else 0
        else:
            count = f"  ({len(node.pairs)})"
            detail = f"  {node.detail}" if node.detail else ""
            text = f"{indent}{arrow}{node.label}{detail}{count}"
            color = curses.A_BOLD if node.kind in ("session", "paste") else 0
            if node.closed:
                color = s.attr("dim")
        _, w = s.size
        s.put(y, 0, text.ljust(w - 1) if selected else text, attr | color)

    def draw_preview(self, s: Screen, top: int, height: int):
        node = self.node
        if self.mode == "edit":
            return _draw_editor(s, self.buf, top, height)
        if node is None:
            return None
        if node.kind != "ann":
            where = {
                "session": "this session" if node.session_id == self.session_id else "session",
                "window": "window", "block": "block", "paste": "paste",
            }[node.kind]
            s.put(top, 2, f"{len(node.pairs)} annotation{'s' if len(node.pairs) != 1 else ''} in {where} {node.label}",
                  s.attr("dim"))
            if node.kind == "block" and node.detail:
                s.put(top + 1, 2, node.detail, s.attr("dim"))
            return None
        block = node.doc.get("blocks", {}).get(node.ann["block"], {})
        s.put(top, 2, names.location(node.doc.get("session"), block, node.ann["block"]), s.attr("dim"))
        y = top + 1
        comment = (node.ann.get("comment") or "").split("\n")
        room = max(1, height - 1 - min(len(comment), max(1, height // 3)))
        if (node.ann.get("selection") or "").strip():
            for line in markdown.collapse(node.ann["selection"], room):
                s.put(y, 0, "┃ ", s.attr("dim"))
                s.put(y, 2, line)
                y += 1
        for line in comment:
            if y >= top + height:
                break
            s.put(y, 0, "> " + line, s.attr("ok"))
            y += 1
        return None


def run_annotate(store, rex, session_id: str, block_id: str, where: dict | None = None, delay: float = 0.0):
    os.environ.setdefault("ESCDELAY", "25")
    return curses.wrapper(Annotate(store, rex, session_id, block_id, where, delay).run)


def run_manager(store, rex, session_id: str, block_id: str):
    os.environ.setdefault("ESCDELAY", "25")
    return curses.wrapper(Manager(store, rex, session_id, block_id).run)
