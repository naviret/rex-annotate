import os
import stat

import pytest

from conftest import BLOCK, SESSION, WINDOW
from rex_annotate import rexcli


def exe(path):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("#!/bin/sh\n")
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    return str(path)


def test_override_wins(tmp_path):
    p = exe(tmp_path / "custom" / "rex")
    assert rexcli.find_rex({"REX_ANNOTATE_REX": p, "PATH": ""}, "darwin") == p
    assert rexcli.find_rex({"REX_ANNOTATE_REX": str(tmp_path / "missing"), "PATH": ""}, "darwin") is None


def test_path_needs_exact_lowercase_name(tmp_path):
    # "Rex" is the app binary; a case-insensitive filesystem would also open it as "rex".
    app = tmp_path / "Rex.app" / "Contents" / "MacOS"
    exe(app / "Rex")
    cli = exe(tmp_path / "cli" / "rex")
    env = {"PATH": os.pathsep.join([str(app), str(tmp_path / "cli")]), "HOME": str(tmp_path / "home")}
    assert rexcli.find_rex(env, "darwin") == cli


def test_rex_bin_dir_comes_before_path(tmp_path):
    rex_dir = exe(tmp_path / "rexbin" / "rex")
    other = exe(tmp_path / "other" / "rex")
    env = {"REX_BIN_DIR": str(tmp_path / "rexbin"), "PATH": str(tmp_path / "other"), "HOME": str(tmp_path)}
    assert rexcli.find_rex(env, "linux") == rex_dir
    assert rexcli.find_rex(dict(env, REX_BIN_DIR=""), "linux") == other


def test_macos_falls_back_to_the_apps_server(tmp_path):
    home = tmp_path / "home"
    server = exe(home / rexcli.SERVER_CLI)
    exe(home / "Applications" / rexcli.BUNDLE_CLI)
    env = {"PATH": "", "HOME": str(home)}
    assert rexcli.find_rex(env, "darwin") == server
    assert rexcli.find_rex(env, "linux") is None


def test_call_and_context(fake_rex):
    rex = rexcli.Rex()
    session, block = rex.context(SESSION, BLOCK)
    assert session == {"id": SESSION, "label": "gentle-marsh"}
    assert block == {
        "id": BLOCK, "label": "shell", "title": "vim main.py", "cwd": "/h/u/projects/api",
        "window": {"id": WINDOW, "label": "api", "index": 2},
    }
    methods = [c["method"] for c in fake_rex.calls()]
    assert methods == ["session.view", "block.method", "block.method"]


def test_cwd_falls_back_to_pwd_url(fake_rex, monkeypatch):
    import json
    data = {"block.method:pwd": {"pwd": "file://host/tmp/with%20space"}}
    monkeypatch.setenv("FAKE_REX_DATA", json.dumps(data))
    assert rexcli.Rex().cwd(SESSION, BLOCK) == "/tmp/with space"


def test_deliver_pastes_then_presses_enter(fake_rex):
    rexcli.Rex().deliver(SESSION, BLOCK, "text", send=True)
    calls = fake_rex.calls()
    assert [c["args"]["event"] for c in calls] == [
        {"type": "paste", "payload": {"text": "text"}},
        {"type": "key", "payload": {"key": "enter"}},
    ]
    assert all(c["args"]["block_id"] == BLOCK and c["args"]["session_id"] == SESSION for c in calls)


def test_deliver_without_send(fake_rex):
    rexcli.Rex().deliver(SESSION, BLOCK, "text", send=False)
    assert len(fake_rex.calls()) == 1


def test_failures_raise(fake_rex, monkeypatch):
    monkeypatch.setenv("FAKE_REX_FAIL", "session.list")
    with pytest.raises(rexcli.RexError, match="boom"):
        rexcli.Rex().live_sessions()


def test_missing_cli():
    r = rexcli.Rex()
    r.exe = None
    with pytest.raises(rexcli.RexError, match="REX_ANNOTATE_REX"):
        r.call("session.list")
