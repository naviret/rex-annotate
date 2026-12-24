"""rex-annotate command line: the one entry point for every store operation."""
from __future__ import annotations

import argparse
import json
import sys

from . import __version__, app, markdown, names
from .rexcli import Rex, RexError, find_rex
from .store import Store, StoreError
from . import trace


def _parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="rex-annotate", description=__doc__)
    p.add_argument("--version", action="version", version=__version__)
    p.add_argument("--data-dir", help="store directory (default $REX_ANNOTATE_DIR or $XDG_DATA_HOME/rex-annotate)")
    sub = p.add_subparsers(dest="cmd", required=True)

    def cmd(name, help_, session=True, block=False):
        sp = sub.add_parser(name, help=help_)
        if session:
            sp.add_argument("--session", required=True, help="Rex session ID")
        if block:
            sp.add_argument("--block", required=True, help="Rex block ID")
        return sp

    sp = cmd("annotate", "open the annotate window for a block", block=True)
    sp.add_argument("--where", type=_where, help="the session and block records as JSON, from the Lua module; "
                    "without it the window asks Rex")
    sp.add_argument("--delay", type=float, default=0.0, help="seconds to wait before reading the clipboard")
    cmd("manager", "open the annotation manager", block=True)

    sp = cmd("paste", "paste this session's pending annotations into a block and move them to history", block=True)
    sp.add_argument("--send", action="store_true", help="press Enter after pasting")

    sp = cmd("add", "add an annotation (selection from --selection or stdin)", block=True)
    sp.add_argument("--comment", default="")
    sp.add_argument("--selection", help="selected text; read from stdin when left out")
    sp.add_argument("--no-rex", action="store_true", help="do not ask Rex for names and cwd")

    sp = cmd("list", "list annotations", session=False)
    sp.add_argument("--session", help="only this session")
    sp.add_argument("--history", action="store_true", help="list paste history instead of pending")
    sp.add_argument("--json", action="store_true")

    sp = cmd("render", "print this session's pending annotations as Markdown")
    sp.add_argument("--json", action="store_true", help='print {"text": ..., "ids": [...]} instead')

    sp = cmd("move-to-history", "move annotations to history after something else pasted them into a block", block=True)
    sp.add_argument("--ids", required=True, help="comma-separated annotation IDs")
    sp.add_argument("--sent", action="store_true", help="Enter was pressed after the paste")
    sp.add_argument("--where", type=_where, help="the session and target block records as JSON")

    sp = cmd("edit", "replace a pending annotation's comment")
    sp.add_argument("id")
    sp.add_argument("--comment", required=True)

    sp = cmd("delete", "delete annotations from pending or history")
    sp.add_argument("ids", nargs="+")

    sp = cmd("clear", "clear pending annotations in the session, a window or a block")
    sp.add_argument("--window", help="only this window ID")
    sp.add_argument("--block", help="only this block ID")

    sp = cmd("restore-from-history", "move annotations from history back to pending")
    g = sp.add_mutually_exclusive_group(required=True)
    g.add_argument("--paste", help="every annotation of this paste (history entry ID)")
    g.add_argument("--ids", nargs="+", help="annotation IDs")

    sp = cmd("path", "print the store file for a session")
    sub.add_parser("rex-path", help="print the rex CLI this tool uses")
    return p


def _where(value: str) -> dict:
    try:
        obj = json.loads(value)
    except ValueError as e:
        raise argparse.ArgumentTypeError(f"not JSON: {e}") from e
    if not isinstance(obj, dict):
        raise argparse.ArgumentTypeError("must be a JSON object")
    return obj


def _print_json(obj) -> None:
    print(json.dumps(obj, indent=2, ensure_ascii=False))


def main(argv=None) -> int:
    args = _parser().parse_args(argv)
    store = Store(args.data_dir)
    trace.setup(store.dir, args.cmd)
    try:
        return _run(args, store)
    except (StoreError, RexError) as e:
        print(f"rex-annotate: {e}", file=sys.stderr)
        return 1
    finally:
        trace.mark("end")


def _run(args, store: Store) -> int:
    c = args.cmd
    if c == "rex-path":
        path = find_rex()
        if not path:
            print("rex-annotate: rex CLI not found; set REX_ANNOTATE_REX", file=sys.stderr)
            return 1
        print(path)
        return 0
    if c == "path":
        print(store.path(args.session))
        return 0
    if c == "annotate":
        from . import tui
        tui.run_annotate(store, Rex(), args.session, args.block, args.where, args.delay)
        return 0
    if c == "manager":
        from . import tui
        tui.run_manager(store, Rex(), args.session, args.block)
        return 0
    if c == "paste":
        res = app.paste_pending(store, Rex(), args.session, args.block, args.send)
        if not res["pasted"]:
            print("No pending annotations in this session.")
        else:
            print(f"Pasted {res['pasted']} into {res['into_name']}{' and sent' if args.send else ''}.")
        return 0
    if c == "add":
        selection = args.selection if args.selection is not None else sys.stdin.read()
        session, block = {"id": args.session}, {"id": args.block}
        if not args.no_rex:
            try:
                session, block = Rex().context(args.session, args.block)
            except RexError:
                pass
        ann = store.add(args.session, block, selection, args.comment, session=session)
        print(ann["id"])
        return 0
    if c == "list":
        return _list(args, store)
    if c == "render":
        items = markdown.pending_items(store.load(args.session))
        text = markdown.render(items)
        if args.json:
            print(json.dumps({"text": text, "ids": [a["id"] for _, a in markdown.group_by_block(items)]},
                             ensure_ascii=False))
        elif text:
            print(text)
        return 0
    if c == "move-to-history":
        where = args.where or {}
        session, block = where.get("session"), dict(where.get("block") or {}, id=args.block)
        name = names.location(session, block, args.block)
        ids = [i for i in args.ids.split(",") if i]
        entry = store.move_to_history(args.session, ids, into=args.block, sent=args.sent, into_name=name,
                                      into_block=block if args.where else None)
        trace.mark("moved to history", count=len(entry["annotations"]) if entry else 0)
        print(json.dumps({"moved": len(entry["annotations"]) if entry else 0, "into_name": name}, ensure_ascii=False))
        return 0
    if c == "edit":
        if not store.set_comment(args.session, args.id, args.comment):
            print(f"rex-annotate: no pending annotation {args.id}", file=sys.stderr)
            return 1
        return 0
    if c == "delete":
        print(store.delete(args.session, args.ids))
        return 0
    if c == "clear":
        print(store.clear(args.session, window_id=args.window, block_id=args.block))
        return 0
    if c == "restore-from-history":
        print(store.restore(args.session, ann_ids=args.ids, paste_id=args.paste))
        return 0
    raise AssertionError(c)


def _list(args, store: Store) -> int:
    docs = [store.load(args.session)] if args.session else store.load_all()
    if args.json:
        key = "history" if args.history else "pending"
        _print_json([{"session": d["session"], "blocks": d["blocks"], key: d[key]} for d in docs])
        return 0
    for d in docs:
        items = d["history"] if args.history else d["pending"]
        if not items:
            continue
        print(f"{names.session_name(d['session'])}  {d['session']['id']}")
        if args.history:
            for e in items:
                how = "pasted + Enter" if e.get("sent") else "pasted only"
                print(f"  {e['id']}  Pasted {app.when(e['pasted_at'])} → {e.get('into_name') or e['into']} ({how})")
                for a in e["annotations"]:
                    print(f"      {a['id']}  {_first(a)}")
        else:
            for a in items:
                block = d["blocks"].get(a["block"], {})
                print(f"  {a['id']}  {names.location(d['session'], block, a['block'])}  {_first(a)}")
    return 0


def _first(ann: dict) -> str:
    sel = next((ln.strip() for ln in (ann.get("selection") or "").split("\n") if ln.strip()), "")
    com = next((ln.strip() for ln in (ann.get("comment") or "").split("\n") if ln.strip()), "")
    return (f'"{sel[:60]}"' if sel else "(no selection)") + (f"  - {com[:60]}" if com else "")


if __name__ == "__main__":
    sys.exit(main())
