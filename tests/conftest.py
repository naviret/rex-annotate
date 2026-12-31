import json
import os
import shutil
import stat
import subprocess
import sys
import textwrap

import pytest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

SESSION = "session:01a25b89-ba6c-75d4-b01a-eea06f9f134e"
WINDOW = "window:01a25b89-ba8e-791c-86e2-7aa6e8b49aa3"
BLOCK = "block:01a25b89-ba6c-7789-a541-dce7b2190cc8"
OTHER_BLOCK = "block:01a25b89-ba6c-7789-a541-dce7b258f87c"

FAKE_REX = textwrap.dedent('''\
    #!{python}
    """Stand-in for the rex CLI: logs each api call and answers from canned data."""
    import json, os, sys
    argv = sys.argv[1:]
    data = json.loads(sys.stdin.read() or "{{}}") if "-" in argv else {{}}
    method = [a for a in argv if not a.startswith("-")][2] if "api" in argv else ""
    if "-s" in argv:
        method = argv[argv.index("-s") + 2]
    with open(os.environ["FAKE_REX_LOG"], "a") as f:
        f.write(json.dumps({{"method": method, "args": data}}) + "\\n")
    if method == os.environ.get("FAKE_REX_FAIL"):
        sys.stderr.write("boom\\n")
        sys.exit(1)
    canned = json.loads(os.environ.get("FAKE_REX_DATA", "{{}}"))
    key = method + (":" + data.get("method", "") if method == "block.method" else "")
    print(json.dumps(canned.get(key, {{}})))
''')


@pytest.fixture(scope="session")
def rust_bin():
    """The rex-annotate binary: $REX_ANNOTATE_RUST_BIN, else built once with cargo."""
    if os.environ.get("REX_ANNOTATE_RUST_BIN"):
        return os.environ["REX_ANNOTATE_RUST_BIN"]
    if not shutil.which("cargo"):
        pytest.skip("cargo not found, so there is no rex-annotate to test")
    subprocess.run(["cargo", "build", "--quiet"], cwd=ROOT, check=True)
    target = os.path.join(ROOT, os.environ.get("CARGO_TARGET_DIR") or "target")
    return os.path.join(target, "debug", "rex-annotate")


@pytest.fixture
def rex(rust_bin):
    """The real rex CLI, as the program finds it."""
    found = subprocess.run([rust_bin, "rex-path"], capture_output=True, text=True)
    if found.returncode != 0:
        pytest.skip(found.stderr.strip())
    return found.stdout.strip()


def canned():
    return {
        "session.view": {
            "session_id": SESSION,
            "label": "gentle-marsh",
            "windows": [
                {"window_id": "window:01a25b89-0000-0000-0000-00000000a11f", "label": "Window 99a11f28", "layers": []},
                {
                    "window_id": WINDOW,
                    "label": "api",
                    "layers": [{"kind": "tiled", "blocks": [{"block_id": BLOCK, "label": "shell"}]}],
                },
            ],
        },
        "block.method:title": {"title": "vim main.py"},
        "block.method:process": {"foreground": {"cwd": "/h/u/projects/api"}},
        "session.list": {"sessions": [{"session_id": SESSION, "label": "gentle-marsh"}]},
    }


@pytest.fixture
def data_dir(tmp_path, monkeypatch):
    d = tmp_path / "data"
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "xdg"))
    monkeypatch.delenv("REX_ANNOTATE_DIR", raising=False)
    return str(d)


@pytest.fixture
def fake_rex(tmp_path, monkeypatch):
    path = tmp_path / "bin" / "rex"
    path.parent.mkdir()
    path.write_text(FAKE_REX.format(python=sys.executable))
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    log = tmp_path / "rex.log"
    monkeypatch.setenv("REX_ANNOTATE_REX", str(path))
    monkeypatch.setenv("FAKE_REX_LOG", str(log))
    monkeypatch.setenv("FAKE_REX_DATA", json.dumps(canned()))

    class Fake:
        exe = str(path)

        @staticmethod
        def calls():
            if not log.exists():
                return []
            return [json.loads(line) for line in log.read_text().splitlines()]

    return Fake


@pytest.fixture
def clipboard(tmp_path):
    """The file that the stand-in clipboard tools read and write."""
    text = tmp_path / "clipboard.txt"
    text.write_text("", encoding="utf-8")
    read, write = f"exec /bin/cat '{text}'", f"exec /bin/cat > '{text}'"
    tools = tmp_path / "tools"
    tools.mkdir()
    for name, script in [("pbpaste", read), ("pbcopy", write), ("xclip", f'case "$*" in *-o*) {read};; esac\n{write}')]:
        (tools / name).write_text(f"#!/bin/sh\n{script}\n")
        (tools / name).chmod(0o755)
        # macOS checks a new program on its first run, which can outlast the window's limit on a busy Mac.
        subprocess.run([tools / name], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, check=True)
    return text


@pytest.fixture
def open_terminal_window(tmp_path, rust_bin, fake_rex, clipboard):
    """Opens a window of rex-annotate for BLOCK in a pseudo-terminal: the command and its extra
    arguments. It gets the stand-in rex and clipboard tools and a store of its own."""
    from pty_window import Window

    windows = []

    def open_(command, *args):
        env = {"PATH": str(tmp_path / "tools"), "HOME": str(tmp_path), "TERM": "xterm-256color",
               **{name: os.environ[name] for name in ("REX_ANNOTATE_REX", "FAKE_REX_LOG", "FAKE_REX_DATA")}}
        windows.append(Window([rust_bin, "--data-dir", str(tmp_path / "data"), command,
                               "--session", SESSION, "--block", BLOCK, *args], env))
        return windows[-1]

    yield open_
    for window in windows:
        window.close()
