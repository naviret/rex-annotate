import os
import shutil
import subprocess

import pytest

from conftest import ROOT
from rex_annotate.rexcli import find_rex

LUA = os.path.join(ROOT, "lua", "rex-annotate", "init.lua")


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


def test_rex_config_check(tmp_path):
    rex = find_rex()
    if not rex:
        pytest.skip("rex CLI not found")
    os.symlink(os.path.join(ROOT, "lua", "rex-annotate"), tmp_path / "rex-annotate")
    (tmp_path / "init.lua").write_text('require("rex-annotate").setup{ keys = { paste = false } }\n')
    r = subprocess.run([rex, "--autostart=false", "config", "check", str(tmp_path / "init.lua")],
                       capture_output=True, text=True, timeout=30)
    assert r.returncode == 0, r.stdout + r.stderr
    assert "bindings: 3" in r.stdout
