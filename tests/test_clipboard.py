import os
import pty
import signal
import stat

import pytest

from rex_annotate import clipboard

# Only for a tool that hangs: macOS checks a new program on its first run, which can take seconds on a busy Mac.
DEADLINE = 30


def tool(d, name, body):
    p = d / name
    p.write_text("#!/bin/sh\n" + body + "\n")
    p.chmod(p.stat().st_mode | stat.S_IXUSR)


@pytest.fixture
def bindir(tmp_path):
    d = tmp_path / "tools"
    d.mkdir()
    return d


def env(d, **kw):
    e = {"PATH": str(d)}
    e.update(kw)
    return e


def test_mac_reads_pbpaste(bindir):
    tool(bindir, "pbpaste", "printf 'hello mac'")
    assert clipboard.read("darwin", env(bindir), timeout=DEADLINE) == ("hello mac", "pbpaste")


def test_linux_prefers_wayland_when_set(bindir):
    tool(bindir, "wl-paste", "printf wayland")
    tool(bindir, "xclip", "printf x11")
    assert clipboard.read("linux", env(bindir, WAYLAND_DISPLAY="wayland-0"), timeout=DEADLINE) == ("wayland", "wl-paste")
    assert clipboard.read("linux", env(bindir), timeout=DEADLINE) == ("x11", "xclip")


def test_linux_falls_back_to_xsel_when_xclip_fails(bindir):
    tool(bindir, "xclip", "exit 1")
    tool(bindir, "xsel", "printf from-xsel")
    assert clipboard.read("linux", env(bindir), timeout=DEADLINE) == ("from-xsel", "xsel")


def test_empty_clipboard_is_not_an_error(bindir):
    tool(bindir, "pbpaste", "true")
    assert clipboard.read("darwin", env(bindir), timeout=DEADLINE) == ("", "pbpaste")


def test_no_tool_says_what_it_tried(bindir):
    with pytest.raises(clipboard.ClipboardError, match="wl-paste"):
        clipboard.read("linux", env(bindir, WAYLAND_DISPLAY="w"))
    with pytest.raises(clipboard.ClipboardError, match="pbpaste"):
        clipboard.read("darwin", env(bindir))


def test_all_tools_failing(bindir):
    tool(bindir, "xclip", "exit 3")
    with pytest.raises(clipboard.ClipboardError, match="exit 3"):
        clipboard.read("linux", env(bindir), timeout=DEADLINE)


def test_write(bindir, tmp_path):
    out = tmp_path / "copied"
    tool(bindir, "pbcopy", f"/bin/cat > '{out}'")
    assert clipboard.write("copy me", "darwin", env(bindir), timeout=DEADLINE) == "pbcopy"
    assert out.read_text() == "copy me"


def test_write_linux_fallback(bindir, tmp_path):
    out = tmp_path / "copied"
    tool(bindir, "wl-copy", "exit 1")
    tool(bindir, "xsel", f"/bin/cat > '{out}'")
    assert clipboard.write("x", "linux", env(bindir, WAYLAND_DISPLAY="w"), timeout=DEADLINE) == "xsel"
    assert out.read_text() == "x"


def test_write_returns_while_a_child_keeps_serving(bindir):
    # Like xclip on X11: exit at once, leaving a child that holds the inherited stdout/stderr.
    tool(bindir, "xclip", '/bin/cat > /dev/null; /bin/sleep 60 & echo $! > "$0.pid"')
    assert clipboard.write("x", "linux", env(bindir), timeout=DEADLINE) == "xclip"
    # Fails if the child has already ended.
    os.kill(int((bindir / "xclip.pid").read_text()), signal.SIGTERM)


def test_copied_text_outlives_the_terminal(bindir):
    # Like xclip on X11: a child left behind holds the text and serves it to one paste.
    tool(bindir, "xclip", """case "$*" in *-o) exec /bin/cat "$0.paste" ;; esac
/usr/bin/mkfifo "$0.paste"
text=$(/bin/cat)
printf %s "$text" > "$0.paste" &""")
    pid, primary = pty.fork()
    if pid == 0:
        try:
            clipboard.write("copy me", "linux", env(bindir), timeout=DEADLINE)
            os._exit(0)
        finally:
            os._exit(1)
    status = os.waitpid(pid, 0)[1]
    os.close(primary)
    assert status == 0
    assert clipboard.read("linux", env(bindir), timeout=DEADLINE) == ("copy me", "xclip")
