"""The archive that scripts/package-release.sh makes, $REX_ANNOTATE_ARCHIVE, installed into a temporary Rex config."""
import os
import re
import subprocess
import tarfile

import pytest

from conftest import ROOT

ARCHIVE = os.environ.get("REX_ANNOTATE_ARCHIVE")
pytestmark = pytest.mark.skipif(not ARCHIVE, reason="$REX_ANNOTATE_ARCHIVE names no archive to test")

# The line that installs the module, then one that writes down where it expects its program.
SETUP = """require("rex-annotate").setup{}
local file = assert(io.open(PROGRAM_PATH, "w"))
file:write(require("rex-annotate").defaults.bin)
file:close()
"""
# How rexpkg's loader finds a module in plugins/<id>/lua.
REXPKG_PATH = """local lua = CONFIG .. "/plugins/rex-annotate/lua/"
package.path = package.path .. ";" .. lua .. "?.lua;" .. lua .. "?/init.lua"
"""


def unpack(into, strip=0):
    into.mkdir(parents=True)
    subprocess.run(["tar", "-xzf", ARCHIVE, "-C", into, f"--strip-components={strip}"], check=True)


def cargo_version():
    with open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8") as f:
        return re.search(r'^version = "(.*)"$', f.read(), re.M)[1]


def test_files():
    with tarfile.open(ARCHIVE) as archive:
        members = archive.getmembers()
    files = {m.name: m.mode for m in members if m.isfile()}
    assert files == {
        "rex-annotate/LICENSE": 0o644,
        "rex-annotate/README.md": 0o644,
        "rex-annotate/bin/rex-annotate": 0o755,
        "rex-annotate/licenses/licenses.txt": 0o644,
        "rex-annotate/licenses/rust-standard-library.html": 0o644,
        "rex-annotate/lua/rex-annotate/init.lua": 0o644,
    }
    assert all(m.isfile() or m.isdir() for m in members)
    assert [m.name for m in members] == sorted(m.name for m in members)
    assert {(m.uid, m.gid, m.uname, m.gname) for m in members} == {(0, 0, "", "")}
    assert len({m.mtime for m in members}) == 1


@pytest.mark.parametrize("layout", ["rexpkg", "by hand"])
def test_install(tmp_path, rex, layout):
    config = tmp_path / "config"
    values = f"CONFIG, PROGRAM_PATH = [[{config}]], [[{tmp_path / 'program-path'}]]\n"
    if layout == "rexpkg":
        unpack(config / "plugins" / "rex-annotate", strip=1)
        values += REXPKG_PATH
    else:
        unpack(tmp_path / "opt")
        config.mkdir()
        os.symlink(tmp_path / "opt" / "rex-annotate" / "lua" / "rex-annotate", config / "rex-annotate")
    (config / "init.lua").write_text(values + SETUP)

    r = subprocess.run([rex, "--autostart=false", "config", "check", str(config / "init.lua")],
                       capture_output=True, text=True, timeout=30)
    assert r.returncode == 0, r.stdout + r.stderr
    assert "bindings: 4" in r.stdout and "actions: 4" in r.stdout, r.stdout

    program = (tmp_path / "program-path").read_text()
    assert program.startswith(str(config))
    r = subprocess.run([program, "--version"], capture_output=True, text=True)
    assert (r.returncode, r.stdout) == (0, f"rex-annotate {cargo_version()}\n"), r.stderr
