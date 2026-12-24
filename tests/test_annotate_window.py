"""The Rust annotate window in a real terminal: a pseudo-terminal, a stand-in clipboard tool and
the stand-in rex."""
import fcntl
import json
import os
import pty
import re
import select
import struct
import subprocess
import termios
import time

import pytest

from conftest import BLOCK, SESSION

DEADLINE = 10
ENTER_ALTERNATE_SCREEN, LEAVE_ALTERNATE_SCREEN = b"\x1b[?1049h", b"\x1b[?1049l"
ENABLE_BRACKETED_PASTE, DISABLE_BRACKETED_PASTE = b"\x1b[?2004h", b"\x1b[?2004l"
ESC, DELETE, CTRL_C, CTRL_R, CTRL_S = b"\x1b", b"\x7f", b"\x03", b"\x12", b"\x13"
SHOWN = "pending in this session"
DISCARD = "Press Esc again to discard your comment."
ROWS, COLUMNS = 24, 80
# An escape sequence (its parameters and final letter), or one character of text.
PIECE = re.compile(r"\x1b\[([0-?]*)([@-~])|\x1b[78]|(.)", re.S)


class Window:
    """rex-annotate annotate, running in a terminal of its own."""

    def __init__(self, argv, env):
        self.primary, self.secondary = pty.openpty()
        fcntl.ioctl(self.secondary, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLUMNS, 0, 0))
        self.modes = termios.tcgetattr(self.secondary)
        self.output = b""
        self.process = subprocess.Popen(argv, env=env, stdin=self.secondary, stdout=self.secondary,
                                        stderr=self.secondary, start_new_session=True)

    def read(self, timeout):
        """Add what the window writes within `timeout` to `output`. False if there is nothing."""
        if not select.select([self.primary], [], [], timeout)[0]:
            return False
        self.output += os.read(self.primary, 65536)
        return True

    def screen(self):
        """The text on the screen: what was drawn, where the cursor was moved to for it."""
        rows = [[" "] * COLUMNS for _ in range(ROWS)]
        row = column = 0
        for parameters, final, character in PIECE.findall(self.output.decode("utf-8", "replace")):
            if final == "H":
                row, column = (int(n) - 1 for n in (parameters or "1;1").split(";"))
            elif final == "J":
                rows = [[" "] * COLUMNS for _ in range(ROWS)]
            elif character and row < ROWS and column < COLUMNS:
                rows[row][column] = character
                column += 1
        return "\n".join("".join(r).rstrip() for r in rows)

    def wait_for(self, text):
        """Wait until `text` is on the screen."""
        end = time.monotonic() + DEADLINE
        while text not in self.screen():
            assert time.monotonic() < end, f"no {text!r} on the screen:\n{self.screen()}"
            if not self.read(0.05):
                assert self.process.poll() is None, f"exited without {text!r}: {self.output!r}"

    def send(self, keys, shows=None):
        """Type `keys`, and wait until `shows` is on the screen."""
        os.write(self.primary, keys)
        if shows:
            self.wait_for(shows)

    def wait_for_exit(self):
        """Wait for a normal exit that leaves the terminal as it was."""
        end = time.monotonic() + DEADLINE
        while self.process.poll() is None:
            assert time.monotonic() < end, f"still running: {self.output!r}"
            self.read(0.01)
        while self.read(0):
            pass
        assert self.process.returncode == 0, self.output
        assert termios.tcgetattr(self.secondary) == self.modes
        for on, off in [(ENTER_ALTERNATE_SCREEN, LEAVE_ALTERNATE_SCREEN),
                        (ENABLE_BRACKETED_PASTE, DISABLE_BRACKETED_PASTE)]:
            assert self.output.count(on) == self.output.count(off) == 1
            assert self.output.index(on) < self.output.index(off)

    def close(self):
        if self.process.poll() is None:
            self.process.kill()
        self.process.wait()
        os.close(self.primary)
        os.close(self.secondary)


@pytest.fixture
def clipboard(tmp_path):
    """A file that the stand-in clipboard tools print."""
    text = tmp_path / "clipboard.txt"
    text.write_text("FAILED test_login\n", encoding="utf-8")
    for name in ("pbpaste", "xclip"):
        tool = tmp_path / "tools" / name
        tool.parent.mkdir(exist_ok=True)
        tool.write_text(f"#!/bin/sh\nexec /bin/cat '{text}'\n")
        tool.chmod(0o755)
    return text


@pytest.fixture
def open_window(tmp_path, rust_bin, fake_rex, clipboard):
    """Opens the annotate window and waits until it shows the selection. Without `context` it asks
    the stand-in rex for the names."""
    windows = []

    def open_(context={"block": {"label": "claude"}}):
        env = {"PATH": str(tmp_path / "tools"), "HOME": str(tmp_path), "TERM": "xterm-256color",
               "REX_ANNOTATE_REX": fake_rex.exe, "FAKE_REX_LOG": os.environ["FAKE_REX_LOG"],
               "FAKE_REX_DATA": os.environ["FAKE_REX_DATA"]}
        argv = [rust_bin, "--data-dir", str(tmp_path / "data"), "annotate", "--session", SESSION, "--block", BLOCK]
        windows.append(Window([*argv, *(["--context", json.dumps(context)] if context else [])], env))
        windows[-1].wait_for(SHOWN)
        return windows[-1]

    yield open_
    for window in windows:
        window.close()


@pytest.fixture
def pending(tmp_path):
    """Reads the session's pending annotations from its file."""

    def read():
        files = list((tmp_path / "data").glob("*.json"))
        if not files:
            return []
        assert len(files) == 1
        return json.loads(files[0].read_text(encoding="utf-8"))["pending"]

    return read


@pytest.mark.parametrize("gap", [None, 0.02], ids=["together", "apart"])
def test_option_delete_then_save(open_window, pending, gap):
    window = open_window()
    window.send(b"one two three", shows="one two three")
    if gap is None:
        window.send(ESC + DELETE)
    else:
        window.send(ESC)
        time.sleep(gap)  # the bytes come apart, as they can from a slow terminal
        window.send(DELETE)
    window.send(b"four", shows="four")
    window.send(CTRL_S)
    window.wait_for_exit()
    saved = [(a["selection"], a["comment"]) for a in pending()]
    assert saved == [("FAILED test_login\n", "one two four")]


@pytest.mark.parametrize("key", [ESC, CTRL_C], ids=["esc", "ctrl-c"])
def test_cancel_without_a_comment(open_window, pending, key):
    window = open_window()
    start = time.monotonic()
    window.send(key)
    window.wait_for_exit()
    assert time.monotonic() - start < 1
    assert pending() == []


def test_esc_twice_discards_a_comment(open_window, pending):
    window = open_window()
    window.send(b"why?", shows="why?")
    window.send(ESC, shows=DISCARD)
    window.send(ESC)
    window.wait_for_exit()
    assert pending() == []


def test_paste_and_read_the_clipboard_again(open_window, pending, clipboard):
    window = open_window()
    clipboard.write_text("second ✓\ttext", encoding="utf-8")
    window.send(CTRL_R, shows="Re-read the clipboard.")
    window.send(b"\x1b[200~line 1\rline 2\x1b[201~", shows="line 2")
    window.send(CTRL_S)
    window.wait_for_exit()
    assert [(a["selection"], a["comment"]) for a in pending()] == [("second ✓\ttext", "line 1\nline 2")]


def test_names_come_from_context_or_rex(open_window, fake_rex, tmp_path):
    context = {"session": {"label": "my-project"}, "block": {"label": "claude", "cwd": str(tmp_path / "api")}}
    window = open_window(context)
    window.wait_for("my-project / window ? / claude   ~/api")
    assert fake_rex.calls() == []
    open_window(context=None).wait_for("gentle-marsh / api / vim main.py   /h/u/projects/api")
    assert fake_rex.calls() != []


def test_needs_a_terminal(rust_bin, tmp_path):
    result = subprocess.run([rust_bin, "--data-dir", str(tmp_path), "annotate", "--session", SESSION, "--block", BLOCK],
                            stdin=subprocess.DEVNULL, capture_output=True, text=True, start_new_session=True)
    assert result.returncode == 1
    assert (result.stdout, result.stderr) == (
        "", "rex-annotate: this command opens a window, so it needs a terminal\n")
