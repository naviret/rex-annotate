#!/usr/bin/env python3
"""End-to-end test of the installed plugin in the running Rex app (macOS only).

It presses the plugin's keys the way a person does (CoreGraphics key events), so
the actions run from the app with ctx.origin == "key". It works in a session of
its own and removes it afterwards, with that session's store file.

Needs: Rex running with rex-annotate loaded, bin/rex-annotate, which install.sh
builds, and Accessibility (to post keys) plus Automation of System Events (to
check Rex is in front) for the terminal app this runs in. While it runs, Rex
comes to the front and keys are typed into it; don't type until it switches back.

    python3 tests/integration/app/run.py [--measure N] [--keep] [--back-to APP]

With --measure N it then repeats annotate → save → paste N times and prints how
long each part takes, as seen from outside (key press to window, to selection,
to pasted text, to the store) and from inside the plugin's processes (its
trace log: each rex call, the clipboard read, the wait for the copy, the store).
"""
from __future__ import annotations

import argparse
import json
import os
import secrets
import statistics
import subprocess
import sys
import time

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", "..", ".."))
BIN = os.path.join(ROOT, "bin", "rex-annotate")
KEY_CODES = {"a": 0, "s": 1}
ANNOTATE_LABEL = "rex-annotate"
MANAGER_LABEL = "rex-annotate manager"
HEADING = "## Annotations on terminal selections"


class Fail(Exception):
    pass


_MOD_FLAGS = {"command": 0x100000, "shift": 0x20000, "option": 0x80000, "control": 0x40000}
_cg = None


def post_key(code: int, mods) -> float:
    global _cg
    import ctypes
    if _cg is None:
        _cg = ctypes.cdll.LoadLibrary("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices")
        _cg.CGEventCreateKeyboardEvent.restype = ctypes.c_void_p
        _cg.CGEventCreateKeyboardEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint16, ctypes.c_bool]
        _cg.CGEventSetFlags.argtypes = [ctypes.c_void_p, ctypes.c_uint64]
        _cg.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
        _cg.CFRelease.argtypes = [ctypes.c_void_p]
    flags = 0
    for m in mods:
        flags |= _MOD_FLAGS[m]
    sent = 0.0
    for down in (True, False):
        ev = _cg.CGEventCreateKeyboardEvent(None, code, down)
        _cg.CGEventSetFlags(ev, flags)
        _cg.CGEventPost(0, ev)  # kCGHIDEventTap
        _cg.CFRelease(ev)
        if down:
            sent = time.time()
        time.sleep(0.02)
    return sent


def rex_annotate(*args) -> str:
    if not os.path.exists(BIN):
        raise Fail("bin/rex-annotate isn't built; run install.sh")
    res = subprocess.run([BIN, *args], capture_output=True, text=True, timeout=20)
    if res.returncode != 0:
        raise Fail(res.stderr.strip())
    return res.stdout.strip()


class Harness:
    def __init__(self, back_to: str, keep: bool, measure: int = 0):
        self.rex = rex_annotate("rex-path")
        self.back_to, self.keep, self.measure_runs = back_to, keep, measure
        self.session = self.block = self.store_path = None
        self.clipboard = None
        self.app = None
        self.steps: list[tuple[str, bool, str]] = []

    # Rex

    def run(self, *args, input_: str | None = None, check: bool = True) -> str:
        res = subprocess.run([self.rex, "--autostart=false", *args], input=(input_ or "").encode(),
                             capture_output=True, timeout=20)
        if check and res.returncode != 0:
            raise Fail(f"rex {' '.join(args)}: {res.stderr.decode().strip()}")
        return res.stdout.decode("utf-8", "replace")

    def api(self, method: str, args: dict, session: str | None = None):
        extra = ["-s", session] if session else []
        out = self.run("api", "call", *extra, method, "-", input_=json.dumps(args))
        return json.loads(out) if out.strip() else {}

    def app_client(self) -> str:
        for c in self.api("client.list", {}).get("clients") or []:
            if (c.get("info") or {}).get("kind") == "app":
                return c["client_id"]
        raise Fail("the Rex app is not connected")

    def perform(self, action: str, **args):
        req = {"client_id": self.app, "action": action}
        if args:
            req["args"] = args
        return self.api("client.perform", req)

    def blocks(self) -> list[dict]:
        view = self.api("session.view", {"session_id": self.session}, session=self.session)
        out = []
        for w in view.get("windows") or []:
            for layer in w.get("layers") or []:
                out += layer.get("blocks") or []
        return out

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
        return self.run("capture", "-s", self.session, "-b", block, "--unwrap")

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

    def until(self, what: str, fn, timeout: float = 6.0, every: float = 0.01) -> float:
        """Poll fn until it is true; return the wall-clock time it first was."""
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if fn():
                return time.time()
            time.sleep(every)
        raise Fail(f"timed out waiting for {what}")

    def store(self) -> dict:
        if not os.path.exists(self.store_path):
            return {"pending": [], "history": []}
        with open(self.store_path, encoding="utf-8") as f:
            return json.load(f)

    def send(self, block: str, text: str) -> None:
        self.run("send", "-s", self.session, "-b", block, text)

    def send_key(self, block: str, *keys: str) -> None:
        self.run("send-key", "-s", self.session, "-b", block, *keys)

    # macOS

    @staticmethod
    def osascript(*lines: str) -> str:
        argv = ["osascript", "-e", "with timeout of 10 seconds"]
        for line in lines:
            argv += ["-e", line]
        argv += ["-e", "end timeout"]
        res = subprocess.run(argv, capture_output=True, timeout=20)
        if res.returncode != 0:
            raise Fail(f"osascript: {res.stderr.decode().strip()}")
        return res.stdout.decode().strip()

    def to_rex(self) -> None:
        subprocess.run(["open", "-a", "Rex"], check=True)
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            front = self.osascript('tell application "System Events" to tell process "Rex" to '
                                   'get {frontmost, name of front window}')
            if front.startswith("true,") and "Settings" not in front:
                return
            time.sleep(0.2)
        raise Fail(f"Rex is not in front with a terminal window (got {front!r}); close any Rex Settings window")

    def press(self, key: str, *mods: str) -> float:
        """Press a key in the frontmost app; return the wall-clock time it was sent.

        Posts the events with CoreGraphics directly: osascript takes 100-260 ms
        to start, which would count against every timing.
        """
        return post_key(KEY_CODES[key], mods)

    def preflight(self) -> None:
        if sys.platform != "darwin":
            raise Fail("macOS only")
        trusted = subprocess.run(["osascript", "-l", "JavaScript", "-e",
                                  'ObjC.import("ApplicationServices"); $.AXIsProcessTrusted()'],
                                 capture_output=True, text=True, timeout=10).stdout.strip()
        if trusted != "true":
            raise Fail("this terminal app has no Accessibility access (System Settings → Privacy & Security)")
        self.app = self.app_client()

    # Steps

    def step(self, name: str, fn) -> None:
        t = time.monotonic()
        try:
            detail = fn() or ""
        except Fail as e:
            self.steps.append((name, False, str(e)))
            raise
        self.steps.append((name, True, f"{detail} ({(time.monotonic() - t) * 1000:.0f} ms)".strip()))

    def setup(self) -> str:
        label = f"rex-annotate-app-test-{secrets.token_hex(3)}"
        out = json.loads(self.run("new", label, "--json"))
        self.session = out.get("session_id") or out.get("id") or (out.get("session") or {}).get("session_id")
        if not self.session:
            raise Fail(f"rex new gave no session id: {out}")
        self.store_path = rex_annotate("path", "--session", self.session)
        self.block = self.blocks()[0]["block_id"]
        self.marker = f"E2E-MARK-{secrets.token_hex(4)}"
        time.sleep(0.6)  # let the shell print its prompt
        self.send(self.block, f"echo {self.marker}")
        self.send_key(self.block, "enter")
        self.wait_screen(self.block, self.marker)
        self.perform("session.select", session_id=self.session)
        return f"session {label}"

    def annotate(self) -> str:
        self.perform("pane.select_all")
        self.press("a", "command")
        layer = self.wait_block(ANNOTATE_LABEL)
        self.wait_screen(layer, "Annotate", self.marker)
        self.annotate_block = layer
        return "⌘A opened the annotate window with the selection"

    def option_delete(self) -> str:
        layer = self.annotate_block
        self.send(layer, "one two three")
        self.wait_screen(layer, "one two three")
        self.send(layer, "\x1b\x7f")  # what Option+Delete sends when Option acts as Meta
        time.sleep(0.4)
        if ANNOTATE_LABEL not in [b.get("label") for b in self.blocks()]:
            raise Fail("Option+Delete closed the annotate window")
        return "Option+Delete kept the window open"

    def save(self) -> str:
        self.press("s", "command")
        self.wait_block(ANNOTATE_LABEL, present=False)
        doc = self.store()
        if len(doc["pending"]) != 1:
            raise Fail(f"expected 1 pending annotation, found {len(doc['pending'])}")
        ann = doc["pending"][0]
        if self.marker not in ann["selection"]:
            raise Fail(f"saved selection lacks the marker: {ann['selection'][:200]!r}")
        if ann["comment"].rstrip() != "one two":
            raise Fail(f"comment is {ann['comment']!r}, expected 'one two' (Option+Delete should delete 'three')")
        return f"⌘S saved {ann['id']} with comment {ann['comment'].rstrip()!r}"

    def paste(self) -> str:
        self.to_rex()
        self.press("s", "command", "shift")
        self.wait_screen(self.block, HEADING, "> one two")
        # The CLI moves the annotations to history after the paste lands.
        deadline = time.monotonic() + 5
        while True:
            doc = self.store()
            if not doc["pending"] and len(doc["history"]) == 1:
                break
            if time.monotonic() > deadline:
                raise Fail(f"after ⇧⌘S: {len(doc['pending'])} pending, {len(doc['history'])} in history")
            time.sleep(0.1)
        if doc["history"][0]["pressed_enter"]:
            raise Fail("⇧⌘S recorded that Enter was pressed; it should paste without Enter")
        self.send_key(self.block, "ctrl+c")
        return "⇧⌘S pasted the Markdown without Enter and moved it to history"

    def send_enter(self) -> str:
        # ⌘S presses Enter after the paste; point it at cat so the shell never runs the Markdown.
        out = f"/tmp/rex-annotate-app-test-{secrets.token_hex(4)}.txt"
        self.to_rex()
        self.perform("pane.select_all")
        self.press("a", "command")
        layer = self.wait_block(ANNOTATE_LABEL)
        self.wait_screen(layer, "Annotate", self.marker)
        self.send(layer, "send me")
        self.wait_screen(layer, "send me")
        self.press("s", "command")
        self.wait_block(ANNOTATE_LABEL, present=False)
        self.send(self.block, f"cat > {out}")
        self.send_key(self.block, "enter")
        time.sleep(0.4)
        self.to_rex()
        self.press("s", "command")
        deadline = time.monotonic() + 5
        while True:
            doc = self.store()
            if not doc["pending"] and len(doc["history"]) == 2:
                break
            if time.monotonic() > deadline:
                raise Fail(f"after ⌘S: {len(doc['pending'])} pending, {len(doc['history'])} in history")
            time.sleep(0.1)
        self.send_key(self.block, "ctrl+d")
        time.sleep(0.4)
        try:
            with open(out, encoding="utf-8") as f:
                got = f.read()
        finally:
            if os.path.exists(out):
                os.unlink(out)
        if HEADING not in got or "> send me" not in got:
            raise Fail(f"cat did not receive the Markdown: {got[:300]!r}")
        if not got.endswith("\n"):
            raise Fail("⌘S did not press Enter after the paste")
        if not doc["history"][-1]["pressed_enter"]:
            raise Fail("⌘S did not record that Enter was pressed")
        return "⌘S pasted, pressed Enter, and recorded that it did"

    def manager(self) -> str:
        self.to_rex()
        self.press("a", "command", "shift")
        layer = self.wait_block(MANAGER_LABEL)
        self.wait_screen(layer, "Pending")
        self.send(layer, "q")
        self.wait_block(MANAGER_LABEL, present=False)
        return "⇧⌘A opened the manager; q closed it"

    # Measuring

    def measure(self) -> str:
        path = os.path.join(os.path.dirname(self.store_path), "trace.jsonl")
        created = not os.path.exists(path)
        if created:
            open(path, "w").close()
        offset = os.path.getsize(path)
        runs = []
        try:
            for _ in range(self.measure_runs):
                runs.append(self.measure_once())
            with open(path, encoding="utf-8") as f:
                f.seek(offset)
                records = [json.loads(line) for line in f if line.strip()]
        finally:
            if created and os.path.exists(path):
                os.unlink(path)
        self.report = report(runs, records)
        return f"{len(runs)} runs"

    def measure_once(self) -> dict:
        self.send_key(self.block, "ctrl+c")
        self.send(self.block, "clear")
        self.send_key(self.block, "enter")
        self.until("a clear screen", lambda: HEADING not in self.capture(self.block))
        self.send(self.block, f"echo {self.marker}")
        self.send_key(self.block, "enter")
        self.until("the marker", lambda: self.capture(self.block).count(self.marker) >= 2)
        self.to_rex()
        self.perform("pane.select_all")
        key_a = self.press("a", "command")
        layer_box = {}

        def layer_open():
            found = [b["block_id"] for b in self.blocks() if b.get("label") == ANNOTATE_LABEL]
            if found:
                layer_box["id"] = found[0]
            return bool(found)

        window = self.until("the annotate window", layer_open)
        shown = self.until("the selection", lambda: self.marker in self.capture(layer_box["id"]))
        self.send(layer_box["id"], "t")
        time.sleep(0.2)  # let the window take the typed key; not part of any timing
        self.press("s", "command")
        self.until("the window to close", lambda: not any(b.get("label") == ANNOTATE_LABEL for b in self.blocks()))
        self.to_rex()
        key_paste = self.press("s", "command", "shift")
        text = self.until("the pasted text", lambda: HEADING in self.capture(self.block))
        stored = self.until("the store", lambda: not self.store()["pending"])
        return {"key_a": key_a, "key_paste": key_paste,
                "window open": (window - key_a) * 1000, "selection shown": (shown - key_a) * 1000,
                "text in pane": (text - key_paste) * 1000, "store updated": (stored - key_paste) * 1000}

    def cleanup(self) -> None:
        if self.session and not self.keep:
            self.run("kill", self.session, check=False)
            if self.store_path:
                for path in (self.store_path, os.path.splitext(self.store_path)[0] + ".lock"):
                    if os.path.exists(path):
                        os.unlink(path)
        if self.clipboard is not None:
            subprocess.run(["pbcopy"], input=self.clipboard, check=False)
        subprocess.run(["open", "-a", self.back_to], check=False)

    def main(self) -> int:
        self.clipboard = subprocess.run(["pbpaste"], capture_output=True).stdout
        ok = True
        try:
            self.preflight()
            self.step("set up a test session", self.setup)
            self.to_rex()
            self.step("annotate (⌘A)", self.annotate)
            self.step("Option+Delete", self.option_delete)
            self.step("save (⌘S in the window)", self.save)
            self.step("paste (⇧⌘S)", self.paste)
            self.step("paste and send (⌘S)", self.send_enter)
            self.step("manager (⇧⌘A)", self.manager)
            if self.measure_runs:
                self.step("measure", self.measure)
        except Fail as e:
            ok = False
            if not self.steps or self.steps[-1][1]:
                self.steps.append(("preflight", False, str(e)))
        finally:
            self.cleanup()
        for name, passed, detail in self.steps:
            print(f"{'PASS' if passed else 'FAIL'}  {name}: {detail}")
        if getattr(self, "report", None):
            print()
            print(self.report)
        return 0 if ok else 1


def _stat(values) -> str:
    values = sorted(values)
    if not values:
        return "-"
    return f"{statistics.median(values):6.0f} ms   ({values[0]:.0f}–{values[-1]:.0f})"


def _process(records, cmd: str, after: float) -> list[dict]:
    """Records of the first `cmd` process that started after a key press."""
    starts = [r for r in records if r["cmd"] == cmd and r["event"] == "start" and r["t"] >= after - 0.05]
    if not starts:
        return []
    pid, t0 = starts[0]["pid"], starts[0]["t"]
    return [r for r in records if r["pid"] == pid and r["t"] >= t0]


def _inside(runs, records, cmd: str, key: str) -> list[str]:
    rows: dict[str, list[float]] = {}
    for run in runs:
        recs = _process(records, cmd, run[key])
        if not recs:
            continue
        rows.setdefault("key → process started", []).append((recs[0]["t"] - run[key]) * 1000)
        sums: dict[str, float] = {}
        for r in recs:
            if r["event"] == "span":
                sums[r["name"]] = sums.get(r["name"], 0.0) + r["ms"]
            elif r["event"] in ("selection shown", "pasted", "moved to history", "end"):
                rows.setdefault(f"process start → {r['event']}", []).append(r["since_ms"])
        for name, ms in sums.items():
            rows.setdefault(name, []).append(ms)
        rows.setdefault("all rex calls together", []).append(sum(ms for n, ms in sums.items() if n.startswith("rex ")))
    return [f"  {name:<36} {_stat(vals)}" for name, vals in rows.items()]


def report(runs, records) -> str:
    lines = [f"Timings over {len(runs)} runs: median (min–max). Screen checks take ~40 ms each, so",
             "the times seen from outside can be up to ~40 ms late. Keys are posted directly",
             "(CoreGraphics), and each time starts the moment the key went out.", "",
             "Seen from outside"]
    for name, key in (("⌘A → window open", "window open"), ("⌘A → selection shown", "selection shown"),
                      ("⇧⌘S → text in the pane", "text in pane"), ("⇧⌘S → store updated", "store updated")):
        lines.append(f"  {name:<36} {_stat([r[key] for r in runs])}")
    lines += ["", "Inside the annotate window (⌘A)"] + _inside(runs, records, "annotate", "key_a")
    lines += ["", "Inside rex-annotate render (⇧⌘S, before the paste)"] + _inside(runs, records, "render", "key_paste")
    lines += ["", "Inside rex-annotate move-to-history (⇧⌘S, after the paste)"] + _inside(runs, records, "move-to-history", "key_paste")
    return "\n".join(lines)


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("--measure", type=int, default=0, metavar="N",
                   help="after the checks, time N annotate → save → paste runs")
    p.add_argument("--keep", action="store_true", help="keep the test session and its store file")
    p.add_argument("--back-to", default=os.environ.get("REX_ANNOTATE_APP_TEST_BACK_TO", "Ghostty"),
                   help="app to bring back to the front afterwards (default Ghostty)")
    a = p.parse_args()
    return Harness(a.back_to, a.keep, a.measure).main()


if __name__ == "__main__":
    sys.exit(main())
