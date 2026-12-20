from rex_annotate import names


def test_short_id():
    assert names.short_id("block:01a25b89-ba6c-7789-a541-dce7b2190cc8") == "190cc8"
    assert names.short_id("") == "?"


def test_block_name_rules():
    bid = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8"
    assert names.block_name({"label": "claude", "title": "t"}, bid) == "claude"
    assert names.block_name({"label": "shell", "title": "vim main.py"}, bid) == "vim main.py"
    assert names.block_name({"label": "shell", "title": "  "}, bid) == "190cc8"
    assert names.block_name({"id": bid}) == "190cc8"
    assert names.block_name(None, bid) == "190cc8"


def test_window_name_rules():
    assert names.window_name({"label": "api", "index": 3}) == "api"
    assert names.window_name({"label": "Window 99a11f28", "index": 2}) == "tab 2"
    assert names.window_name({"label": "", "index": 1}) == "tab 1"
    assert names.window_name({"label": "Window 99a11f28", "id": "window:01a25b89-ba8e-791c-86e2-7aa6e8b49aa3"}) == "window b49aa3"
    assert names.window_name(None) == "window ?"


def test_session_name_and_location():
    s = {"id": "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e", "label": "gentle-marsh"}
    b = {"label": "shell", "title": "", "window": {"label": "Window 1", "index": 1}}
    assert names.location(s, b, "block:x-190cc8") == "gentle-marsh / tab 1 / 190cc8"
    assert names.session_name({"id": s["id"]}) == "9f134e"


def test_tilde():
    assert names.tilde("/h/u/projects/api", "/h/u") == "~/projects/api"
    assert names.tilde("/h/u", "/h/u") == "~"
    assert names.tilde("/h/other/x", "/h/u") == "/h/other/x"
    assert names.tilde("", "/h/u") == ""
