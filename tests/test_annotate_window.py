"""The Rust annotate window in a real terminal: a pseudo-terminal, a stand-in clipboard tool and
the stand-in rex."""
import json
import subprocess

import pytest

from conftest import BLOCK, SESSION
from pty_window import CTRL_C, CTRL_R, CTRL_S, DELETE, ESC

SHOWN = "from the clipboard"
DISCARD = "Press Esc again to discard your comment."


@pytest.fixture
def open_window(open_terminal_window, clipboard):
    """Opens the annotate window and waits until it shows the selection. Without `context` it asks
    the stand-in rex for the names."""
    clipboard.write_text("FAILED test_login\n", encoding="utf-8")

    def open_(context={"block": {"label": "claude"}}):
        window = open_terminal_window("annotate", *(["--context", json.dumps(context)] if context else []))
        window.wait_for(SHOWN)
        return window

    return open_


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


@pytest.mark.parametrize("keys, comment", [(DELETE, "one two threfour"), (ESC + DELETE, "one two four")],
                         ids=["delete", "option-delete"])
def test_delete_then_save(open_window, pending, keys, comment):
    window = open_window()
    window.send(b"one two three", shows="one two three")
    window.send(keys)
    window.send(b"four", shows="four")
    window.send(CTRL_S)
    window.wait_for_exit()
    saved = [(a["selection"], a["comment"]) for a in pending()]
    assert saved == [("FAILED test_login\n", comment)]


@pytest.mark.parametrize("key", [ESC, CTRL_C], ids=["esc", "ctrl-c"])
def test_cancel_without_a_comment(open_window, pending, key):
    window = open_window()
    window.send(key)
    window.wait_for_exit()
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
