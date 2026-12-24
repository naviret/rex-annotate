from conftest import BLOCK, OTHER_BLOCK, SESSION, WINDOW
from rex_annotate import tree


def docs():
    current = {
        "session": {"id": SESSION, "label": "gentle-marsh"},
        "blocks": {
            BLOCK: {"label": "shell", "title": "vim", "window": {"id": WINDOW, "label": "Window 1", "index": 2}},
            OTHER_BLOCK: {"label": "logs", "window": {"id": "window:w1", "label": "build", "index": 1}},
        },
        "pending": [
            {"id": "a1", "block": BLOCK, "captured_at": "2026-12-19T10:00:00Z", "selection": "x\ny", "comment": "note"},
            {"id": "a2", "block": OTHER_BLOCK, "captured_at": "2026-12-19T10:01:00Z", "selection": "z", "comment": ""},
        ],
        "history": [
            {"id": "p3", "pasted_at": "2026-12-19T11:00:00Z", "into": BLOCK, "into_name": "gentle-marsh / tab 2 / vim",
             "sent": True, "annotations": [{"id": "a0", "block": BLOCK, "selection": "old", "comment": ""}]},
        ],
    }
    closed = {"session": {"id": "session:gone", "label": "old-work"}, "blocks": {}, "history": [],
              "pending": [{"id": "a1", "block": "block:x", "captured_at": "2026-12-20T00:00:00Z", "selection": "q"}]}
    other = {"session": {"id": "session:live", "label": "restless-atoll"}, "blocks": {}, "history": [],
             "pending": [{"id": "a1", "block": "block:y", "captured_at": "2026-12-18T00:00:00Z", "selection": "r"}]}
    return [closed, other, current]


LIVE = {SESSION: "gentle-marsh", "session:live": "restless-atoll"}


def test_pending_tree_order_and_counts():
    roots = tree.build(docs(), "pending", SESSION, LIVE)
    assert [r.label for r in roots] == ["gentle-marsh", "restless-atoll", "old-work  (closed)"]
    cur = roots[0]
    assert len(cur.pairs) == 2
    assert [w.label for w in cur.children] == ["build", "tab 2"]
    assert [b.label for b in cur.children[1].children] == ["vim"]
    ann = cur.children[1].children[0].children[0]
    assert ann.kind == "ann" and ann.label == '"x"  - note'


def test_live_label_overrides_stored_and_unknown_live():
    d = docs()
    roots = tree.build(d, "pending", SESSION, {SESSION: "renamed"})
    assert roots[0].label == "renamed"
    assert not any("(closed)" in r.label for r in tree.build(d, "pending", SESSION, None))


def test_filter():
    roots = tree.build(docs(), "pending", SESSION, LIVE, needle="NOTE")
    assert [r.label for r in roots] == ["gentle-marsh"]
    assert len(roots[0].pairs) == 1


def test_history_tree():
    d = docs()
    roots = tree.build(d, "history", SESSION, LIVE)
    assert len(roots) == 1
    (paste,) = roots[0].children
    assert paste.label.startswith("Pasted ")
    assert paste.label.endswith("→ gentle-marsh / tab 2 / vim (pasted + Enter)")
    paste.entry["sent"] = False
    (paste,) = tree.build(d, "history", SESSION, LIVE)[0].children
    assert paste.label.endswith("→ gentle-marsh / tab 2 / vim (pasted only)")


def test_flatten_respects_expanded():
    roots = tree.build(docs(), "pending", SESSION, LIVE)
    rows = tree.flatten(roots, {}, lambda n: n.session_id == SESSION)
    assert [r.kind for r in rows][:3] == ["session", "window", "block"]
    assert sum(r.kind == "session" for r in rows) == 3
    rows = tree.flatten(roots, {roots[0].key: False}, lambda n: True)
    assert rows[0].kind == "session" and rows[1].kind == "session"
