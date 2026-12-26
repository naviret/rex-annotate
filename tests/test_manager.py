"""The manager's keys, without a terminal."""
import pytest

from conftest import BLOCK, OTHER_BLOCK, SESSION, WINDOW
from rex_annotate.store import Store
from rex_annotate.tui import Manager


@pytest.fixture
def manager(data_dir):
    store = Store(data_dir)
    window = {"id": WINDOW, "label": "api", "index": 1}
    for block, text in ((BLOCK, "fix the login bug"), (BLOCK, "rename this"), (OTHER_BLOCK, "typo in login")):
        store.add(SESSION, {"id": block, "label": block[-4:], "window": window}, text, "", session={"label": "s"})
    m = Manager(store, None, SESSION, BLOCK)
    m.reload()
    return m


def move_to(m, kind, block=None):
    m.cursor = next(i for i, n in enumerate(m.rows) if n.kind == kind and block in (None, n.block_id))


def clear(m):
    """Press D and y. Returns the question."""
    m.handle("D")
    question = m.message
    m.handle("y")
    return question


def pending(m):
    return [a["id"] for a in m.store.load(SESSION)["pending"]]


def test_clear_with_a_filter_keeps_the_hidden_annotations(manager):
    manager.needle = "login"
    manager.reload()
    move_to(manager, "session")
    assert clear(manager).startswith("Clear 2 pending annotations in s?")
    assert manager.message == "Cleared 2."
    assert pending(manager) == ["a2"]


def test_clear_on_one_annotation_clears_only_that_one(manager):
    move_to(manager, "ann")
    assert clear(manager).startswith("Clear 1 pending annotation in ")
    assert pending(manager) == ["a2", "a3"]


@pytest.mark.parametrize("kind, block, left", [
    ("session", None, []), ("window", None, []), ("block", BLOCK, ["a3"]), ("block", OTHER_BLOCK, ["a1", "a2"]),
])
def test_clear_without_a_filter_clears_everything_there(manager, kind, block, left):
    move_to(manager, kind, block)
    clear(manager)
    assert pending(manager) == left


def test_clear_removes_the_marks_of_what_it_clears(manager):
    move_to(manager, "session")
    manager.handle(" ")
    move_to(manager, "block", BLOCK)
    clear(manager)
    assert manager.marks == {(SESSION, "a3")}


def test_clear_keeps_annotations_added_after_the_question(manager):
    move_to(manager, "session")
    manager.handle("D")
    manager.store.add(SESSION, {"id": BLOCK}, "late", "")
    manager.handle("y")
    assert pending(manager) == ["a4"]


def test_clear_keeps_the_history_of_annotations_pasted_after_the_question(manager):
    move_to(manager, "session")
    manager.handle("D")
    manager.store.move_to_history(SESSION, ["a1"], into=BLOCK, sent=True, into_name="s")
    manager.handle("y")
    assert manager.message == "Cleared 2."
    assert [a["id"] for a in manager.store.load(SESSION)["history"][0]["annotations"]] == ["a1"]


def test_any_key_but_y_clears_nothing(manager):
    move_to(manager, "session")
    manager.handle("D")
    manager.handle("n")
    assert manager.message == "Cancelled."
    assert pending(manager) == ["a1", "a2", "a3"]
