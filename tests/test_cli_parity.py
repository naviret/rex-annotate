"""The Rust CLI against the Python one: the same commands must give the same output and files."""
import datetime as dt
import json
import os
import re
import subprocess
import sys
import time

from conftest import BLOCK, OTHER_BLOCK, ROOT, SESSION, WINDOW

BIN = os.path.join(ROOT, "bin", "rex-annotate")
OTHER_SESSION = "session:01a25b89-0000-75d4-b01a-0000000000aa"
# A timestamp field in the store files and --json output. Quotes inside a JSON string are
# escaped, so this can't match text in a selection or comment.
ISO_FIELD = re.compile(r'("(?:seen_at|captured_at|edited_at|pasted_at)": ")([^"]*)(?=")')
# A paste's line in list --history.
SHORT_TIME = re.compile(r"^(  p\d+  Pasted )(yesterday )?(\d\d:\d\d)(?= → )", re.M)


def where(cwd):
    return json.dumps({
        "session": {"id": SESSION, "label": "gentle-marsh"},
        "block": {"label": "shell", "title": "vim ✓.py", "cwd": cwd,
                  "window": {"id": WINDOW, "label": "Window 99a11f28", "index": 2}},
    }, ensure_ascii=False)


def steps(home):
    """(args, stdin, compare): "text" compares stdout, stderr and exit code; "json" compares stdout
    as JSON; "code" only the exit code (clap and argparse word errors differently)."""
    s = ["--session", SESSION]
    return [
        (["add", *s, "--block", BLOCK, "--selection", "héllo ✓ 🦀\nsecond", "--comment", "why\n\nmore", "--no-rex"],
         "", "text"),
        (["add", *s, "--block", BLOCK, "--comment", "- dash first"], "\x1b[31mred\x1b[0m\r\n\ttab\x07\rlast", "text"),
        (["add", *s, "--block", OTHER_BLOCK, "--selection", "   \n \t \n", "--comment", ""], "", "text"),
        (["add", *s, "--block", OTHER_BLOCK, "--selection", "  " + "é✓" * 40 + "  ", "--comment", "ü" * 70], "", "text"),
        (["add", "--session", OTHER_SESSION, "--block", BLOCK, "--selection", "```\ncode\n```"], "", "text"),
        (["edit", *s, "a1", "--comment", "edited ✓\n> quoted"], "", "text"),
        (["edit", *s, "zz", "--comment", "x"], "", "text"),
        (["list"], "", "text"),
        (["list", "--json"], "", "text"),
        (["list", *s], "", "text"),
        (["render", *s], "", "text"),
        (["render", *s, "--json"], "", "json"),
        (["move-to-history", *s, "--block", OTHER_BLOCK, "--ids", "a2", "--sent"], "", "json"),
        (["move-to-history", *s, "--block", BLOCK, "--ids", "a1,zz,,a3", "--where", where(home + "/proj")], "", "json"),
        (["move-to-history", *s, "--block", OTHER_BLOCK, "--ids", "a4"], "", "json"),
        (["move-to-history", *s, "--block", BLOCK, "--ids", "nope"], "", "json"),
        (["move-to-history", *s, "--block", BLOCK, "--ids", "a1", "--where", "[1]"], "", "code"),
        (["move-to-history", *s, "--block", BLOCK, "--ids", "a1", "--where", "{nope"], "", "code"),
        (["list", "--history"], "", "text"),
        (["list", "--history", "--json"], "", "text"),
        (["render", *s, "--json"], "", "json"),
        (["render", *s], "", "text"),
        (["restore-from-history", *s, "--ids", "a3", "zz"], "", "text"),
        (["restore-from-history", *s, "--paste", "p6"], "", "text"),
        (["render", *s], "", "text"),
        (["list", *s], "", "text"),
        (["restore-from-history", *s], "", "code"),
        (["delete", *s, "a2", "zz"], "", "text"),
        (["delete", *s], "", "code"),
        (["add", *s, "--block", OTHER_BLOCK, "--selection", "late"], "", "text"),
        (["clear", *s, "--window", WINDOW], "", "text"),
        (["clear", *s, "--block", OTHER_BLOCK], "", "text"),
        (["clear", *s], "", "text"),
        (["list", "--history", "--session", SESSION], "", "text"),
        (["list", "--json", "--history", "--session", OTHER_SESSION], "", "text"),
        (["path", *s], "", "text"),
        (["render", "--session", "session:none"], "", "text"),
        (["add", *s, "--block", "", "--selection", "x"], "", "text"),
        (["nope"], "", "code"),
    ]


def replace_times(text, started):
    """`text` with its timestamps as <TIME>. Each must be from this run, and ISO ones must be local
    time in whole seconds with a numeric offset, like 2026-12-24T10:00:00+01:00."""
    now = dt.datetime.now().astimezone()

    def iso(m):
        t = dt.datetime.fromisoformat(m[2])
        assert m[2] == t.astimezone().isoformat(timespec="seconds"), f"timestamp format: {m[0]}"
        assert started <= t <= now, f"not a time from this run: {m[0]}"
        return m[1] + "<TIME>"

    def short(m):
        minute = dt.timedelta(minutes=1)
        first = started.replace(second=0)
        minutes = [(first + i * minute).astimezone().strftime("%H:%M") for i in range((now - first) // minute + 1)]
        assert m[3] in minutes, f"not a time from this run: {m[0]}"
        assert not m[2] or started.date() < now.date(), f"not yesterday: {m[0]}"
        return m[1] + "<TIME>"

    return SHORT_TIME.sub(short, ISO_FIELD.sub(iso, text))


def wait_for_next_second():
    time.sleep(1.01 - time.time() % 1)


def result(r, data_dir, compare, started):
    out, err = (replace_times(b.decode().replace(data_dir, "<DATA>"), started) for b in (r.stdout, r.stderr))
    if compare == "json":
        return r.returncode, json.loads(out), err
    return (r.returncode, out, err) if compare == "text" else (r.returncode,)


def trace_shape(data_dir):
    """The parts of the trace the e2e timing report reads: each command's events in order,
    and the store spans of move-to-history."""
    with open(os.path.join(data_dir, "trace.jsonl"), encoding="utf-8") as f:
        recs = [json.loads(line) for line in f]
    return [(r["cmd"], r["event"], r.get("name"), "since_ms" in r or "ms" in r) for r in recs
            if r["event"] != "span" or r["cmd"] == "move-to-history"]


def test_rust_matches_python(tmp_path, rust_bin):
    home = str(tmp_path / "home")
    env = dict(os.environ, HOME=home, REX_ANNOTATE_REX="/nonexistent")
    env.pop("REX_ANNOTATE_TRACE", None)
    bins = {"python": [sys.executable, BIN], "rust": [rust_bin]}
    dirs = {name: str(tmp_path / name) for name in bins}
    for d in dirs.values():
        os.makedirs(d)
        open(os.path.join(d, "trace.jsonl"), "w").close()

    started = dt.datetime.now().astimezone().replace(microsecond=0)
    diffs = []
    for args, stdin, compare in steps(home):
        if args[0] == "add":
            # restore-from-history sorts by captured_at, which has whole seconds: annotations made
            # in the same second would stay in the order they were restored in.
            wait_for_next_second()
        got = {}
        for name, argv in bins.items():
            r = subprocess.run([*argv, "--data-dir", dirs[name], *args], input=stdin.encode(),
                               capture_output=True, env=env)
            got[name] = result(r, dirs[name], compare, started)
        if got["python"] != got["rust"]:
            diffs.append((args, got))
    assert not diffs, "\n\n".join(f"{a}\n  python: {g['python']!r}\n  rust:   {g['rust']!r}" for a, g in diffs)

    names = {name: sorted(os.listdir(d)) for name, d in dirs.items()}
    assert names["python"] == names["rust"]
    for f in names["python"]:
        if f.endswith(".json"):
            texts = {}
            for name, d in dirs.items():
                with open(os.path.join(d, f), "rb") as fh:
                    texts[name] = replace_times(fh.read().decode(), started)
            assert texts["python"] == texts["rust"], f
    assert trace_shape(dirs["python"]) == trace_shape(dirs["rust"])
