"""Stored timestamps: written in UTC with Z, read back (also on Python 3.9, which has no Z in
fromisoformat) and ordered by moment together with older local-offset ones."""
import datetime as dt
import re

from conftest import BLOCK, OTHER_BLOCK, SESSION
from rex_annotate import markdown
from rex_annotate import store as store_mod
from rex_annotate.app import when
from rex_annotate.store import Store, from_iso, time_key

UTC = dt.timezone.utc


def test_now_is_utc_to_the_second():
    assert re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ", store_mod.now_iso())
    t = dt.datetime(2026, 12, 23, 6, 43, 42, 900000, tzinfo=dt.timezone(dt.timedelta(hours=1)))
    assert store_mod.utc_iso(t) == "2026-12-23T05:43:42Z"


def test_from_iso_takes_z():
    assert from_iso("2026-12-23T05:43:42Z") == dt.datetime(2026, 12, 23, 5, 43, 42, tzinfo=UTC)
    assert from_iso("2026-12-23T06:43:42+01:00") == from_iso("2026-12-23T05:43:42Z")


def test_when_shows_z_times_locally():
    t = dt.datetime(2026, 12, 23, 5, 43, 42, tzinfo=UTC)
    assert when("2026-12-23T05:43:42Z", now=t) == t.astimezone().strftime("%H:%M")
    later = t + dt.timedelta(days=1)
    assert when("2026-12-23T05:43:42Z", now=later) == "yesterday " + t.astimezone().strftime("%H:%M")


def test_time_key_orders_by_moment_unparseable_first():
    stamps = ["2026-12-20T08:30:00Z", "2026-12-20T09:00:00+01:00", "soon", "", "2026-12-20T09:00:00", None]
    # 09:00+01:00 is 08:00 UTC. No offset counts as not a time, like garbled text.
    assert sorted(stamps, key=time_key) == ["soon", "", "2026-12-20T09:00:00", None,
                                            "2026-12-20T09:00:00+01:00", "2026-12-20T08:30:00Z"]


def _note(i, block, at):
    return {"id": f"a{i}", "block": block, "captured_at": at, "selection": "", "comment": f"c{i}"}


def test_markdown_orders_mixed_offsets_by_moment():
    doc = {"session": {"id": SESSION, "label": "s"}, "blocks": {},
           "pending": [_note(1, BLOCK, "2026-12-20T08:30:00Z"), _note(2, OTHER_BLOCK, "2026-12-20T09:00:00+01:00")]}
    out = markdown.render(markdown.pending_items(doc), home="/h")
    assert out.index("> c2") < out.index("> c1")


def test_restore_orders_pending_by_moment(data_dir):
    s = Store(data_dir)
    with s.transaction(SESSION) as doc:
        doc["pending"] = [_note(1, BLOCK, "2026-12-20T08:30:00Z")]
        doc["history"] = [{"id": "p4", "annotations": [_note(2, BLOCK, "2026-12-20T09:00:00+01:00"),
                                                       _note(3, BLOCK, "soon")]}]
    assert s.restore(SESSION, paste_id="p4") == 2
    assert [a["id"] for a in s.load(SESSION)["pending"]] == ["a3", "a2", "a1"]
