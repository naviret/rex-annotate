import json
import os

import pytest

from rex_annotate import trace


@pytest.fixture(autouse=True)
def _trace_off_afterwards(tmp_path):
    yield
    trace.setup(str(tmp_path / "off"), "", env={})


def _records(path):
    with open(path, encoding="utf-8") as f:
        return [json.loads(line) for line in f]


def test_off_by_default(tmp_path):
    trace.setup(str(tmp_path), "paste", env={})
    with trace.span("rex session.view"):
        pass
    trace.mark("end")
    assert not trace.enabled()
    assert os.listdir(tmp_path) == []


def test_on_when_the_file_exists(tmp_path):
    path = tmp_path / trace.FILE_NAME
    path.write_text("")
    trace.setup(str(tmp_path), "paste", env={})
    with trace.span("rex session.view"):
        pass
    trace.mark("end")
    recs = _records(path)
    assert [r["event"] for r in recs] == ["start", "span", "end"]
    assert recs[1]["name"] == "rex session.view" and recs[1]["ms"] >= 0
    assert all(r["cmd"] == "paste" and r["pid"] == os.getpid() and r["t"] > 0 for r in recs)


def test_env_names_the_file(tmp_path):
    path = tmp_path / "elsewhere.jsonl"
    trace.setup(str(tmp_path / "store"), "annotate", env={"REX_ANNOTATE_TRACE": str(path)})
    trace.mark("selection shown")
    assert [r["event"] for r in _records(path)] == ["start", "selection shown"]


def test_span_logs_even_when_the_block_raises(tmp_path):
    path = tmp_path / trace.FILE_NAME
    path.write_text("")
    trace.setup(str(tmp_path), "paste", env={})
    try:
        with trace.span("rex block.event"):
            raise RuntimeError("boom")
    except RuntimeError:
        pass
    assert _records(path)[-1]["name"] == "rex block.event"
