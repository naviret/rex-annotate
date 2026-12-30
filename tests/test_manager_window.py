"""The manager in a real terminal: a pseudo-terminal, the stand-in clipboard tools and the
stand-in rex."""
import json
import subprocess

import pytest

from conftest import BLOCK, OTHER_BLOCK, SESSION
from pty_window import CTRL_S, ESC

OTHER_SESSION = "session:01a25b89-0000-75d4-b01a-0000000000aa"


def annotation(annotation_id, block=BLOCK):
    return {"id": annotation_id, "block": block, "captured_at": "2026-12-20T10:00:00Z",
            "selection": f"selection {annotation_id}", "comment": f"comment {annotation_id}"}


def block(label):
    return {"window": "window:1", "label": label, "title": "", "cwd": ""}


@pytest.fixture
def store(tmp_path):
    """Two sessions' files. Returns a function that reads the IDs of a session's pending
    annotations and of those in its history."""
    data = tmp_path / "data"
    data.mkdir()

    def path(session_id):
        return data / (session_id.replace(":", "_") + ".json")

    def write(session_id, label, pending, history=()):
        doc = {"version": 1, "session": {"id": session_id, "label": label},
               "windows": {"window:1": {"label": "api", "index": 1}},
               "blocks": {BLOCK: block("claude"), OTHER_BLOCK: block("logs")},
               "pending": pending, "history": list(history), "next_id": 10}
        path(session_id).write_text(json.dumps(doc), encoding="utf-8")

    write(SESSION, "gentle-marsh", [annotation("a1"), annotation("a2"), annotation("a3", OTHER_BLOCK)],
          [{"id": "p5", "pasted_at": "2026-12-20T11:00:00Z", "pasted_into": BLOCK,
            "pasted_into_name": "claude", "pressed_enter": True, "annotations": [annotation("a4")]}])
    write(OTHER_SESSION, "restless-atoll", [annotation("a1")])

    def read(session_id=SESSION):
        doc = json.loads(path(session_id).read_text(encoding="utf-8"))
        return doc["pending"], [a for paste in doc["history"] for a in paste["annotations"]]

    return read


def ids(annotations):
    return [a["id"] for a in annotations]


@pytest.fixture
def open_manager(open_terminal_window, store):
    def open_():
        window = open_terminal_window("manager")
        window.wait_for("gentle-marsh  (3)")
        return window

    return open_


def test_open_and_quit(open_manager, store):
    window = open_manager()
    window.wait_for("Pending 4   History 1")
    window.wait_for("restless-atoll  (1)")
    window.send(ESC)
    window.wait_for_exit()
    assert [ids(annotations) for annotations in store()] == [["a1", "a2", "a3"], ["a4"]]


def test_edit_and_save(open_manager, store):
    window = open_manager()
    window.send(b"jjj", shows="Preview: a1 · claude")
    window.send(b"e", shows="Edit comment: a1")
    window.send(b"\x1b[200~, line 1\rline 2\x1b[201~", shows="line 2")
    window.send(CTRL_S, shows="Saved.")
    window.send(b"q")
    window.wait_for_exit()
    assert [a["comment"] for a in store()[0]] == ["comment a1, line 1\nline 2", "comment a2", "comment a3"]


def test_mark_and_delete_the_marked(open_manager, store):
    window = open_manager()
    window.send(b"jjj ", shows="1 marked")
    window.send(b"G ", shows="2 marked")
    window.send(b"gx", shows="Delete 2 marked annotations? y/n")
    window.send(b"y", shows="Deleted 2 annotations.")
    assert ids(store()[0]) == ["a2", "a3"]
    assert store(OTHER_SESSION)[0] == []


def test_delete_a_group(open_manager, store):
    window = open_manager()
    window.send(b"jjd", shows="Delete 2 annotations in claude? y/n")
    window.send(b"n", shows="Cancelled.")
    assert ids(store()[0]) == ["a1", "a2", "a3"]
    window.send(b"d", shows="Delete 2 annotations in claude? y/n")
    window.send(b"y", shows="Deleted 2 annotations.")
    pending, history = store()
    assert (ids(pending), ids(history)) == (["a3"], ["a4"])


def test_copy_to_history(open_manager, store, clipboard):
    window = open_manager()
    window.send(b"C", shows="moved them to history.")
    copied = clipboard.read_text(encoding="utf-8")
    assert [f"selection a{n}" in copied for n in (1, 2, 3)] == [True] * 3
    pending, history = store()
    assert (ids(pending), sorted(ids(history))) == ([], ["a1", "a2", "a3", "a4"])


def test_paste(open_manager, store, fake_rex):
    window = open_manager()
    window.send(b"jjj ", shows="1 marked")
    window.send(b"p")
    window.wait_for_exit()
    events = [call["args"] for call in fake_rex.calls() if call["method"] == "block.event"]
    assert [(e["block_id"], e["event"]["type"]) for e in events] == [(BLOCK, "paste")]
    text = events[0]["event"]["payload"]["text"]
    assert "selection a1" in text and "selection a2" not in text
    pending, history = store()
    assert (ids(pending), ids(history)) == (["a2", "a3"], ["a4", "a1"])


def test_restore(open_manager, store):
    window = open_manager()
    window.send(b"\tj", shows="(pasted + Enter)  (1)")
    window.send(b"r", shows="Restored 1 to pending.")
    window.wait_for("No paste history yet.")
    pending, history = store()
    assert (ids(pending), history) == (["a1", "a2", "a3", "a4"], [])


def test_errors_box(open_manager, store, tmp_path):
    (tmp_path / "data" / "damaged.json").write_text("{")
    window = open_manager()
    window.wait_for("! 1 error")
    window.wait_for("damaged.json is not valid JSON")
    window.send(b"!", shows="Esc closes")
    assert "─ Errors ─" in window.screen() and "gentle-marsh" not in window.screen()
    window.send(ESC, shows="gentle-marsh  (3)")
    window.send(b"q")
    window.wait_for_exit()


@pytest.mark.parametrize("script", [None, "exec /bin/sleep 600"], ids=["missing", "slow"])
def test_opens_without_an_answer_from_rex(open_manager, tmp_path, monkeypatch, script):
    rex = tmp_path / "silent-rex"
    if script:
        rex.write_text(f"#!/bin/sh\n{script}\n")
        rex.chmod(0o755)
    monkeypatch.setenv("REX_ANNOTATE_REX", str(rex))
    window = open_manager()
    window.send(b"jjj", shows="Preview: a1")
    assert "(closed)" not in window.screen()
    window.send(b"q")
    window.wait_for_exit()


def test_needs_a_terminal(rust_bin, tmp_path):
    result = subprocess.run([rust_bin, "--data-dir", str(tmp_path), "manager", "--session", SESSION, "--block", BLOCK],
                            stdin=subprocess.DEVNULL, capture_output=True, text=True, start_new_session=True)
    assert (result.returncode, result.stdout) == (1, "")
    assert result.stderr == "rex-annotate: this command opens a window, so it needs a terminal\n"
