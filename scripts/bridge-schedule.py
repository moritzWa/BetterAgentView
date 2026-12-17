#!/usr/bin/env python3
"""Bridge adapter to wake-later's store, flock and holds, never a delivery scheduler."""
import datetime as dt
import fcntl
import hashlib
import importlib.util
import json
import os
import pathlib
import re
import signal
import sys


class Rejected(Exception):
    """Known validation failure before any backend mutation."""


def backend():
    path = pathlib.Path.home() / ".claude/scripts/wake-later.py"
    spec = importlib.util.spec_from_file_location("bridge_wake_later", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def session_id(value):
    if not isinstance(value, str) or not re.fullmatch(r"opencode:host:ses_[A-Za-z0-9_]+", value):
        raise Rejected("expected exact opencode:host session id")
    return value.removeprefix("opencode:host:")


def read_store(module):
    rows = json.loads(module.STORE.read_text()) if module.STORE.exists() else []
    if not isinstance(rows, list) or any(not isinstance(r, dict) for r in rows):
        raise ValueError("invalid wake-later store")
    return rows


def due_time(request, now):
    absolute, seconds = request.get("due_at"), request.get("duration_seconds")
    if (absolute is None) == (seconds is None):
        raise Rejected("provide exactly one due_at or duration_seconds")
    if absolute is not None:
        if not isinstance(absolute, str) or not re.fullmatch(
                r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})", absolute):
            raise Rejected("due_at requires RFC3339 with explicit offset")
        try:
            due = dt.datetime.fromisoformat(absolute.replace("Z", "+00:00"))
        except ValueError as error:
            raise Rejected("invalid due_at") from error
    else:
        if type(seconds) is not int or seconds <= 0:
            raise Rejected("duration_seconds must be a positive integer")
        try:
            due = now + dt.timedelta(seconds=seconds)
        except OverflowError as error:
            raise Rejected("invalid duration") from error
    if due <= now:
        raise Rejected("wake-up must be in the future")
    return due


def deferred(row):
    return row.get("deferred_at_ms", row.get("created")) is not None


def deferred_at_ms(row):
    if "deferred_at_ms" in row:
        return row["deferred_at_ms"]
    return int(dt.datetime.fromisoformat(row["created"]).timestamp() * 1000)


def snapshot(module, payload):
    # No mkdir, store writes or hold publication on runtime reads.
    if not module.STORE.exists():
        rows = []
    else:
        with open(module.STATE / "lock", "r") as lock:
            fcntl.flock(lock, fcntl.LOCK_SH | fcntl.LOCK_NB)
            rows = read_store(module)
    rows = [r for r in rows if re.fullmatch(r"ses_[A-Za-z0-9_]+", str(r.get("session", "")))]
    if payload.get("action") == "summary":
        wanted = set(payload.get("session_ids", []))
        grouped = {}
        for row in rows:
            target = "opencode:host:" + row["session"]
            if target not in wanted or row["status"] != "pending":
                continue
            group = grouped.setdefault(target, {"first": row, "defer": None})
            if dt.datetime.fromisoformat(row["due"]) < dt.datetime.fromisoformat(group["first"]["due"]):
                group["first"] = row
            timestamp = deferred_at_ms(row)
            if timestamp is not None:
                group["defer"] = max(group["defer"] or 0, timestamp)
        result = []
        for target, group in sorted(grouped.items()):
            row = group["first"]
            result.append({"reminder_id": row["id"], "session_id": target, "due_at": row["due"],
                "text": "", "status": "pending", "deferred": group["defer"] is not None,
                "deferred_at_ms": group["defer"]})
        return {"captured_at": int(module.now().timestamp() * 1000), "available": True,
                "reminders": result[:1000], "partial": len(result) > 1000}
    full = payload.get("action") == "snapshot_all"
    rows.sort(key=lambda r: (r.get("status") != "pending", r.get("due", ""), r.get("id", "")))
    result = [{"reminder_id": r["id"], "session_id": "opencode:host:" + r["session"],
               "due_at": r["due"], "text": r["text"], "status": r["status"],
               "deferred": r["status"] == "pending" and deferred(r),
               "deferred_at_ms": deferred_at_ms(r)} for r in (rows if full else rows[:1000])]
    truncated = False
    for row in result:
        encoded = row["text"].encode("utf-8")
        if len(encoded) > 10000:
            row["text"] = encoded[:10000].decode("utf-8", errors="ignore")
            row["text_truncated"] = True
            truncated = True
    return {"captured_at": int(module.now().timestamp() * 1000), "available": True,
            "reminders": result, "partial": truncated or (not full and len(rows) > 1000)}


def mutate(module, payload):
    session = session_id(payload.get("session_id"))
    operation = payload.get("operation_id")
    request = payload.get("schedule")
    repo = payload.get("repo")
    if not isinstance(operation, str) or not operation or not isinstance(request, dict):
        raise Rejected("missing schedule operation")
    kind = request.get("kind")
    identity = {key: value for key, value in payload.items() if key not in ("expires_at", "repo", "replay_only")}
    fingerprint = hashlib.sha256(json.dumps(identity, sort_keys=True, separators=(",", ":")).encode()).hexdigest()
    module.STATE.mkdir(parents=True, exist_ok=True)
    with open(module.STATE / "lock", "a+") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        rows = read_store(module)
        # Receipt and mutation share one STORE atomic replacement. wake-later
        # preserves unknown record fields, even after delivery or cancellation.
        for row in rows:
            receipt = row.get("bridge_operations", {}).get(operation)
            if receipt is not None:
                if receipt["fingerprint"] != fingerprint:
                    raise Rejected("operation id reused with different schedule")
                module.sync_holds(rows)
                return dict(receipt["result"], replayed=True)
        if payload.get("replay_only"):
            raise Rejected("no committed schedule receipt")
        if kind in ("snooze", "reminder") and (not isinstance(repo, str) or not pathlib.Path(repo).is_absolute() or not pathlib.Path(repo).is_dir()):
            raise Rejected("invalid source directory")
        if payload.get("expires_at") is not None and payload["expires_at"] <= int(module.now().timestamp() * 1000):
            raise Rejected("schedule lease expired")
        kind = request.get("kind")
        if kind not in ("snooze", "reminder", "cancel", "keep"):
            raise Rejected("unknown schedule kind")
        target = request.get("reminder_id")
        matches = [r for r in rows if r.get("session") == session and (target is None or r.get("id") == target)]
        now = module.now()
        if kind in ("snooze", "reminder"):
            due = due_time(request, now)
            text = request.get("text")
            if not isinstance(text, str) or not text.strip() or len(text) > 16000:
                raise Rejected("reminder text must contain 1..16000 characters")
            if target is not None:
                if len(matches) != 1 or matches[0]["status"] != "pending":
                    raise Rejected("pending reminder not found for session")
                row = matches[0]
            else:
                row = {"id": "wl_mcp_" + hashlib.sha256(operation.encode()).hexdigest(),
                       "session": session, "created": now.isoformat(timespec="seconds"),
                       "status": "pending", "attempts": 0, "deferred_at_ms": None}
                if any(r.get("id") == row["id"] for r in rows):
                    raise Rejected("reminder id collision")
                rows.append(row)
            row.update(repo=repo, due=due.isoformat(), text=text)
            if kind == "snooze":
                row["deferred_at_ms"] = int(now.timestamp() * 1000)
            # A reminder never clears an existing snooze.
            result = {"reminder_id": row["id"], "status": row["status"],
                      "due_at": row["due"], "deferred": deferred(row)}
        else:
            if any(request.get(k) is not None for k in ("due_at", "duration_seconds", "text")):
                raise Rejected("cancel/keep do not accept due time or text")
            if kind == "cancel":
                if not target or len(matches) != 1 or matches[0]["status"] not in ("pending", "cancelled"):
                    raise Rejected("pending reminder not found for session")
                row = matches[0]
                row["status"] = "cancelled"
                result = {"reminder_id": target, "status": "cancelled", "deferred": False}
            else:
                if target is not None:
                    raise Rejected("keep applies to all session reminders")
                matches = [r for r in matches if r["status"] == "pending"]
                if not matches:
                    raise Rejected("no pending reminder for this session")
                for row in matches:
                    row["deferred_at_ms"] = None
                row = matches[0]
                result = {"status": "kept", "deferred": False}
        row.setdefault("bridge_operations", {})[operation] = {"fingerprint": fingerprint, "result": result}
        tmp = module.STORE.with_suffix(".tmp")
        with open(tmp, "w") as output:
            json.dump(rows, output, indent=2)
            output.flush()
            os.fsync(output.fileno())
        os.replace(tmp, module.STORE)
        directory = os.open(module.STATE, os.O_RDONLY)
        try:
            os.fsync(directory)
        finally:
            os.close(directory)
        module.sync_holds(rows)
        return dict(result, replayed=False)


def main():
    def timeout(*_):
        raise TimeoutError("schedule backend timed out")
    signal.signal(signal.SIGALRM, timeout)
    signal.alarm(10)
    try:
        module = backend()
        payload = json.load(sys.stdin)
        result = snapshot(module, payload) if payload.get("action") in ("snapshot", "snapshot_all", "summary") else mutate(module, payload)
        print(json.dumps(result))
    except Exception as error:
        print(json.dumps({"error": str(error), "terminal": isinstance(error, Rejected)}))
        sys.exit(1)


if __name__ == "__main__":
    main()
