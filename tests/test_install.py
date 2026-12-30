import os
import shutil
import stat
import subprocess

import pytest

from conftest import ROOT

INSTALL = os.path.join(ROOT, "install.sh")


@pytest.fixture(autouse=True)
def cargo(tmp_path, monkeypatch):
    """A stand-in cargo, first on PATH. It logs its arguments to the returned file and builds nothing."""
    log = tmp_path / "cargo.log"
    stub(tmp_path / "bin" / "cargo", f"echo \"$@\" >> '{log}'")
    monkeypatch.setenv("PATH", f"{tmp_path / 'bin'}:{os.environ['PATH']}")
    return log


def stub(path, script):
    path.parent.mkdir(exist_ok=True)
    path.write_text(f"#!/bin/sh\n{script}\n")
    path.chmod(path.stat().st_mode | stat.S_IXUSR)


def run(tmp_path, *args):
    rex, log = tmp_path / "stub-rex", tmp_path / "stub.log"
    stub(rex, f"echo \"$@\" >> '{log}'\necho 'bindings: 9'")
    env = dict(os.environ, REX_CONFIG=str(tmp_path / "cfg" / "init.lua"), REX_ANNOTATE_REX=str(rex))
    r = subprocess.run(["/bin/sh", INSTALL, *args], capture_output=True, text=True, env=env)
    return r, log


def test_link_only_prints_require_line(tmp_path, cargo):
    r, log = run(tmp_path)
    assert r.returncode == 0, r.stderr
    root = os.path.realpath(ROOT)
    assert cargo.read_text() == f"install --path {root} --root {root} --locked --no-track --force\n"
    link = tmp_path / "cfg" / "rex-annotate"
    assert os.readlink(link) == os.path.join(root, "lua", "rex-annotate")
    assert 'require("rex-annotate").setup{}' in r.stdout
    assert not (tmp_path / "cfg" / "init.lua").exists()
    assert not log.exists()
    r, _ = run(tmp_path)
    assert "Already linked" in r.stdout


def test_enable_backs_up_and_appends_once(tmp_path):
    cfg = tmp_path / "cfg"
    cfg.mkdir()
    init = cfg / "init.lua"
    init.write_text('rex.bind("cmd+k", "com.superlogical.terminal.clear")')
    r, log = run(tmp_path, "--enable")
    assert r.returncode == 0, r.stderr
    backups = [n for n in os.listdir(cfg) if n.startswith("init.lua.bak-")]
    assert len(backups) == 1
    assert (cfg / backups[0]).read_text() == 'rex.bind("cmd+k", "com.superlogical.terminal.clear")'
    assert init.read_text() == 'rex.bind("cmd+k", "com.superlogical.terminal.clear")\nrequire("rex-annotate").setup{}\n'
    assert "config reload" in log.read_text()
    r, _ = run(tmp_path, "--enable")
    assert "already requires" in r.stdout
    assert init.read_text().count("rex-annotate") == 1


def test_refuses_foreign_link(tmp_path):
    cfg = tmp_path / "cfg"
    cfg.mkdir()
    os.symlink("/elsewhere", cfg / "rex-annotate")
    r, _ = run(tmp_path)
    assert r.returncode == 1 and "already links" in r.stderr


def test_failed_build_changes_nothing(tmp_path):
    stub(tmp_path / "bin" / "cargo", "echo 'error: could not compile' >&2\nexit 101")
    r, log = run(tmp_path, "--enable")
    assert r.returncode != 0 and "could not compile" in r.stderr
    assert not (tmp_path / "cfg").exists() and not log.exists()


def test_without_cargo_says_how_to_get_rust(tmp_path, monkeypatch):
    (tmp_path / "bin" / "cargo").unlink()
    os.symlink(shutil.which("dirname"), tmp_path / "bin" / "dirname")
    monkeypatch.setenv("PATH", str(tmp_path / "bin"))
    r, log = run(tmp_path, "--enable")
    assert r.returncode == 1 and "https://rustup.rs" in r.stderr
    assert not (tmp_path / "cfg").exists() and not log.exists()
