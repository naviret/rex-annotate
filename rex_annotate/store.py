"""Per-session annotation store: one JSON file per Rex session.

Every write happens under an exclusive lock on <name>.lock and lands with a
temp file plus rename, so readers never see a half-written file.
"""
from __future__ import annotations

import contextlib
import copy
import datetime as _dt
import fcntl
import json
import os
import re
import tempfile
from typing import Iterator

from . import trace

VERSION = 1
_UNSAFE = re.compile(r"[^A-Za-z0-9._-]")


def default_data_dir(env=None) -> str:
    env = os.environ if env is None else env
    if env.get("REX_ANNOTATE_DIR"):
        return env["REX_ANNOTATE_DIR"]
    base = env.get("XDG_DATA_HOME") or os.path.join(env.get("HOME") or os.path.expanduser("~"), ".local", "share")
    return os.path.join(base, "rex-annotate")


def utc_iso(t: _dt.datetime) -> str:
    """`t` in UTC to the second, e.g. 2026-12-23T05:43:42Z, the form every timestamp is stored in."""
    return t.astimezone(_dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def now_iso() -> str:
    return utc_iso(_dt.datetime.now(_dt.timezone.utc))


def from_iso(text: str) -> _dt.datetime:
    """datetime.fromisoformat that also takes a trailing Z, which Python before 3.11 rejects."""
    if text[-1:] in ("Z", "z"):
        text = text[:-1] + "+00:00"
    return _dt.datetime.fromisoformat(text)


def time_key(text) -> tuple:
    """Sort key for a stored timestamp: by moment, so local times with an offset (older files)
    and UTC ones order together. Text without an offset or that isn't a time sorts first."""
    try:
        t = from_iso(text)
    except (TypeError, ValueError):
        return (0, 0.0)
    return (1, t.timestamp()) if t.tzinfo else (0, 0.0)


def file_stem(session_id: str) -> str:
    return _UNSAFE.sub("_", session_id)


def empty_doc(session_id: str) -> dict:
    return {
        "version": VERSION,
        "session": {"id": session_id, "label": ""},
        "blocks": {},
        "pending": [],
        "history": [],
        "next_id": 1,
    }


class StoreError(Exception):
    pass


class Store:
    def __init__(self, data_dir: str | None = None):
        self.dir = os.path.expanduser(data_dir) if data_dir else default_data_dir()

    # Files and locking

    def path(self, session_id: str) -> str:
        return os.path.join(self.dir, file_stem(session_id) + ".json")

    @contextlib.contextmanager
    def _lock(self, session_id: str) -> Iterator[None]:
        os.makedirs(self.dir, mode=0o700, exist_ok=True)
        fd = os.open(os.path.join(self.dir, file_stem(session_id) + ".lock"), os.O_RDWR | os.O_CREAT, 0o600)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX)
            yield
        finally:
            fcntl.flock(fd, fcntl.LOCK_UN)
            os.close(fd)

    def _read(self, session_id: str) -> dict:
        try:
            with open(self.path(session_id), encoding="utf-8") as f:
                doc = json.load(f)
        except FileNotFoundError:
            return empty_doc(session_id)
        except ValueError as e:
            raise StoreError(f"{self.path(session_id)} is not valid JSON: {e}") from e
        if doc.get("version") != VERSION:
            raise StoreError(f"{self.path(session_id)} has version {doc.get('version')!r}, expected {VERSION}")
        for key, val in empty_doc(session_id).items():
            doc.setdefault(key, val)
        return doc

    def _write(self, session_id: str, doc: dict) -> None:
        fd, tmp = tempfile.mkstemp(prefix=".tmp-", suffix=".json", dir=self.dir)
        try:
            with os.fdopen(fd, "w", encoding="utf-8") as f:
                json.dump(doc, f, indent=2, ensure_ascii=False)
                f.write("\n")
                f.flush()
                os.fsync(f.fileno())
            os.replace(tmp, self.path(session_id))
        except BaseException:
            with contextlib.suppress(FileNotFoundError):
                os.unlink(tmp)
            raise

    @contextlib.contextmanager
    def transaction(self, session_id: str) -> Iterator[dict]:
        """Yield the session's document; write it back if the block succeeds."""
        with trace.span("store"), self._lock(session_id):
            doc = self._read(session_id)
            before = copy.deepcopy(doc)
            yield doc
            if doc != before:
                self._write(session_id, doc)

    def load(self, session_id: str) -> dict:
        with self._lock(session_id):
            return self._read(session_id)

    def session_ids(self) -> list[str]:
        """Session IDs that have a store file, from the files' contents."""
        ids = []
        try:
            names = sorted(os.listdir(self.dir))
        except FileNotFoundError:
            return ids
        for name in names:
            if not name.endswith(".json") or name.startswith("."):
                continue
            try:
                with open(os.path.join(self.dir, name), encoding="utf-8") as f:
                    sid = json.load(f).get("session", {}).get("id")
            except (OSError, ValueError):
                continue
            if sid:
                ids.append(sid)
        return ids

    def load_all(self) -> list[dict]:
        docs = []
        for sid in self.session_ids():
            with contextlib.suppress(StoreError):
                docs.append(self.load(sid))
        return docs

    # Operations

    @staticmethod
    def _remember(doc: dict, session: dict | None, block: dict | None) -> None:
        if session and session.get("label"):
            doc["session"]["label"] = session["label"]
        if block and block.get("id"):
            rec = doc["blocks"].setdefault(block["id"], {})
            rec.update({k: v for k, v in block.items() if v not in (None, "")})
            rec["seen_at"] = now_iso()

    @staticmethod
    def _new_id(doc: dict, prefix: str) -> str:
        n = int(doc.get("next_id") or 1)
        doc["next_id"] = n + 1
        return f"{prefix}{n}"

    def remember(self, session_id: str, session: dict | None = None, block: dict | None = None) -> None:
        with self.transaction(session_id) as doc:
            self._remember(doc, session, block)

    def add(self, session_id: str, block: dict, selection: str, comment: str, session: dict | None = None) -> dict:
        if not block.get("id"):
            raise StoreError("block id is required")
        with self.transaction(session_id) as doc:
            self._remember(doc, session, block)
            ann = {
                "id": self._new_id(doc, "a"),
                "block": block["id"],
                "captured_at": now_iso(),
                "selection": selection,
                "comment": comment,
            }
            doc["pending"].append(ann)
            return dict(ann)

    def set_comment(self, session_id: str, ann_id: str, comment: str) -> bool:
        with self.transaction(session_id) as doc:
            for ann in doc["pending"]:
                if ann["id"] == ann_id:
                    ann["comment"] = comment
                    ann["edited_at"] = now_iso()
                    return True
        return False

    def delete(self, session_id: str, ann_ids) -> int:
        """Delete annotations by id from pending and from history."""
        ids = set(ann_ids)
        with self.transaction(session_id) as doc:
            n = len(doc["pending"])
            doc["pending"] = [a for a in doc["pending"] if a["id"] not in ids]
            removed = n - len(doc["pending"])
            for entry in doc["history"]:
                n = len(entry["annotations"])
                entry["annotations"] = [a for a in entry["annotations"] if a["id"] not in ids]
                removed += n - len(entry["annotations"])
            doc["history"] = [e for e in doc["history"] if e["annotations"]]
            return removed

    def clear(self, session_id: str, window_id: str | None = None, block_id: str | None = None) -> int:
        """Drop pending annotations in the session, or only in one window or block."""
        with self.transaction(session_id) as doc:
            keep = []
            for ann in doc["pending"]:
                rec = doc["blocks"].get(ann["block"], {})
                in_scope = (block_id is None or ann["block"] == block_id) and (
                    window_id is None or (rec.get("window") or {}).get("id") == window_id
                )
                if not in_scope:
                    keep.append(ann)
            removed = len(doc["pending"]) - len(keep)
            doc["pending"] = keep
            return removed

    def move_to_history(
        self, session_id: str, ann_ids, into: str, sent: bool, into_name: str = "", into_block: dict | None = None
    ) -> dict | None:
        """Move pending annotations into one history entry for a paste."""
        ids = list(ann_ids)
        with self.transaction(session_id) as doc:
            self._remember(doc, None, into_block)
            by_id = {a["id"]: a for a in doc["pending"]}
            moved = [by_id[i] for i in ids if i in by_id]
            if not moved:
                return None
            moved_ids = {a["id"] for a in moved}
            doc["pending"] = [a for a in doc["pending"] if a["id"] not in moved_ids]
            entry = {
                "id": self._new_id(doc, "p"),
                "pasted_at": now_iso(),
                "into": into,
                "into_name": into_name,
                "sent": bool(sent),
                "annotations": moved,
            }
            doc["history"].append(entry)
            return copy.deepcopy(entry)

    def restore(self, session_id: str, ann_ids=None, paste_id: str | None = None) -> int:
        """Move annotations from history back to pending, by id or by whole paste."""
        ids = set(ann_ids or ())
        with self.transaction(session_id) as doc:
            back = []
            for entry in doc["history"]:
                if paste_id is not None and entry["id"] == paste_id:
                    back.extend(entry["annotations"])
                    entry["annotations"] = []
                elif ids:
                    back.extend(a for a in entry["annotations"] if a["id"] in ids)
                    entry["annotations"] = [a for a in entry["annotations"] if a["id"] not in ids]
            doc["history"] = [e for e in doc["history"] if e["annotations"]]
            doc["pending"].extend(back)
            doc["pending"].sort(key=lambda a: time_key(a.get("captured_at", "")))
            return len(back)
