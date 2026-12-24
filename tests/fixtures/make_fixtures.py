#!/usr/bin/env python3
"""Write the fixtures that the Rust port is checked against.

    python3 tests/fixtures/make_fixtures.py [OUT_DIR]

The Python code runs fixed inputs and writes what it produces:

  store/scenario-expected.json  the session file the store ends with after the
                                operations in store/scenario.json
  store/scenario-results.json   what each of those operations returned
  store/extra-fields.json       a session file with fields the store doesn't know
  markdown/scenario.md          that session file's annotations rendered as Markdown
  markdown/mixed-input.json     two session files with awkward annotations, and
  markdown/mixed.md             their pending annotations rendered as Markdown
  names/cases.json              display names for awkward inputs

The Rust tests run the same inputs and must produce the same bytes, and must
write extra-fields.json back unchanged. tests/test_fixtures.py fails when the
committed files no longer match what this script makes.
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

from rex_annotate import markdown, names  # noqa: E402
from rex_annotate import store as store_mod  # noqa: E402

SCENARIO = os.path.join(HERE, "store", "scenario.json")
STAMP = "2026-12-20T08:00:{:02d}Z"
# The home folder the Markdown is rendered with, so cwd /work/api shows as ~/api.
MARKDOWN_HOME = "/work"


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
        "block:x": {"seen_at": "2026-12-20T08:00:00Z", "id": "block:x", "pid": 7, "tags": ["a", "b"],
                    "window": {"index": 1, "id": "window:x", "zoomed": True}},
    },
    "pending": [
        {"id": "a1", "block": "block:x", "captured_at": "2026-12-20T08:00:00Z", "selection": "x",
         "comment": "", "edited_at": "2026-12-20T08:00:01Z", "tags": ["todo"], "score": 0.5},
    ],
    "history": [
        {"id": "p2", "pasted_at": "2026-12-20T08:00:02Z", "into": "block:x", "into_name": "", "sent": False,
         "annotations": [], "via": "key"},
    ],
    "next_id": 3,
    "written_by": {"name": "a later version", "nested": {"empty": {}, "list": []}},
}

BLOCK_ID = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8"
WINDOW_ID = "window:01a25b89-ba8e-791c-86e2-7aa6e8b49aa3"
SESSION_ID = "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e"

# Inputs for each names function. Each case is the function's arguments; None is a
# missing record. \u00a0 and \u3000 check that unicode whitespace is trimmed.
NAME_CASES = {
    "short_id": [
        [BLOCK_ID], [""], ["plain"], ["x:ABCDEF12"], ["session:zz"], ["a:b:c0ffee"], ["ff"], ["block:"],
    ],
    "block_name": [
        [{"label": "claude", "title": "t"}, BLOCK_ID],
        [{"label": "  claude  "}, BLOCK_ID],
        [{"label": "shell", "title": "vim main.py"}, BLOCK_ID],
        [{"label": "shell", "title": "  "}, BLOCK_ID],
        [{"label": "\u00a0", "title": "\u3000vim\u00a0"}, BLOCK_ID],
        [{"label": "Shell"}, BLOCK_ID],
        [{"id": BLOCK_ID}, ""],
        [{"id": ""}, BLOCK_ID],
        [{}, ""],
        [None, BLOCK_ID],
    ],
    "window_name": [
        [{"label": "api", "index": 3}],
        [{"label": " api ", "index": 3}],
        [{"label": "Window 99a11f28", "index": 2}],
        [{"label": "Window ABC", "index": 2}],
        [{"label": "Window 1x", "index": 2}],
        [{"label": "Window  1", "index": 2}],
        [{"label": "window 1", "index": 2}],
        [{"label": "", "index": 1}],
        [{"label": "", "index": 0, "id": WINDOW_ID}],
        [{"label": "Window 99a11f28", "id": WINDOW_ID}],
        [{"id": ""}],
        [{}],
        [None],
    ],
    "session_name": [
        [{"id": SESSION_ID, "label": "gentle-marsh"}],
        [{"id": SESSION_ID, "label": " gm\t"}],
        [{"id": SESSION_ID, "label": "   "}],
        [{"id": SESSION_ID}],
        [{}],
    ],
    "tilde": [
        ["/h/u/projects/api", "/h/u"],
        ["/h/u", "/h/u"],
        ["/h/u/", "/h/u"],
        ["/h/u2/x", "/h/u"],
        ["/h/u/x", "/h/u/"],
        ["/h/other/x", "/h/u"],
        ["relative/x", "/h/u"],
        ["", "/h/u"],
        ["/x", "/"],
        ["/h/u/x", ""],
    ],
    "location": [
        [{"id": SESSION_ID, "label": "gentle-marsh"}, {"label": "shell", "title": "", "window": {"label": "Window 1", "index": 1}}, BLOCK_ID],
        [{"id": SESSION_ID}, {"label": "claude", "window": {"label": "review", "index": 2}}, BLOCK_ID],
        [{}, None, BLOCK_ID],
    ],
}


def ann(i, block, t, selection, comment, local=False):
    """An annotation made at second `t`; `local` writes the time with a +01:00 offset, as
    older files do, instead of in UTC."""
    at = f"2026-12-20T09:00:{t:02d}+01:00" if local else f"2026-12-20T08:00:{t:02d}Z"
    return {"id": f"a{i}", "block": block, "captured_at": at, "selection": selection, "comment": comment}


# Two sessions whose annotations interleave in time, across blocks; rendering groups
# them by block, blocks in order of first capture. Annotations made in the same second
# keep their input order, which is not their order by id, block, session or selection:
# a8 and a7 share second 9 in one block, and at second 10 block:ffff06 and block:eeee05
# are both new. a5 and the other session's a2 have local times with an offset, which
# order by moment among the UTC ones.
MIXED = [
    {
        "version": 1,
        "session": {"id": SESSION_ID, "label": "gentle-marsh"},
        "blocks": {
            "block:aaaa01": {"id": "block:aaaa01", "label": "shell", "title": "make test", "cwd": "/work/api",
                             "window": {"label": "Window 1", "index": 1}},
            "block:bbbb02": {"id": "block:bbbb02", "label": "claude", "cwd": "/work",
                             "window": {"label": "review", "index": 2}},
            "block:cccc03": {"id": "block:cccc03", "label": "logs", "cwd": "/var/log"},
            "block:ffff06": {"id": "block:ffff06", "label": "vim", "cwd": "/work/web"},
        },
        "pending": [
            ann(1, "block:aaaa01", 1, "line one\nline two\n\n", "why?"),
            ann(2, "block:bbbb02", 2, "has ``` inside and `` too", "\n\nfirst\n\nlast\n\n"),
            ann(3, "block:aaaa01", 4, "", "only a comment"),
            ann(4, "block:gone99", 5, "its block has no record", ""),
            ann(5, "block:cccc03", 7, "````", "> already quoted", local=True),
            ann(6, "block:bbbb02", 8, "\n", "selection was only newlines"),
            ann(8, "block:aaaa01", 9, "zz", "same second as the next, listed first"),
            ann(7, "block:aaaa01", 9, "aa", "same second as the one before"),
            ann(9, "block:ffff06", 10, "zz new block", "same second as eeee05's first"),
        ],
        "history": [],
        "next_id": 10,
    },
    {
        "version": 1,
        "session": {"id": "session:01a25b89-ba6c-75d4-b01a-0000000beef0", "label": ""},
        "blocks": {
            "block:dddd04": {"id": "block:dddd04", "title": "htop", "window": {"id": WINDOW_ID}},
            "block:eeee05": {"id": "block:eeee05", "title": "tail", "window": {"id": WINDOW_ID}},
        },
        "pending": [
            ann(1, "block:dddd04", 3, "other session", "a"),
            ann(2, "block:dddd04", 6, "x", "", local=True),
            ann(3, "block:eeee05", 10, "aa new block", "same second as ffff06's first"),
        ],
        "history": [],
        "next_id": 4,
    },
]


def name_cases() -> dict:
    out = {}
    for fn, cases in NAME_CASES.items():
        out[fn] = [{"args": args, "out": getattr(names, fn)(*args)} for args in cases]
    return out


def write_json(path: str, value) -> None:
    with open(path, "w", encoding="utf-8") as f:
        json.dump(value, f, indent=2, ensure_ascii=False)
        f.write("\n")


def make(out_dir: str) -> None:
    for sub in ("store", "markdown", "names"):
        os.makedirs(os.path.join(out_dir, sub), exist_ok=True)
    with open(SCENARIO, encoding="utf-8") as f:
        scenario = json.load(f)
    stamps = (STAMP.format(n) for n in itertools.count())
    real = store_mod.now_iso
    store_mod.now_iso = lambda: next(stamps)
    work = tempfile.mkdtemp(prefix="rex-annotate-fixtures-")
    try:
        s = store_mod.Store(work)
        results = [apply(s, scenario["session"], op) for op in scenario["ops"]]
        shutil.copyfile(s.path(scenario["session"]), os.path.join(out_dir, "store", "scenario-expected.json"))
        doc = s.load(scenario["session"])
        extra = store_mod.Store(work)
        extra._write("session:extra", EXTRA_FIELDS)
        shutil.copyfile(extra.path("session:extra"), os.path.join(out_dir, "store", "extra-fields.json"))
    finally:
        store_mod.now_iso = real
        shutil.rmtree(work)
    write_json(os.path.join(out_dir, "store", "scenario-results.json"), results)

    # Every annotation in the file, pending first, then each paste's.
    items = markdown.pending_items(doc) + [(doc, a) for e in doc["history"] for a in e["annotations"]]
    with open(os.path.join(out_dir, "markdown", "scenario.md"), "w", encoding="utf-8") as f:
        f.write(markdown.render(items, home=MARKDOWN_HOME))
    write_json(os.path.join(out_dir, "markdown", "mixed-input.json"), MIXED)
    mixed = [pair for d in MIXED for pair in markdown.pending_items(d)]
    with open(os.path.join(out_dir, "markdown", "mixed.md"), "w", encoding="utf-8") as f:
        f.write(markdown.render(mixed, home=MARKDOWN_HOME))
    write_json(os.path.join(out_dir, "names", "cases.json"), name_cases())


if __name__ == "__main__":
    out = sys.argv[1] if len(sys.argv) > 1 else HERE
    make(out)
    print(out)
