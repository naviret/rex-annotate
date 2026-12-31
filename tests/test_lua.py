import json
import os
import shutil
import subprocess

import pytest

from conftest import BLOCK, OTHER_BLOCK, ROOT, SESSION, WINDOW

LUA = os.path.join(ROOT, "lua", "rex-annotate", "init.lua")
# Runs ACTION for a block with a stand-in for Rex's Lua API, whose session.view answers VIEW and whose
# client has ACTIONS, and prints each action the client is asked to perform, then the command of the
# window it opens, one argument a line.
RUN_ACTION = """
local function encode(value)
  if type(value) ~= "table" then
    return type(value) == "string" and '"' .. value .. '"' or tostring(value)
  end
  local fields = {}
  for k, v in pairs(value) do
    fields[#fields + 1] = '"' .. k .. '":' .. encode(v)
  end
  return "{" .. table.concat(fields, ",") .. "}"
end

local actions = {}
rex = {
  action = function(action) actions[action.name] = action.run end,
  bind = function() end,
  call = function(method, params)
    if method == "client.perform" then print(params.client_id .. " " .. params.action) end
    return ({ ["session.view"] = VIEW, ["client.inspect"] = { actions = ACTIONS } })[method]
  end,
  block = { call = function(_, method) return ({ title = { title = "vim" }, pwd = { pwd = "/work" } })[method] end },
  json = { encode = encode },
  layout = { block = function(block) return block end },
  session = {
    new_layer = function(layer)
      print(table.concat(layer.layout.options.command, "\\n"))
      return { layer_id = "layer:1" }
    end,
  },
}
dofile(INIT).setup({ bin = BIN, data_dir = DATA_DIR })
actions[ACTION]({ session_id = SESSION, block_id = BLOCK, client_id = "client:1" })
"""


def test_lua_syntax():
    for tool, args in (("luac", ["-p"]), ("luajit", ["-bl"]), ("lua", None)):
        exe = shutil.which(tool)
        if not exe:
            continue
        if args is None:
            cmd = [exe, "-e", f"assert(loadfile({LUA!r}))"]
        else:
            cmd = [exe, *args, LUA]
        r = subprocess.run(cmd, capture_output=True, text=True)
        assert r.returncode == 0, r.stderr
        return
    pytest.skip("no Lua interpreter (luac, luajit or lua) on PATH")


def test_rex_config_check(tmp_path, rex):
    os.symlink(os.path.join(ROOT, "lua", "rex-annotate"), tmp_path / "rex-annotate")
    (tmp_path / "init.lua").write_text('require("rex-annotate").setup{ keys = { paste = false } }\n')
    r = subprocess.run([rex, "--autostart=false", "config", "check", str(tmp_path / "init.lua")],
                       capture_output=True, text=True, timeout=30)
    assert r.returncode == 0, r.stdout + r.stderr
    assert "bindings: 3" in r.stdout


def to_lua(value):
    if isinstance(value, dict):
        return "{" + ",".join(f"[{json.dumps(k)}]={to_lua(v)}" for k, v in value.items()) + "}"
    if isinstance(value, list):
        return "{" + ",".join(map(to_lua, value)) + "}"
    return json.dumps(value, ensure_ascii=False)


def run_action(tmp_path, view, block_id, program, client_actions=(), action="rex_annotate", data_dir="/data"):
    lua = shutil.which("luajit") or shutil.which("lua")
    if not lua:
        pytest.skip("no Lua interpreter (luajit or lua) on PATH")
    values = {"VIEW": view, "ACTIONS": [{"name": name} for name in client_actions], "INIT": LUA, "BIN": program,
              "SESSION": SESSION, "BLOCK": block_id, "ACTION": action, "DATA_DIR": data_dir}
    script = tmp_path / "run_action.lua"
    script.write_text("".join(f"{k} = {to_lua(v)}\n" for k, v in values.items()) + RUN_ACTION, encoding="utf-8")
    return subprocess.run([lua, str(script)], capture_output=True, text=True)


FLOATING_BLOCK = "block:01a25b89-ba6c-7789-a541-dce7b2000001"
VIEW = {
    "session_id": SESSION,
    "label": "gentle-marsh ✓",
    "windows": [
        {"window_id": "window:01a25b89-0000-0000-0000-00000000a11f", "label": "Window 99a11f28", "layers": []},
        {"window_id": WINDOW, "label": "api", "layers": [
            {"kind": "tiled", "blocks": [{"block_id": BLOCK, "label": "shell"}]},
            {"kind": "floating", "blocks": [{"block_id": FLOATING_BLOCK, "label": "logs"}]},
        ]},
        {"window_id": "window:01a25b89-0000-0000-0000-00000000a120",
         "layers": [{"kind": "tiled", "blocks": [{"block_id": OTHER_BLOCK}]}]},
    ],
}


@pytest.mark.parametrize("view", [VIEW, {}], ids=["view", "empty"])
@pytest.mark.parametrize("block_id", [BLOCK, OTHER_BLOCK, FLOATING_BLOCK, "block:gone"])
def test_lua_and_rust_find_a_block_the_same_way(tmp_path, data_dir, rust_bin, fake_rex, monkeypatch, view, block_id):
    """The Lua module's --context has the records that the program saves when it asks Rex itself."""
    r = run_action(tmp_path, view, block_id, rust_bin)
    assert r.returncode == 0, r.stderr
    context = json.loads(r.stdout.splitlines()[-1])
    # The label is missing when Rex doesn't know the block.
    block = {"label": "", **context["block"]}

    monkeypatch.setenv("FAKE_REX_DATA", json.dumps({
        "session.view": view, "block.method:title": {"title": "vim"}, "block.method:pwd": {"pwd": "/work"}}))
    cli = [rust_bin, "--data-dir", data_dir]
    subprocess.run([*cli, "add", "--session", SESSION, "--block", block_id, "--selection", "x"], check=True)
    (doc,) = json.loads(subprocess.run([*cli, "list", "--json"], check=True, capture_output=True).stdout)
    saved = {"id": block_id, **doc["blocks"][block_id]}
    if "window" in saved:
        saved["window"] = {"id": saved["window"], **doc["windows"][saved["window"]]}
    assert (context["session"], block) == (doc["session"], saved)


@pytest.mark.parametrize("client_actions, performed", [
    (["pane.close", "pane.copy"], ["client:1 pane.copy"]),
    (["pane.close"], []),
], ids=["can copy", "can't copy"])
def test_annotate_copies_the_selection_when_the_client_can(tmp_path, rust_bin, client_actions, performed):
    r = run_action(tmp_path, VIEW, BLOCK, rust_bin, client_actions)
    assert r.returncode == 0, r.stderr
    assert r.stdout.splitlines()[:len(performed) + 1] == [*performed, "/bin/sh"]


WINDOWS = pytest.mark.parametrize("action, name", [
    ("rex_annotate", "annotate"), ("rex_annotate_manager", "manager")], ids=["annotate", "manager"])


@WINDOWS
def test_a_window_runs_the_program_then_closes_its_block(tmp_path, rust_bin, action, name):
    r = run_action(tmp_path, VIEW, BLOCK, rust_bin, action=action)
    assert r.returncode == 0, r.stderr
    command = r.stdout.splitlines()
    assert command[:12] == [
        "/bin/sh", "-c",
        '"$@" || exit; "$REX_BIN_DIR/rex" --autostart=false --timeout 2s block close "$REX_BLOCK" '
        '>/dev/null 2>&1; exit 0',
        "rex-annotate", rust_bin, "--data-dir", "/data", name, "--session", SESSION, "--block", BLOCK]
    if name == "manager":
        assert command[12:] == []
    else:
        assert command[12] == "--context"
        assert json.loads(command[13]) == {
            "session": {"id": SESSION, "label": VIEW["label"]},
            "block": {"id": BLOCK, "label": "shell", "title": "vim", "cwd": "/work",
                      "window": {"id": WINDOW, "label": "api", "index": 2}}}


@WINDOWS
@pytest.mark.parametrize("ending, code", [("exit 0", 0), ("exit 1", 1), ("kill -SEGV $$", 128 + 11)],
                         ids=["success", "failure", "crash"])
def test_the_block_is_closed_unless_the_program_fails(tmp_path, action, name, ending, code):
    """Runs the window's command with stand-ins for the program and for a rex whose close fails."""
    folder = tmp_path / "it's a $HOME folder"
    folder.mkdir()
    for tool, end in (("rex-annotate", ending), ("rex", "exit 3")):
        (folder / tool).write_text(f"#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$LOG\"\necho {tool}\n{end}\n")
        (folder / tool).chmod(0o755)
    view = {**VIEW, "label": "it's `a` $HOME; label"}
    r = run_action(tmp_path, view, BLOCK, str(folder / "rex-annotate"), action=action, data_dir=str(folder))
    assert r.returncode == 0, r.stderr
    command = r.stdout.splitlines()

    log = tmp_path / "log"
    env = {**os.environ, "LOG": str(log), "REX_BIN_DIR": str(folder), "REX_BLOCK": OTHER_BLOCK}
    window = subprocess.run(command, env=env, capture_output=True, text=True, timeout=30)
    # Rex keeps a block open when its program exits with an error.
    assert (window.returncode, window.stdout) == (code, "rex-annotate\n")
    close = ["--autostart=false", "--timeout", "2s", "block", "close", OTHER_BLOCK]
    assert log.read_text().splitlines() == [*command[5:], *(close if code == 0 else [])]


def test_lua_says_when_the_program_is_missing(tmp_path):
    missing = str(tmp_path / "missing")
    r = run_action(tmp_path, VIEW, BLOCK, missing)
    assert r.returncode != 0
    assert (f"rex-annotate: its program is missing from {missing}. "
            "Reinstall rex-annotate, or run install.sh in a source checkout.") in r.stderr
