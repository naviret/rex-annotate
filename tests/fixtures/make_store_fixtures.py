#!/usr/bin/env python3
"""Write the store fixtures that the Rust store is checked against.

    python3 tests/fixtures/make_store_fixtures.py [OUT_DIR]

The Python store runs the operations in store/scenario.json with fixed
timestamps and writes:

  scenario-expected.json  the session file it ends with
  scenario-results.json   what each operation returned
  extra-fields.json       a session file with fields the store doesn't know

The Rust tests run the same operations and must produce the same bytes, and must
write extra-fields.json back unchanged. tests/test_store_fixtures.py fails when
the committed files no longer match what this script makes.
"""
from __future__ import annotations

import itertools
import json
import os
import shutil
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(os.path.dirname(HERE)))

from rex_annotate import store as store_mod  # noqa: E402

SCENARIO = os.path.join(HERE, "store", "scenario.json")
STAMP = "2026-12-20T09:00:{:02d}+01:00"


def apply(s, session: str, op: dict):
    kind = op["op"]
    if kind == "add":
        label = op.get("session_label")
        return s.add(session, op["block"], op["selection"], op["comment"],
                     session={"id": session, "label": label} if label else None)
    if kind == "set_comment":
        return s.set_comment(session, op["id"], op["comment"])
    if kind == "move_to_history":
        return s.move_to_history(session, op["ids"], into=op["into"], sent=op["sent"],
                                 into_name=op["into_name"], into_block=op.get("into_block"))
    if kind == "restore":
        return s.restore(session, ann_ids=op.get("ids"), paste_id=op.get("paste_id"))
    if kind == "delete":
        return s.delete(session, op["ids"])
    if kind == "clear":
        return s.clear(session, window_id=op.get("window_id"), block_id=op.get("block_id"))
    raise ValueError(f"unknown op {kind!r}")


EXTRA_FIELDS = {
    "version": 1,
    "session": {"id": "session:extra", "label": "with-extras", "colour": "teal"},
    "blocks": {
        "block:x": {"seen_at": "2026-12-20T09:00:00+01:00", "id": "block:x", "pid": 7, "tags": ["a", "b"],
                    "window": {"index": 1, "id": "window:x", "zoomed": True}},
    },
    "pending": [
        {"id": "a1", "block": "block:x", "captured_at": "2026-12-20T09:00:00+01:00", "selection": "x",
         "comment": "", "edited_at": "2026-12-20T09:00:01+01:00", "tags": ["todo"], "score": 0.5},
    ],
    "history": [
        {"id": "p2", "pasted_at": "2026-12-20T09:00:02+01:00", "into": "block:x", "into_name": "", "sent": False,
         "annotations": [], "via": "key"},
    ],
    "next_id": 3,
    "written_by": {"name": "a later version", "nested": {"empty": {}, "list": []}},
}


def make(out_dir: str) -> None:
    with open(SCENARIO, encoding="utf-8") as f:
        scenario = json.load(f)
    stamps = (STAMP.format(n) for n in itertools.count())
    real = store_mod.now_iso
    store_mod.now_iso = lambda: next(stamps)
    work = tempfile.mkdtemp(prefix="rex-annotate-fixtures-")
    try:
        s = store_mod.Store(work)
        results = [apply(s, scenario["session"], op) for op in scenario["ops"]]
        shutil.copyfile(s.path(scenario["session"]), os.path.join(out_dir, "scenario-expected.json"))
        extra = store_mod.Store(work)
        extra._write("session:extra", EXTRA_FIELDS)
        shutil.copyfile(extra.path("session:extra"), os.path.join(out_dir, "extra-fields.json"))
    finally:
        store_mod.now_iso = real
        shutil.rmtree(work)
    with open(os.path.join(out_dir, "scenario-results.json"), "w", encoding="utf-8") as f:
        json.dump(results, f, indent=2, ensure_ascii=False)
        f.write("\n")


if __name__ == "__main__":
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "store")
    make(out)
    print(out)
