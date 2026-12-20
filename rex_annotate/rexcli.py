"""Talk to the Rex server through the rex command-line tool."""
from __future__ import annotations

import json
import os
import subprocess
import sys
import urllib.parse

from . import trace

# Where the Rex app keeps the server it runs, and the copy inside the app.
SERVER_CLI = "Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/Rex Server.app/Contents/MacOS/rex"
BUNDLE_CLI = "Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex"
TERMINAL = "com.superlogical.terminal"


class RexError(Exception):
    pass


def _is_exe(path: str) -> bool:
    return os.path.isfile(path) and os.access(path, os.X_OK)


def _has_exact(dirname: str, name: str) -> bool:
    # On a case-insensitive filesystem "rex" also matches the app binary "Rex",
    # so only accept a directory entry spelled exactly "rex".
    try:
        return name in os.listdir(dirname)
    except OSError:
        return False


def find_rex(env=None, platform: str | None = None) -> str | None:
    """The rex CLI.

    $REX_ANNOTATE_REX, then $REX_BIN_DIR/rex and PATH (Rex sets both in every
    terminal it opens, which is where this runs), then on macOS the server the
    app runs and the copy inside the app, for commands run outside Rex.
    """
    env = os.environ if env is None else env
    platform = platform or sys.platform
    override = env.get("REX_ANNOTATE_REX")
    if override:
        return override if _is_exe(override) else None
    dirs = [env.get("REX_BIN_DIR") or ""] + (env.get("PATH") or "").split(os.pathsep)
    for d in dirs:
        if d and _has_exact(d, "rex") and _is_exe(os.path.join(d, "rex")):
            return os.path.join(d, "rex")
    if platform == "darwin":
        home = env.get("HOME") or os.path.expanduser("~")
        for path in (os.path.join(home, SERVER_CLI), os.path.join("/Applications", BUNDLE_CLI),
                     os.path.join(home, "Applications", BUNDLE_CLI)):
            if _is_exe(path):
                return path
    return None


class Rex:
    def __init__(self, exe: str | None = None, timeout: float = 10.0):
        self.exe = exe or find_rex()
        self.timeout = timeout

    def call(self, method: str, args: dict | None = None, session: str | None = None):
        if not self.exe:
            raise RexError("rex CLI not found; set REX_ANNOTATE_REX to its path")
        argv = [self.exe, "--autostart=false", "api", "call"]
        if session:
            argv += ["-s", session]
        argv += [method, "-"]
        name = method + (" " + args["method"] if method == "block.method" and args and "method" in args else "")
        try:
            with trace.span("rex " + name):
                res = subprocess.run(
                    argv, input=json.dumps(args or {}).encode(), capture_output=True, timeout=self.timeout
                )
        except (OSError, subprocess.TimeoutExpired) as e:
            raise RexError(f"{method}: {e}") from e
        if res.returncode != 0:
            raise RexError(f"{method}: {res.stderr.decode('utf-8', 'replace').strip() or 'exit ' + str(res.returncode)}")
        out = res.stdout.decode("utf-8", "replace").strip()
        return json.loads(out) if out else {}

    def block_method(self, session_id: str, block_id: str, method: str, args: dict | None = None):
        return self.call(
            "block.method",
            {"session_id": session_id, "block_id": block_id, "method": method, "args": args or {}},
            session=session_id,
        )

    def view(self, session_id: str) -> dict:
        return self.call("session.view", {"session_id": session_id}, session=session_id)

    def live_sessions(self) -> dict:
        """Map of live session ID to label."""
        res = self.call("session.list")
        return {s["session_id"]: s.get("label", "") for s in res.get("sessions") or []}

    def context(self, session_id: str, block_id: str) -> tuple[dict, dict]:
        """(session, block) records for a block, with whatever Rex could tell."""
        session = {"id": session_id}
        block = {"id": block_id}
        try:
            v = self.view(session_id)
            session["label"] = v.get("label", "")
            for i, w in enumerate(v.get("windows") or [], 1):
                for layer in w.get("layers") or []:
                    for b in layer.get("blocks") or []:
                        if b.get("block_id") == block_id:
                            block["label"] = b.get("label", "")
                            block["window"] = {"id": w.get("window_id"), "label": w.get("label", ""), "index": i}
        except RexError:
            pass
        try:
            block["title"] = self.block_method(session_id, block_id, "title").get("title", "")
        except RexError:
            pass
        block["cwd"] = self.cwd(session_id, block_id)
        return session, block

    def cwd(self, session_id: str, block_id: str) -> str:
        try:
            fg = self.block_method(session_id, block_id, "process").get("foreground") or {}
            if fg.get("cwd"):
                return fg["cwd"]
        except RexError:
            pass
        try:
            pwd = self.block_method(session_id, block_id, "pwd").get("pwd") or ""
        except RexError:
            return ""
        if pwd.startswith("file://"):
            return urllib.parse.unquote(urllib.parse.urlparse(pwd).path)
        return pwd

    def deliver(self, session_id: str, block_id: str, text: str, send: bool) -> None:
        """Paste text into a terminal block, then press Enter if send is set."""
        base = {"session_id": session_id, "block_id": block_id}
        self.call("block.event", dict(base, event={"type": "paste", "payload": {"text": text}}), session=session_id)
        if send:
            self.call("block.event", dict(base, event={"type": "key", "payload": {"key": "enter"}}), session=session_id)
