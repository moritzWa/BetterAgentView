#!/usr/bin/env python3
"""Isolated native-adapter regression suite. Never reads/writes the real backend."""
import concurrent.futures
import datetime as dt
import fcntl
import json
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest

ADAPTER = pathlib.Path(__file__).with_name("bridge-schedule.py")
FAKE = """
import datetime
import json
import pathlib
STATE = pathlib.Path.home() / ".local/state/wake-later"
STORE = STATE / "reminders.json"
def now():
    return datetime.datetime.now(datetime.timezone.utc)
def sync_holds(rows):
    if (STATE / "fail-sync").exists():
        (STATE / "fail-sync").unlink()
        raise RuntimeError("fixture failure after store commit")
    # Require real wake-later record schema, and materialize independent holds.
    for r in rows:
        assert all(k in r for k in ("id","session","repo","due","text","status","created","attempts"))
        datetime.datetime.fromisoformat(r["due"])
        target = STATE / (r["id"] + ".hold")
        if r["status"] == "pending":
            target.write_text(json.dumps({"deferred_at_ms": r.get("deferred_at_ms"), "due":r["due"]}))
        else:
            target.unlink(missing_ok=True)
"""

class ScheduleTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.home = pathlib.Path(self.temp.name)
        helper = self.home / ".claude/scripts/wake-later.py"
        helper.parent.mkdir(parents=True)
        helper.write_text(FAKE)
        self.env = dict(os.environ, HOME=str(self.home), XDG_STATE_HOME=str(self.home / ".local/state"))
        self.session = "opencode:host:ses_fixture"
        self.due = (dt.datetime.now(dt.timezone.utc) + dt.timedelta(hours=2)).replace(second=37, microsecond=0).isoformat()
        self.counter = 0

    def payload(self, kind="snooze", operation=None, **options):
        self.counter += 1
        schedule = {"kind":kind}
        if kind in ("snooze","reminder"):
            schedule.update(due_at=self.due, text="Check the isolated fixture.")
        schedule.update(options)
        return {"session_id":self.session, "repo":str(self.home), "operation_id":operation or str(self.counter), "schedule":schedule}

    def call(self, payload, success=True):
        p = subprocess.run([sys.executable, "-I", "-B", str(ADAPTER)], input=json.dumps(payload),
                           text=True, capture_output=True, env=self.env, timeout=15)
        self.assertEqual(p.returncode == 0, success, p.stdout + p.stderr)
        return json.loads(p.stdout)

    def rows(self):
        return json.loads((self.home / ".local/state/wake-later/reminders.json").read_text())

    def test_seconds_replay_later_update_and_cancel(self):
        create = self.payload(operation="create")
        result = self.call(create)
        self.assertEqual(dt.datetime.fromisoformat(result["due_at"]), dt.datetime.fromisoformat(self.due))
        self.assertTrue(result["deferred"])
        self.call(self.payload("reminder", reminder_id=result["reminder_id"], text="new text"))
        self.assertTrue(self.rows()[0]["deferred_at_ms"])
        self.call(create)
        self.assertEqual(self.rows()[0]["text"], "new text")
        cancel = self.payload("cancel", reminder_id=result["reminder_id"])
        self.call(cancel)
        self.call(create)
        self.assertEqual(self.rows()[0]["status"], "cancelled")
        self.assertFalse(list((self.home / ".local/state/wake-later").glob("*.hold")))

    def test_reminder_does_not_clear_prior_snooze_and_keep_replay(self):
        self.call(self.payload())
        self.call(self.payload("reminder"))
        self.assertIsNotNone(self.rows()[0]["deferred_at_ms"])
        self.assertIsNone(self.rows()[1]["deferred_at_ms"])
        keep = self.payload("keep")
        self.call(keep)
        self.assertTrue(all(r["deferred_at_ms"] is None for r in self.rows()))
        self.call(self.payload())
        self.call(keep)
        self.assertIsNotNone(self.rows()[-1]["deferred_at_ms"])
        self.assertTrue(all(r["status"] == "pending" for r in self.rows()))

    def test_wrong_session_rejects_update_cancel(self):
        result = self.call(self.payload())
        self.session = "opencode:host:ses_other"
        for kind in ("reminder","cancel"):
            self.call(self.payload(kind, reminder_id=result["reminder_id"]), success=False)
        self.assertEqual(self.rows()[0]["status"], "pending")

    def test_validation_and_operation_collision(self):
        original = self.payload(operation="same")
        self.call(original)
        self.call(self.payload(operation="same", text="different"), success=False)
        for due in ("2099-01-01T01:02:03", "2099-01-01", "2099-01-01 01:02:03+00:00", "2000-01-01T00:00:00Z"):
            self.call(self.payload(due_at=due), success=False)
        for seconds in (0, -1, True, 1.5):
            self.call(self.payload(due_at=None, duration_seconds=seconds), success=False)
        for target in ("ses_fixture","claude:host:ses_fixture","opencode:remote:ses_fixture","opencode:host:ses_a/b"):
            p = self.payload()
            p["session_id"] = target
            self.call(p, success=False)
        self.assertEqual(len(self.rows()), 1)

    def test_duration_and_snapshot_readonly_provider_filter_cap(self):
        result = self.call(self.payload(due_at=None, duration_seconds=90))
        seconds = (dt.datetime.fromisoformat(result["due_at"]) - dt.datetime.now(dt.timezone.utc)).total_seconds()
        self.assertTrue(85 < seconds <= 90)
        store = self.home / ".local/state/wake-later/reminders.json"
        rows = self.rows()
        foreign = dict(rows[0], session="claude_fixture")
        rows += [foreign] + [dict(rows[0], id="fixture_" + str(i)) for i in range(1001)]
        store.write_text(json.dumps(rows))
        before = store.read_bytes()
        result = self.call({"action":"snapshot"})
        self.assertEqual(len(result["reminders"]), 1000)
        self.assertTrue(result["partial"])
        self.assertTrue(all(r["session_id"].startswith("opencode:host:ses_") for r in result["reminders"]))
        self.assertEqual(before, store.read_bytes())

    def test_legacy_defer_timestamp_and_expired_lease_replay(self):
        create = self.payload(operation="before_expiry")
        self.call(create)
        expired = dict(create, expires_at=1)
        self.assertTrue(self.call(expired)["replayed"])
        expired["operation_id"] = "new_expired"
        self.call(expired, success=False)
        rows = self.rows()
        rows[0].pop("deferred_at_ms")
        store = self.home / ".local/state/wake-later/reminders.json"
        store.write_text(json.dumps(rows))
        reminder = self.call({"action":"snapshot"})["reminders"][0]
        self.assertTrue(reminder["deferred"])
        self.assertEqual(reminder["deferred_at_ms"], int(dt.datetime.fromisoformat(rows[0]["created"]).timestamp() * 1000))

    def test_same_lock_serializes_concurrent_mutations(self):
        payloads = [self.payload(operation="concurrent_" + str(i)) for i in range(12)]
        with concurrent.futures.ThreadPoolExecutor(max_workers=6) as executor:
            list(executor.map(self.call, payloads))
        self.assertEqual(len(self.rows()), 12)
        # Native CLI-created records survive adapter edits and remain listed.
        rows = self.rows()
        rows.append(dict(rows[0], id="wl_native", bridge_operations={}))
        store = self.home / ".local/state/wake-later/reminders.json"
        store.write_text(json.dumps(rows))
        self.call(self.payload("keep"))
        self.assertIn("wl_native", {r["reminder_id"] for r in self.call({"action":"snapshot"})["reminders"]})

    def test_snapshot_rejects_held_lock_without_waiting_for_release(self):
        self.call(self.payload())
        state = self.home / ".local/state/wake-later"
        before = (state / "reminders.json").read_bytes()
        with open(state / "lock", "a+") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            result = self.call({"action":"snapshot"}, success=False)
            # Completion occurs while this process still owns LOCK_EX.
            # Distinguish LOCK_NB rejection from the alarm fallback, no wall assertion.
            self.assertIn("Resource temporarily unavailable", result["error"])
            self.assertEqual(before, (state / "reminders.json").read_bytes())

    def test_pending_rows_precede_history_before_snapshot_cap(self):
        self.call(self.payload())
        active = self.rows()[0]
        rows = [dict(active, id="old_" + str(i), status="delivered") for i in range(1001)]
        rows.append(dict(active, id="pending_at_end"))
        store = self.home / ".local/state/wake-later/reminders.json"
        store.write_text(json.dumps(rows))
        result = self.call({"action":"snapshot"})
        self.assertTrue(result["partial"])
        self.assertEqual(len(result["reminders"]), 1000)
        self.assertEqual(result["reminders"][0]["reminder_id"], "pending_at_end")

    def test_mutation_wait_is_bounded_while_store_lock_stays_held(self):
        self.call(self.payload())
        state = self.home / ".local/state/wake-later"
        before = (state / "reminders.json").read_bytes()
        # Shorten only the test alarm. The production handler interrupts LOCK_EX.
        code = ("import signal; alarm=signal.alarm; signal.alarm=lambda _:alarm(1);"
                + "exec(compile(open(" + repr(str(ADAPTER)) + ").read(),'adapter','exec'))")
        with open(state / "lock", "a+") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            child = subprocess.run([sys.executable, "-I", "-B", "-c", code],
                input=json.dumps(self.payload()), text=True, capture_output=True,
                env=self.env, timeout=15)
            self.assertNotEqual(child.returncode, 0)
            self.assertIn("timed out", json.loads(child.stdout)["error"])
            self.assertFalse(json.loads(child.stdout)["terminal"])
            self.assertEqual(before, (state / "reminders.json").read_bytes())

    def test_failure_after_commit_replays_receipt_without_duplicate(self):
        state = self.home / ".local/state/wake-later"
        state.mkdir(parents=True)
        (state / "fail-sync").write_text("once")
        payload = self.payload()
        failed = self.call(payload, success=False)
        self.assertFalse(failed["terminal"])
        self.assertEqual(len(self.rows()), 1)
        result = self.call(payload)
        self.assertTrue(result["replayed"])
        self.assertEqual(len(self.rows()), 1)
        self.assertTrue(list(state.glob("*.hold")))

    def test_cancel_keep_do_not_require_directory_still_present(self):
        result = self.call(self.payload())
        keep = dict(self.payload("keep"), repo="/missing-bridge-fixture-directory")
        self.call(keep)
        cancel = dict(self.payload("cancel", reminder_id=result["reminder_id"]), repo="")
        self.call(cancel)
        self.assertEqual(self.rows()[0]["status"], "cancelled")

    def test_full_snapshot_uncapped_utf8_budget_and_owner_summary(self):
        self.call(self.payload())
        base = self.rows()[0]
        rows = [dict(base, id="other_" + str(i), session="ses_unrelated_" + str(i)) for i in range(1100)]
        rows += [dict(base, id="ordinary", deferred_at_ms=None, text="😀" * 4000),
                 dict(base, id="later_snooze", due="2099-01-01T01:00:00+00:00", deferred_at_ms=123456789)]
        store = self.home / ".local/state/wake-later/reminders.json"
        store.write_text(json.dumps(rows))
        full = self.call({"action":"snapshot_all"})
        self.assertEqual(len(full["reminders"]), 1102)
        self.assertTrue(full["partial"])
        ordinary = next(r for r in full["reminders"] if r["reminder_id"] == "ordinary")
        self.assertLessEqual(len(ordinary["text"].encode("utf-8")), 10000)
        self.assertTrue(ordinary["text_truncated"])
        summary = self.call({"action":"summary", "session_ids":[self.session]})
        self.assertEqual(len(summary["reminders"]), 1)
        row = summary["reminders"][0]
        self.assertEqual(row["reminder_id"], "ordinary")
        self.assertEqual(row["deferred_at_ms"], 123456789)
        self.assertTrue(row["deferred"])
        self.assertEqual(row["text"], "")
        self.assertFalse(summary["partial"])

    def test_committed_receipt_replays_after_archive_or_checkout_removal(self):
        repo = self.home / "checkout"
        repo.mkdir()
        create = self.payload(operation="before-removal")
        create["repo"] = str(repo)
        first = self.call(create)
        repo.rmdir()
        replay = self.call(dict(create, repo="", replay_only=True))
        self.assertTrue(replay["replayed"])
        self.assertEqual(replay["reminder_id"], first["reminder_id"])
        self.assertEqual(len(self.rows()), 1)
        rejected = self.call(dict(create, operation_id="never-saved", repo="", replay_only=True), success=False)
        self.assertTrue(rejected["terminal"])
        self.assertEqual(len(self.rows()), 1)

if __name__ == "__main__":
    unittest.main()
