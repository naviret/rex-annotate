import os
import stat
import subprocess

from conftest import ROOT

INSTALL = os.path.join(ROOT, "install.sh")


def stub_rex(tmp_path):
    p = tmp_path / "stub-rex"
    log = tmp_path / "stub.log"
    p.write_text(f"#!/bin/sh\necho \"$@\" >> '{log}'\necho 'bindings: 9'\n")
    p.chmod(p.stat().st_mode | stat.S_IXUSR)
    return str(p), log


def run(tmp_path, *args):
    rex, log = stub_rex(tmp_path)
    env = dict(os.environ, REX_CONFIG=str(tmp_path / "cfg" / "init.lua"), REX_ANNOTATE_REX=rex)
    r = subprocess.run(["sh", INSTALL, *args], capture_output=True, text=True, env=env)
    return r, log


def test_link_only_prints_require_line(tmp_path):
    r, log = run(tmp_path)
    assert r.returncode == 0, r.stderr
    link = tmp_path / "cfg" / "rex-annotate"
    assert os.readlink(link) == os.path.join(os.path.realpath(ROOT), "lua", "rex-annotate")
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
