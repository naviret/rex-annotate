"""The CLI, run on both the Python binary and the Rust one."""
import json
import os
import subprocess
import sys

import pytest

from conftest import BLOCK, OTHER_BLOCK, ROOT, SESSION, WINDOW

BIN = os.path.join(ROOT, "bin", "rex-annotate")
NEEDS_REX = "needs the Rex client (not ported yet)"
# Tests that need the fake Rex to answer: Python only until the Rust CLI has a Rex client.
needs_rex = pytest.mark.python_only(NEEDS_REX)


class Cli:
    def __init__(self, argv):
        self.argv = argv

    def __call__(self, data_dir, *args, stdin="", env=None):
        e = dict(os.environ)
        e.update(env or {})
        return subprocess.run([*self.argv, "--data-dir", data_dir, *args], input=stdin,
                              capture_output=True, text=True, env=e)


@pytest.fixture(params=["python", "rust"])
def run(request):
    if request.param == "python":
        return Cli([sys.executable, BIN])
    marker = request.node.get_closest_marker("python_only")
    if marker:
        pytest.skip(marker.args[0])
    return Cli([request.getfixturevalue("rust_bin")])


@needs_rex
def test_add_list_render(run, data_dir, fake_rex):
    r = run(data_dir, "add", "--session", SESSION, "--block", BLOCK, "--comment", "why", stdin="FAILED\n")
    assert r.returncode == 0, r.stderr
    assert r.stdout.strip() == "a1"
    r = run(data_dir, "list")
    assert "a1  gentle-marsh / api / vim main.py" in r.stdout
    r = run(data_dir, "render", "--session", SESSION)
    assert r.stdout.startswith("## Annotations on terminal selections\n\n### Annotation 1 (gentle-marsh / api / vim main.py, ")
    r = run(data_dir, "list", "--json")
    doc = json.loads(r.stdout)[0]
    assert doc["blocks"][BLOCK]["title"] == "vim main.py"


def test_add_without_rex(run, data_dir):
    r = run(data_dir, "add", "--session", SESSION, "--block", BLOCK, "--selection", "x", "--no-rex",
            env={"REX_ANNOTATE_REX": "/nonexistent"})
    assert r.returncode == 0, r.stderr
    assert "9f134e / window ? / 190cc8" in run(data_dir, "list").stdout


@needs_rex
def test_paste_send_moves_to_history(run, data_dir, fake_rex):
    run(data_dir, "add", "--session", SESSION, "--block", BLOCK, "--selection", "one", "--no-rex")
    run(data_dir, "add", "--session", SESSION, "--block", OTHER_BLOCK, "--selection", "two", "--no-rex")
    r = run(data_dir, "paste", "--session", SESSION, "--block", BLOCK, "--send")
    assert r.returncode == 0, r.stderr
    assert r.stdout.startswith("Pasted 2 into gentle-marsh / api / vim main.py and sent")
    events = [c["args"]["event"] for c in fake_rex.calls() if c["method"] == "block.event"]
    assert events[0]["type"] == "paste" and "one" in events[0]["payload"]["text"]
    assert events[1] == {"type": "key", "payload": {"key": "enter"}}
    doc = json.loads(run(data_dir, "list", "--history", "--json").stdout)[0]
    (entry,) = doc["history"]
    assert entry["into"] == BLOCK and entry["sent"] is True
    assert [a["id"] for a in entry["annotations"]] == ["a1", "a2"]
    assert json.loads(run(data_dir, "list", "--json").stdout)[0]["pending"] == []


@needs_rex
def test_paste_without_send(run, data_dir, fake_rex):
    run(data_dir, "add", "--session", SESSION, "--block", BLOCK, "--selection", "one", "--no-rex")
    run(data_dir, "paste", "--session", SESSION, "--block", BLOCK)
    assert [c["args"]["event"]["type"] for c in fake_rex.calls() if c["method"] == "block.event"] == ["paste"]
    entry = json.loads(run(data_dir, "list", "--history", "--json").stdout)[0]["history"][0]
    assert entry["sent"] is False


@needs_rex
def test_failed_paste_keeps_pending(run, data_dir, fake_rex):
    run(data_dir, "add", "--session", SESSION, "--block", BLOCK, "--selection", "one", "--no-rex")
    r = run(data_dir, "paste", "--session", SESSION, "--block", BLOCK, "--send", env={"FAKE_REX_FAIL": "block.event"})
    assert r.returncode == 1 and "boom" in r.stderr
    doc = json.loads(run(data_dir, "list", "--json").stdout)[0]
    assert len(doc["pending"]) == 1


@needs_rex
def test_paste_nothing_pending(run, data_dir, fake_rex):
    r = run(data_dir, "paste", "--session", SESSION, "--block", BLOCK, "--send")
    assert r.returncode == 0 and "No pending" in r.stdout
    assert fake_rex.calls() == []


def test_edit_delete_clear_restore_from_history(run, data_dir, fake_rex):
    for sel in ("a", "b", "c"):
        run(data_dir, "add", "--session", SESSION, "--block", BLOCK, "--selection", sel, "--no-rex")
    assert run(data_dir, "edit", "--session", SESSION, "a1", "--comment", "new").returncode == 0
    assert run(data_dir, "edit", "--session", SESSION, "zz", "--comment", "x").returncode == 1
    assert run(data_dir, "delete", "--session", SESSION, "a2").stdout.strip() == "1"
    run(data_dir, "move-to-history", "--session", SESSION, "--block", BLOCK, "--ids", "a1,a3")
    entry = json.loads(run(data_dir, "list", "--history", "--json").stdout)[0]["history"][0]
    assert run(data_dir, "restore-from-history", "--session", SESSION, "--paste", entry["id"]).stdout.strip() == "2"
    assert run(data_dir, "clear", "--session", SESSION, "--block", OTHER_BLOCK).stdout.strip() == "0"
    assert run(data_dir, "clear", "--session", SESSION).stdout.strip() == "2"


def test_path(run, data_dir):
    assert run(data_dir, "path", "--session", SESSION).stdout.strip().endswith(
        "session_01a25b89-ba6c-75d4-b01a-eea06f9f134e.json")


@needs_rex
def test_rex_path(run, data_dir, fake_rex):
    assert run(data_dir, "rex-path").stdout.strip() == fake_rex.exe


def test_store_dir_from_env(run, tmp_path, fake_rex):
    e = dict(os.environ, REX_ANNOTATE_DIR=str(tmp_path / "envdir"))
    subprocess.run([*run.argv, "add", "--session", SESSION, "--block", BLOCK, "--selection", "x", "--no-rex"],
                   env=e, check=True, capture_output=True)
    assert os.listdir(tmp_path / "envdir")


def test_render_json_and_move_to_history(run, data_dir, fake_rex):
    run(data_dir, "add", "--session", SESSION, "--block", BLOCK, "--selection", "one", "--comment", "c1", "--no-rex")
    run(data_dir, "add", "--session", SESSION, "--block", BLOCK, "--selection", "two", "--no-rex")
    r = run(data_dir, "render", "--session", SESSION, "--json")
    out = json.loads(r.stdout)
    assert out["ids"] == ["a1", "a2"] and "## Annotations on terminal selections" in out["text"]
    where = json.dumps({"session": {"id": SESSION, "label": "gentle-marsh"},
                        "block": {"label": "shell", "window": {"id": WINDOW, "label": "api", "index": 2}}})
    r = run(data_dir, "move-to-history", "--session", SESSION, "--block", OTHER_BLOCK, "--ids", "a1", "--sent",
            "--where", where)
    done = json.loads(r.stdout)
    assert done["moved"] == 1 and "gentle-marsh" in done["into_name"]
    r = run(data_dir, "render", "--session", SESSION, "--json")
    assert json.loads(r.stdout)["ids"] == ["a2"]
    hist = json.loads(run(data_dir, "list", "--session", SESSION, "--history", "--json").stdout)[0]["history"]
    assert hist[0]["into"] == OTHER_BLOCK and hist[0]["sent"] is True
    assert fake_rex.calls() == []  # none of this asks Rex


def test_list_history_says_whether_enter_was_pressed(run, data_dir, fake_rex):
    for sel in ("one", "two"):
        run(data_dir, "add", "--session", SESSION, "--block", BLOCK, "--selection", sel, "--no-rex")
    where = json.dumps({"session": {"id": SESSION, "label": "gentle-marsh"}, "block": {"label": "shell"}})
    move = ("move-to-history", "--session", SESSION, "--block", OTHER_BLOCK, "--where", where)
    pastes = [json.loads(run(data_dir, *move, "--ids", "a1", "--sent").stdout),
              json.loads(run(data_dir, *move, "--ids", "a2").stdout)]
    lines = [ln for ln in run(data_dir, "list", "--history").stdout.splitlines() if "  Pasted " in ln]
    assert len(lines) == 2
    for line, paste, how in zip(lines, pastes, ("pasted + Enter", "pasted only")):
        assert line.endswith(f" → {paste['into_name']} ({how})")


def test_render_json_when_nothing_is_pending(run, data_dir, fake_rex):
    r = run(data_dir, "render", "--session", SESSION, "--json")
    assert json.loads(r.stdout) == {"text": "", "ids": []}


def test_move_to_history_rejects_bad_where(run, data_dir, fake_rex):
    r = run(data_dir, "move-to-history", "--session", SESSION, "--block", BLOCK, "--ids", "a1", "--where", "[1]")
    assert r.returncode != 0 and "JSON object" in r.stderr
