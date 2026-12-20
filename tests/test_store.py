import json
import multiprocessing
import os

import pytest

from conftest import BLOCK, OTHER_BLOCK, SESSION, WINDOW
from rex_annotate import store as store_mod
from rex_annotate.store import Store, StoreError

BLOCK_REC = {"id": BLOCK, "label": "shell", "title": "vim", "cwd": "/w", "window": {"id": WINDOW, "label": "api", "index": 2}}
OTHER_REC = {"id": OTHER_BLOCK, "label": "logs", "window": {"id": "window:other", "label": "Window 1", "index": 1}}


def test_default_dir_order(tmp_path):
    assert store_mod.default_data_dir({"REX_ANNOTATE_DIR": "/a", "XDG_DATA_HOME": "/b"}) == "/a"
    assert store_mod.default_data_dir({"XDG_DATA_HOME": "/b", "HOME": "/h"}) == "/b/rex-annotate"
    assert store_mod.default_data_dir({"HOME": "/h"}) == "/h/.local/share/rex-annotate"


def test_add_creates_version_1_file(data_dir):
    s = Store(data_dir)
    a = s.add(SESSION, BLOCK_REC, "sel", "note", session={"id": SESSION, "label": "gentle-marsh"})
    assert a["id"] == "a1"
    doc = json.load(open(s.path(SESSION)))
    assert doc["version"] == 1
    assert doc["session"] == {"id": SESSION, "label": "gentle-marsh"}
    assert doc["blocks"][BLOCK]["window"] == {"id": WINDOW, "label": "api", "index": 2}
    assert doc["blocks"][BLOCK]["title"] == "vim"
    assert [p["id"] for p in doc["pending"]] == ["a1"]
    assert doc["history"] == []
    assert os.path.basename(s.path(SESSION)) == "session_01a25b89-ba6c-75d4-b01a-eea06f9f134e.json"


def test_ids_keep_counting_after_history(data_dir):
    s = Store(data_dir)
    s.add(SESSION, BLOCK_REC, "1", "")
    s.move_to_history(SESSION, ["a1"], into=BLOCK, sent=True)
    assert s.add(SESSION, BLOCK_REC, "2", "")["id"] == "a3"


def test_atomic_write_keeps_old_file_on_failure(data_dir, monkeypatch):
    s = Store(data_dir)
    s.add(SESSION, BLOCK_REC, "keep", "")
    before = open(s.path(SESSION)).read()

    def broken(*a, **k):
        raise RuntimeError("disk full")

    monkeypatch.setattr(store_mod.json, "dump", broken)
    with pytest.raises(RuntimeError):
        s.add(SESSION, BLOCK_REC, "lost", "")
    assert open(s.path(SESSION)).read() == before
    assert not [n for n in os.listdir(data_dir) if n.startswith(".tmp-")]


def test_no_write_when_nothing_changes(data_dir):
    s = Store(data_dir)
    s.add(SESSION, BLOCK_REC, "x", "")
    mtime = os.stat(s.path(SESSION)).st_mtime_ns
    assert s.set_comment(SESSION, "nope", "c") is False
    assert os.stat(s.path(SESSION)).st_mtime_ns == mtime


def _adder(args):
    data_dir, n = args
    s = Store(data_dir)
    return [s.add(SESSION, BLOCK_REC, f"sel {n}-{i}", "")["id"] for i in range(20)]


def test_lock_serialises_concurrent_writers(data_dir):
    Store(data_dir).add(SESSION, BLOCK_REC, "seed", "")
    with multiprocessing.get_context("spawn").Pool(4) as pool:
        ids = [i for chunk in pool.map(_adder, [(data_dir, n) for n in range(4)]) for i in chunk]
    doc = Store(data_dir).load(SESSION)
    assert len(doc["pending"]) == 81
    assert len(set(ids)) == 80
    assert len({a["id"] for a in doc["pending"]}) == 81


def test_bad_json_and_version_raise(data_dir):
    s = Store(data_dir)
    os.makedirs(data_dir)
    with open(s.path(SESSION), "w") as f:
        f.write("{")
    with pytest.raises(StoreError):
        s.load(SESSION)
    with open(s.path(SESSION), "w") as f:
        json.dump({"version": 2}, f)
    with pytest.raises(StoreError, match="version"):
        s.load(SESSION)


def test_clear_scopes(data_dir):
    s = Store(data_dir)
    s.add(SESSION, BLOCK_REC, "1", "")
    s.add(SESSION, BLOCK_REC, "2", "")
    s.add(SESSION, OTHER_REC, "3", "")
    assert s.clear(SESSION, block_id=OTHER_BLOCK) == 1
    assert s.clear(SESSION, window_id="window:nothing") == 0
    assert s.clear(SESSION, window_id=WINDOW) == 2
    s.add(SESSION, BLOCK_REC, "4", "")
    s.add(SESSION, OTHER_REC, "5", "")
    assert s.clear(SESSION) == 2
    assert s.load(SESSION)["pending"] == []


def test_move_to_history_and_restore(data_dir):
    s = Store(data_dir)
    for t in "abc":
        s.add(SESSION, BLOCK_REC, t, "")
    entry = s.move_to_history(SESSION, ["a1", "a3", "zz"], into=OTHER_BLOCK, sent=True, into_name="gm / tab 1 / claude",
                              into_block=OTHER_REC)
    assert [a["id"] for a in entry["annotations"]] == ["a1", "a3"]
    assert entry["sent"] is True and entry["into"] == OTHER_BLOCK and entry["into_name"] == "gm / tab 1 / claude"
    assert entry["pasted_at"]
    doc = s.load(SESSION)
    assert [a["id"] for a in doc["pending"]] == ["a2"]
    assert doc["blocks"][OTHER_BLOCK]["label"] == "logs"
    assert s.move_to_history(SESSION, ["zz"], into=BLOCK, sent=False) is None

    assert s.restore(SESSION, ann_ids=["a3"]) == 1
    doc = s.load(SESSION)
    assert [a["id"] for a in doc["pending"]] == ["a2", "a3"] or [a["id"] for a in doc["pending"]] == ["a3", "a2"]
    assert [a["id"] for a in doc["history"][0]["annotations"]] == ["a1"]
    assert s.restore(SESSION, paste_id=entry["id"]) == 1
    doc = s.load(SESSION)
    assert sorted(a["id"] for a in doc["pending"]) == ["a1", "a2", "a3"]
    assert doc["history"] == []


def test_delete_from_pending_and_history(data_dir):
    s = Store(data_dir)
    s.add(SESSION, BLOCK_REC, "a", "")
    s.add(SESSION, BLOCK_REC, "b", "")
    s.move_to_history(SESSION, ["a2"], into=BLOCK, sent=False)
    assert s.delete(SESSION, ["a1", "a2"]) == 2
    doc = s.load(SESSION)
    assert doc["pending"] == [] and doc["history"] == []


def test_set_comment(data_dir):
    s = Store(data_dir)
    s.add(SESSION, BLOCK_REC, "a", "old")
    assert s.set_comment(SESSION, "a1", "new")
    ann = s.load(SESSION)["pending"][0]
    assert ann["comment"] == "new" and ann["edited_at"]


def test_session_ids_and_load_all(data_dir):
    s = Store(data_dir)
    assert s.session_ids() == []
    s.add(SESSION, BLOCK_REC, "a", "")
    s.add("session:other", OTHER_REC, "b", "")
    with open(os.path.join(data_dir, "junk.json"), "w") as f:
        f.write("not json")
    assert sorted(s.session_ids()) == sorted([SESSION, "session:other"])
    assert len(s.load_all()) == 2


def test_add_needs_block_id(data_dir):
    with pytest.raises(StoreError):
        Store(data_dir).add(SESSION, {}, "a", "")
