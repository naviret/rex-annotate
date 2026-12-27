"""Read and write the system clipboard with the platform's command-line tools."""
from __future__ import annotations

import os
import shutil
import subprocess
import sys

READERS_MAC = [["pbpaste"]]
WRITERS_MAC = [["pbcopy"]]
READERS_WAYLAND = [["wl-paste", "--no-newline"]]
WRITERS_WAYLAND = [["wl-copy"]]
READERS_X11 = [["xclip", "-selection", "clipboard", "-o"], ["xsel", "--clipboard", "--output"]]
WRITERS_X11 = [["xclip", "-selection", "clipboard"], ["xsel", "--clipboard", "--input"]]


class ClipboardError(Exception):
    pass


def _candidates(kind: str, platform: str, env) -> list[list[str]]:
    if platform == "darwin":
        return READERS_MAC if kind == "read" else WRITERS_MAC
    wayland = READERS_WAYLAND if kind == "read" else WRITERS_WAYLAND
    x11 = READERS_X11 if kind == "read" else WRITERS_X11
    return wayland + x11 if env.get("WAYLAND_DISPLAY") else x11 + wayland


def _tools(kind: str, platform: str | None, env) -> list[list[str]]:
    env = os.environ if env is None else env
    platform = platform or sys.platform
    path = env.get("PATH", os.defpath)
    found = []
    for argv in _candidates(kind, platform, env):
        exe = shutil.which(argv[0], path=path)
        if exe:
            found.append([exe] + argv[1:])
    return found


def _names(kind: str, platform: str | None, env) -> str:
    env = os.environ if env is None else env
    return ", ".join(a[0] for a in _candidates(kind, platform or sys.platform, env))


def read(platform: str | None = None, env=None, timeout: float = 3.0) -> tuple[str, str]:
    """Return (text, tool). Raises ClipboardError if no tool works."""
    errors = []
    for argv in _tools("read", platform, env):
        try:
            res = subprocess.run(argv, capture_output=True, timeout=timeout, env=env)
        except (OSError, subprocess.TimeoutExpired) as e:
            errors.append(f"{os.path.basename(argv[0])}: {e}")
            continue
        if res.returncode == 0:
            return res.stdout.decode("utf-8", "replace"), os.path.basename(argv[0])
        errors.append(f"{os.path.basename(argv[0])}: exit {res.returncode}")
    if not errors:
        raise ClipboardError(f"no clipboard tool found (tried {_names('read', platform, env)})")
    raise ClipboardError("could not read the clipboard (" + "; ".join(errors) + ")")


def write(text: str, platform: str | None = None, env=None, timeout: float = 3.0) -> str:
    """Copy text to the clipboard and return the tool used.

    The tool's output goes to /dev/null, not to pipes: on X11 xclip leaves a
    child running to serve pastes, and that child would hold a pipe open so the
    call never saw end of file. A failure is reported by its exit code. The tool
    runs in a session of its own, so closing the terminal doesn't stop that child.
    """
    errors = []
    for argv in _tools("write", platform, env):
        try:
            res = subprocess.run(argv, input=text.encode("utf-8"), stdout=subprocess.DEVNULL,
                                 stderr=subprocess.DEVNULL, timeout=timeout, env=env,
                                 start_new_session=True)
        except (OSError, subprocess.TimeoutExpired) as e:
            errors.append(f"{os.path.basename(argv[0])}: {e}")
            continue
        if res.returncode == 0:
            return os.path.basename(argv[0])
        errors.append(f"{os.path.basename(argv[0])}: exit {res.returncode}")
    if not errors:
        raise ClipboardError(f"no clipboard tool found (tried {_names('write', platform, env)})")
    raise ClipboardError("could not write the clipboard (" + "; ".join(errors) + ")")
