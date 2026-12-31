#!/usr/bin/env python3
"""Integration test of rex-annotate against a headless Rex server on Linux.

No Rex app is connected. The script starts its own X server (Xvfb) for the
clipboard and its own Rex server, both in a temporary directory, loads a config
that requires the plugin, and drives the plugin's actions with `rex do` and its
windows with `rex send` and `rex send-key`. Everything it starts is stopped and
removed at the end.

Needs bin/rex-annotate, which install.sh builds, and on PATH: rex, Xvfb, xclip,
python3.

    python3 tests/integration/headless/run.py [--keep]

It refuses to run outside Linux, so it never reaches a Rex server on a desktop.
"""
from __future__ import annotations

import argparse
import json
import os
import secrets
import shutil
import signal
import subprocess
import sys
import tempfile
import time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
BIN = os.path.join(ROOT, "bin", "rex-annotate")

ANNOTATE_LABEL = "rex-annotate"
MANAGER_LABEL = "rex-annotate manager"
HEADING = "## Annotations on terminal selections"
# What `rex do` prints when an action queued a client action and no client exists.
NO_CLIENT = "client action was not delivered"
# The comment of an annotation whose paste works, but where pressing Enter afterwards fails.
ENTER_FAILS = "enter fails"
ENTER_FAILS_CONFIG = f"""
local call, pasted = rex.call, ""
rex.call = function(method, args, ...)
  local event = method == "block.event" and args.event or {{}}
  if event.type == "paste" then
    pasted = event.payload.text
  elseif event.type == "key" and pasted:find("{ENTER_FAILS}", 1, true) then
    return nil, "refused by the test"
  end
  return call(method, args, ...)
end
"""


class Fail(Exception):
    pass


class Harness:
    def __init__(self, keep: bool):
        self.keep = keep
        self.tmp = tempfile.mkdtemp(prefix="rex-annotate-it-")
        self.data = os.path.join(self.tmp, "data")
        self.config = os.path.join(self.tmp, "config", "rex", "init.lua")
        self.socket = os.path.join(self.tmp, "server.sock")
        self.procs: list[subprocess.Popen] = []
        self.session = self.block = self.store_path = None
        self.steps: list[tuple[str, bool, str]] = []
        self.env = dict(os.environ)
        for name in ("REX_CONFIG", "REX_BLOCK", "REX_CLIENT", "REX_ANNOTATE_DIR", "WAYLAND_DISPLAY"):
            self.env.pop(name, None)
        run_dir = os.path.join(self.tmp, "run")
        os.makedirs(run_dir, mode=0o700)
        self.env.update(
            XDG_CONFIG_HOME=os.path.join(self.tmp, "config"),
            XDG_STATE_HOME=os.path.join(self.tmp, "state"),
            XDG_DATA_HOME=os.path.join(self.tmp, "xdg-data"),
            XDG_RUNTIME_DIR=run_dir,
            REX_SERVER=self.socket,
        )

    # Processes

    def run(self, *args, input_: str | None = None, check: bool = True, timeout: float = 20):
        res = subprocess.run(["rex", "--autostart=false", *args], input=(input_ or "").encode(),
                             capture_output=True, timeout=timeout, env=self.env)
        out, err = res.stdout.decode("utf-8", "replace"), res.stderr.decode("utf-8", "replace")
        if check and res.returncode != 0:
            raise Fail(f"rex {' '.join(args)}: exit {res.returncode}: {err.strip() or out.strip()}")
        return res.returncode, out, err

    def out(self, *args, **kw) -> str:
        return self.run(*args, **kw)[1]

    def api(self, method: str, args: dict, session: str | None = None):
        extra = ["-s", session] if session else []
        text = self.out("api", "call", *extra, method, "-", input_=json.dumps(args))
        return json.loads(text) if text.strip() else {}

    def start_x(self) -> None:
        r, w = os.pipe()
        log = open(os.path.join(self.tmp, "xvfb.log"), "wb")
        p = subprocess.Popen(["Xvfb", "-displayfd", str(w), "-screen", "0", "1024x768x24", "-nolisten", "tcp"],
                             pass_fds=(w,), stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        os.close(w)
        self.procs.append(p)
        with os.fdopen(r) as f:
            display = f.readline().strip()
        if not display:
            raise Fail("Xvfb did not report a display")
        self.env["DISPLAY"] = ":" + display

    def start_server(self) -> None:
        log = open(os.path.join(self.tmp, "server.log"), "wb")
        p = subprocess.Popen(["rex", "server", "run", "--restore=false", "--state-dir", self.env["XDG_STATE_HOME"],
                              "--listen", "unix://" + self.socket, "--config", self.config],
                             env=self.env, stdin=subprocess.DEVNULL, stdout=log, stderr=log,
                             start_new_session=True)
        self.procs.append(p)
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            if p.poll() is not None:
                raise Fail(f"rex server exited with {p.returncode}: {self.server_log()[-600:]}")
            if self.run("whoami", check=False, timeout=5)[0] == 0:
                return
            time.sleep(0.1)
        raise Fail("rex server did not answer within 10 s")

    def server_log(self) -> str:
        try:
            with open(os.path.join(self.tmp, "server.log"), encoding="utf-8", errors="replace") as f:
                return f.read()
        except OSError:
            return ""

    def rex_annotate(self, *args) -> str:
        r = subprocess.run([BIN, "--data-dir", self.data, *args], env=self.env, capture_output=True, text=True, timeout=20)
        if r.returncode != 0:
            raise Fail(f"rex-annotate {args[0]}: {r.stderr.strip()}")
        return r.stdout.strip()

    # Rex views

    def blocks(self) -> list[dict]:
        view = self.api("session.view", {"session_id": self.session}, session=self.session)
        return [b for w in view.get("windows") or [] for layer in w.get("layers") or []
                for b in layer.get("blocks") or []]

    def wait_block(self, label: str, present: bool = True, timeout: float = 6.0) -> str | None:
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            found = [b["block_id"] for b in self.blocks() if b.get("label") == label]
            if present and found:
                return found[0]
            if not present and not found:
                return None
            time.sleep(0.1)
        raise Fail(f"block {label!r} {'never opened' if present else 'never closed'} within {timeout:.0f} s")

    def capture(self, block: str) -> str:
        return self.out("capture", "-s", self.session, "-b", block, "--unwrap")

    def wait_screen(self, block: str, *needles: str, timeout: float = 6.0) -> str:
        deadline = time.monotonic() + timeout
        text = ""
        while time.monotonic() < deadline:
            text = self.capture(block)
            if all(n in text for n in needles):
                return text
            time.sleep(0.1)
        missing = [n for n in needles if n not in text]
        raise Fail(f"screen of {block} never showed {missing!r}; last screen:\n{text[-800:]}")

    def send(self, block: str, text: str) -> None:
        self.run("send", "-s", self.session, "-b", block, text)

    def send_key(self, block: str, *keys: str) -> None:
        self.run("send-key", "-s", self.session, "-b", block, *keys)

    def do(self, action: str) -> tuple[int, dict, str]:
        code, out, err = self.run("do", "-s", self.session, "-b", self.block, action, "--json", check=False)
        try:
            result = json.loads(out) if out.strip() else {}
        except ValueError:
            result = {"raw": out}
        return code, result, err.strip()

    def store(self) -> dict:
        if not os.path.exists(self.store_path):
            return {"pending": [], "history": []}
        with open(self.store_path, encoding="utf-8") as f:
            return json.load(f)

    def wait_store(self, pending: int, history: int, timeout: float = 5.0) -> dict:
        deadline = time.monotonic() + timeout
        while True:
            doc = self.store()
            if len(doc["pending"]) == pending and len(doc["history"]) == history:
                return doc
            if time.monotonic() > deadline:
                raise Fail(f"store has {len(doc['pending'])} pending and {len(doc['history'])} in history, "
                           f"expected {pending} and {history}")
            time.sleep(0.1)

    def clipboard_set(self, text: str) -> None:
        # xclip stays behind to own the selection; give it no pipes to hold open.
        subprocess.run(["xclip", "-selection", "clipboard"], input=text.encode(), env=self.env,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=True, timeout=5)

    def clipboard_get(self) -> str:
        return subprocess.run(["xclip", "-selection", "clipboard", "-o"], env=self.env, capture_output=True,
                              timeout=5).stdout.decode("utf-8", "replace")

    # Steps

    def step(self, name: str, fn) -> None:
        t = time.monotonic()
        try:
            detail = fn() or ""
        except Fail as e:
            self.steps.append((name, False, str(e)))
            raise
        self.steps.append((name, True, f"{detail} ({(time.monotonic() - t) * 1000:.0f} ms)".strip()))

    def setup_server(self) -> str:
        os.makedirs(os.path.dirname(self.config))
        os.symlink(os.path.join(ROOT, "lua", "rex-annotate"), os.path.join(os.path.dirname(self.config), "rex-annotate"))
        with open(self.config, "w", encoding="utf-8") as f:
            f.write(ENTER_FAILS_CONFIG)
            f.write(f'require("rex-annotate").setup{{ data_dir = {json.dumps(self.data)} }}\n')
        _, out, _ = self.run("config", "check", self.config)
        for want in ("bindings: 4", "actions: 4"):
            if want not in out:
                raise Fail(f"rex config check lacks {want!r}:\n{out}")
        self.start_x()
        self.start_server()
        version = self.out("version").splitlines()[0]
        actions = self.out("actions")
        missing = [a for a in ("rex_annotate", "rex_annotate_manager", "rex_annotate_send", "rex_annotate_paste")
                   if a not in actions]
        if missing:
            raise Fail(f"server does not list {missing}")
        return f"{version}, config check ok, 4 actions on DISPLAY {self.env['DISPLAY']}"

    def setup_session(self) -> str:
        out = json.loads(self.out("new", "it-" + secrets.token_hex(3), "--json"))
        self.session = out["session_id"]
        self.block = out["initial_windows"][0]["block_ids"][0]
        self.store_path = self.rex_annotate("path", "--session", self.session)
        self.marker = f"IT-MARK-{secrets.token_hex(4)}"
        time.sleep(0.5)  # let the shell print its prompt
        self.send(self.block, f"echo {self.marker}")
        self.send_key(self.block, "enter")
        self.wait_screen(self.block, self.marker)
        return f"{self.session} {self.block}"

    def seed_clipboard(self) -> str:
        self.selection = f"{self.marker} first line\nsecond line"
        self.clipboard_set(self.selection)
        got = self.clipboard_get()
        if got != self.selection:
            raise Fail(f"clipboard reads back {got!r}")
        return f"seeded {len(self.selection)} chars"

    def open_annotate(self) -> str:
        code, result, err = self.do("rex_annotate")
        # With no client, the queued pane.copy is not delivered and `rex do` exits 1,
        # but the action itself has run and opened the window.
        if code != 0 and NO_CLIENT not in err:
            raise Fail(f"rex do rex_annotate: exit {code}: {err}")
        if "layer_id" not in result:
            raise Fail(f"rex do rex_annotate returned {result}")
        self.layer = self.wait_block(ANNOTATE_LABEL)
        self.wait_screen(self.layer, "Annotate", self.marker, "second line")
        note = f"exit {code}" + (f" ({err.splitlines()[-1]})" if code else "")
        return f"window {self.layer} shows the clipboard; rex do {note}"

    def save(self) -> str:
        self.comment = "looks wrong on CI"
        self.send(self.layer, self.comment)
        self.wait_screen(self.layer, self.comment)
        self.send_key(self.layer, "ctrl+s")
        self.wait_block(ANNOTATE_LABEL, present=False)
        doc = self.wait_store(1, 0)
        ann = doc["pending"][0]
        if ann["selection"] != self.selection:
            raise Fail(f"saved selection is {ann['selection']!r}")
        if ann["comment"] != self.comment:
            raise Fail(f"saved comment is {ann['comment']!r}")
        if ann["block"] != self.block:
            raise Fail(f"saved block is {ann['block']}, expected {self.block}")
        return f"Ctrl+S saved {ann['id']}, window closed"

    def paste(self) -> str:
        code, result, err = self.do("rex_annotate_paste")
        if code != 0:
            raise Fail(f"rex do rex_annotate_paste: exit {code}: {err}")
        self.wait_screen(self.block, HEADING, "> " + self.comment, self.marker + " first line")
        doc = self.wait_store(0, 1)
        if doc["history"][0]["pressed_enter"]:
            raise Fail("the paste was recorded as followed by Enter")
        self.send_key(self.block, "ctrl+c")
        return f"{result.get('message', '')!s}; moved to history"

    def add(self, comment: str) -> None:
        self.rex_annotate("add", "--session", self.session, "--block", self.block,
                          "--comment", comment, "--selection", "picked text")

    def send_enter(self) -> str:
        # A second annotation through the CLI, then paste-and-send into cat.
        self.add("send me")
        out = os.path.join(self.tmp, "sent.txt")
        self.send(self.block, f"cat > {out}")
        self.send_key(self.block, "enter")
        time.sleep(0.3)
        code, result, err = self.do("rex_annotate_send")
        if code != 0:
            raise Fail(f"rex do rex_annotate_send: exit {code}: {err}")
        doc = self.wait_store(0, 2)
        time.sleep(0.3)
        self.send_key(self.block, "ctrl+d")
        deadline = time.monotonic() + 5
        got = ""
        while time.monotonic() < deadline:
            if os.path.exists(out):
                with open(out, encoding="utf-8") as f:
                    got = f.read()
            if "> send me" in got and got.endswith("\n"):
                break
            time.sleep(0.1)
        if HEADING not in got or "> send me" not in got:
            raise Fail(f"cat did not receive the Markdown: {got[:300]!r}")
        if not got.endswith("\n"):
            raise Fail("Enter was not pressed after the paste")
        if not doc["history"][-1]["pressed_enter"]:
            raise Fail("the paste was not recorded as followed by Enter")
        return f"{result.get('message', '')!s}; cat got {len(got)} bytes ending in a newline"

    def enter_fails(self) -> str:
        self.add(ENTER_FAILS)
        code, _, err = self.do("rex_annotate_send")
        if code == 0 or "could not press Enter" not in err:
            raise Fail(f"rex do rex_annotate_send did not report the failed Enter: exit {code}: {err}")
        self.wait_screen(self.block, "> " + ENTER_FAILS)
        doc = self.wait_store(0, 3)
        if doc["history"][-1]["pressed_enter"]:
            raise Fail("the paste was recorded as followed by Enter")
        self.send_key(self.block, "ctrl+c")
        return "reported; the annotation still moved to history, as pasted only"

    def manager(self) -> str:
        code, result, err = self.do("rex_annotate_manager")
        if code != 0:
            raise Fail(f"rex do rex_annotate_manager: exit {code}: {err}")
        layer = self.wait_block(MANAGER_LABEL)
        self.wait_screen(layer, "Pending")
        self.send(layer, "q")
        self.wait_block(MANAGER_LABEL, present=False)
        return "manager opened; q closed it"

    def manager_copy(self) -> str:
        # Restore the last paste, then copy the session's pending annotations with c.
        self.rex_annotate("restore-from-history", "--session", self.session, "--ids", "a1")
        self.clipboard_set("before copy")
        self.do("rex_annotate_manager")
        layer = self.wait_block(MANAGER_LABEL)
        self.wait_screen(layer, "Pending")
        self.send(layer, "c")
        try:
            screen = self.wait_screen(layer, "Copied", timeout=8)
        except Fail:
            screen = self.capture(layer)
            raise Fail("the manager did not say Copied; status line: "
                       + " | ".join(ln.strip() for ln in screen.splitlines()[-3:] if ln.strip()))
        finally:
            self.send(layer, "q")
        got = self.clipboard_get()
        if HEADING not in got or "> " + self.comment not in got:
            raise Fail(f"clipboard holds {got[:200]!r}")
        return "c copied the Markdown to the X clipboard"

    def focused(self) -> str:
        view = self.api("session.view", {"session_id": self.session}, session=self.session)
        return next(w["focused_block_id"] for w in view["windows"] if w["window_id"] == view["active_window_id"])

    def focus(self, block: str) -> None:
        self.api("session.focus_block", {"session_id": self.session, "block_id": block}, session=self.session)

    def focus_returns(self) -> str:
        # Rex focuses the last pane when a program exits, so the action starts from the first one.
        split = self.api("session.new_split", {
            "session_id": self.session, "anchor_id": self.block, "direction": "horizontal", "side": "after",
            "layout": {"block": {"flavor": "com.superlogical.terminal.shell"}}}, session=self.session)
        other = split["block_ids"][0]
        for action, label, shown, key in (("rex_annotate", ANNOTATE_LABEL, "Annotate", "escape"),
                                          ("rex_annotate_manager", MANAGER_LABEL, "Pending", "q")):
            # The pane focused while the window is open, if any, and the one focused after it closes.
            for moved_to, want in ((None, self.block), (other, other)):
                self.focus(self.block)
                self.do(action)
                layer = self.wait_block(label)
                self.wait_screen(layer, shown)
                if self.focused() != layer:
                    raise Fail(f"{label} opened without the focus")
                if moved_to:
                    self.focus(moved_to)
                self.send_key(layer, key)
                self.wait_block(label, present=False)
                if self.focused() != want:
                    raise Fail(f"{label} closed and left the focus on {self.focused()}, expected {want}")
        return "both windows gave it back to the first of two panes, and left it on a pane focused meanwhile"

    def cleanup(self) -> None:
        if self.procs:
            self.run("server", "stop", check=False, timeout=10)
        for p in reversed(self.procs):
            if p.poll() is None:
                p.send_signal(signal.SIGTERM)
                try:
                    p.wait(5)
                except subprocess.TimeoutExpired:
                    p.kill()
        if self.keep:
            print(f"kept {self.tmp}")
        else:
            shutil.rmtree(self.tmp, ignore_errors=True)

    def main(self) -> int:
        ok = True
        t0 = time.monotonic()
        try:
            self.step("server and config", self.setup_server)
            self.step("session", self.setup_session)
            self.step("seed the clipboard", self.seed_clipboard)
            self.step("annotate action opens the window", self.open_annotate)
            self.step("type a comment and save (Ctrl+S)", self.save)
            self.step("paste action", self.paste)
            self.step("send action (paste and Enter)", self.send_enter)
            self.step("send action when Enter fails", self.enter_fails)
            self.step("manager action", self.manager)
            self.step("manager copy (c)", self.manager_copy)
            self.step("focus after a window closes", self.focus_returns)
        except Fail as e:
            ok = False
            if not self.steps or self.steps[-1][1]:
                self.steps.append(("setup", False, str(e)))
            log = self.server_log()
            if log:
                print("--- last server log lines ---\n" + "\n".join(log.splitlines()[-15:]))
        finally:
            self.cleanup()
        for name, passed, detail in self.steps:
            print(f"{'PASS' if passed else 'FAIL'}  {name}: {detail}")
        print(f"total {time.monotonic() - t0:.1f} s")
        return 0 if ok else 1


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("--keep", action="store_true", help="keep the temporary directory and its logs")
    a = p.parse_args()
    if not sys.platform.startswith("linux"):
        print("The headless test runs on Linux only (it starts its own Rex server and X server)", file=sys.stderr)
        return 2
    for tool in ("rex", "Xvfb", "xclip"):
        if not shutil.which(tool):
            print(f"headless test: {tool} not found on PATH", file=sys.stderr)
            return 2
    if not os.path.exists(BIN):
        print("headless test: bin/rex-annotate isn't built; run install.sh", file=sys.stderr)
        return 2
    return Harness(a.keep).main()


if __name__ == "__main__":
    sys.exit(main())
