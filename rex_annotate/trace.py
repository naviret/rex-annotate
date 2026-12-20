"""Optional timing log, one JSON object per line.

Tracing is on when $REX_ANNOTATE_TRACE names a file, or when trace.jsonl exists
in the store folder (create it to turn tracing on, delete it to turn it off).
Every record has the command, the process ID and a wall-clock time, so runs
can be lined up with key presses made outside the process.
"""
from __future__ import annotations

import contextlib
import json
import os
import time
from typing import Iterator

FILE_NAME = "trace.jsonl"

_path: str | None = None
_cmd = ""
_start = 0.0


def setup(data_dir: str, cmd: str, env=None) -> None:
    """Turn tracing on for this process if it is enabled."""
    global _path, _cmd, _start
    env = os.environ if env is None else env
    if env.get("REX_ANNOTATE_TRACE"):
        _path = os.path.expanduser(env["REX_ANNOTATE_TRACE"])
    else:
        default = os.path.join(data_dir, FILE_NAME)
        _path = default if os.path.exists(default) else None
    _cmd, _start = cmd, time.perf_counter()
    mark("start")


def enabled() -> bool:
    return _path is not None


def _write(event: str, **fields) -> None:
    if _path is None:
        return
    rec = {"t": round(time.time(), 4), "cmd": _cmd, "pid": os.getpid(), "event": event}
    rec.update(fields)
    try:
        with open(_path, "a", encoding="utf-8") as f:
            f.write(json.dumps(rec) + "\n")
    except OSError:
        pass


def mark(event: str, **fields) -> None:
    """A point in time, with the milliseconds since the process started tracing."""
    _write(event, since_ms=round((time.perf_counter() - _start) * 1000, 1), **fields)


@contextlib.contextmanager
def span(name: str, **fields) -> Iterator[None]:
    """Time the block and log how long it took."""
    if _path is None:
        yield
        return
    t = time.perf_counter()
    try:
        yield
    finally:
        _write("span", name=name, ms=round((time.perf_counter() - t) * 1000, 1), **fields)
