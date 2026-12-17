"""Scheduling acceptance: real Worker, connector, wake-later and disposable OpenCode.

Only the macOS Keychain read is replaced in the Linux build. All wake delivery
uses the unmodified owner's wake-later.py and opencode-message.py in a fresh HOME.
"""
import codecs, datetime as dt, fcntl, hashlib, json, os, pty, select, shutil
import signal, sqlite3, ssl, struct, subprocess as sp, tempfile, termios, time
import urllib.request
from contextlib import ExitStack
from pathlib import Path
import pyte

assert Path("/tmp/bav-hidden-e2e-disposable-space").is_file()
P = Path(tempfile.mkdtemp(dir="/home/cua", prefix="scheduleqa"))
binary = os.environ["BAV"]
state, store, bridge = P / ".local/state", P / "data/opencode/history-v1.db", P / "bridge"
bridge.mkdir(mode=0o700)
(state / "agentview").mkdir(parents=True, mode=0o700)
(state / "agentview/onboarding.json").write_text('{"guided_setup_seen":true}')
scripts = P / ".claude/scripts"
scripts.mkdir(parents=True)
for name in ("wake-later.py", "opencode-message.py"):
    shutil.copyfile("/tmp/" + name, scripts / name)
# Strip inherited config/service environment, then opt into exactly this fixture.
for name in list(os.environ):
    if name.startswith(("OPENCODE_", "XDG_", "AGENTVIEW_OPENCODE_", "AGENTVOICE_")):
        del os.environ[name]
os.environ.update(
    HOME=str(P), AGENTVOICE_FIXTURE_ROOT=str(P),
    AGENTVOICE_TEST_NATIVE_OPENCODE="/tmp/native/package/bin/opencode",
    AGENTVIEW_OPENCODE_API="v2", AGENTVIEW_OPENCODE_SERVICE_FILE=str(P / "service.json"),
    AGENTVIEW_OPENCODE_SERVER_RECORD=str(P / "message-server.json"),
    XDG_STATE_HOME=str(state), XDG_DATA_HOME=str(P / "data"),
    XDG_CACHE_HOME=str(P / "cache"), XDG_CONFIG_HOME=str(P / "config-home"),
    OPENCODE_DB=str(store), CURL_CA_BUNDLE="/tmp/cert.pem", TERM="xterm-256color",
)
import vm_environment as v

origin, tls = "https://127.0.0.1:31844", ssl.create_default_context(cafile="/tmp/cert.pem")
reader = Path("/tmp/qa-reader.token").read_text()
connector = Path("/tmp/qa-connector.token").read_text()
latencies = {}


def post(path, token, body):
    req = urllib.request.Request(origin + path, data=json.dumps(body).encode(),
        headers={"Authorization": "Bearer " + token, "Content-Type": "application/json",
                 "Accept": "application/json, text/event-stream"})
    return json.load(urllib.request.urlopen(req, context=tls, timeout=30))


def rpc(name, args=None, error=False):
    at = time.perf_counter()
    out = post("/mcp", reader, dict(jsonrpc="2.0", id=1, method="tools/call",
        params=dict(name=name, arguments=args or {})))["result"]
    latencies.setdefault(name, []).append((time.perf_counter() - at) * 1000)
    if error:
        assert out.get("isError"), out
        return out
    assert not out.get("isError"), out
    return json.loads(out["content"][0]["text"])


def wait(fn, label, timeout=30):
    end, last = time.monotonic() + timeout, None
    while time.monotonic() < end:
        try:
            last = fn()
            if last:
                return last
        except (ConnectionError, urllib.error.URLError) as error:
            last = str(error)
        time.sleep(.1)
    raise AssertionError((label, last))


args = [binary, "--opencode-bin", str(P / "opencode")]


def cli(*xs):
    return sp.check_output(args + list(xs), text=True, timeout=60).strip()


def stats(xs):
    xs = sorted(xs)
    import math
    return dict(n=len(xs), p50=xs[math.ceil(len(xs)*.5)-1],
                p95=xs[math.ceil(len(xs)*.95)-1], max=xs[-1])


with ExitStack() as cleanup:
    cleanup.callback(lambda: shutil.rmtree(P))
    proc = sp.Popen(["python3", str(Path(__file__).with_name("vm_environment.py")), "serve"])
    cleanup.callback(lambda: (proc.terminate(), proc.wait(timeout=10)))
    wait(lambda: v.api("/api/info"), "native server")
    (P / "message-server.json").write_text(json.dumps(dict(
        username="opencode", password=v.PASSWORD, api="v2", port=v.PORT)))
    create = lambda title: v.api("/api/session", dict(title=title,
        location=dict(directory=str(P / "work")), model=dict(providerID="fixture", id="echo")))["data"]["id"]
    sid, control = create("Schedule QA Target"), create("Schedule QA Control")
    full = "opencode:host:" + sid
    prompt = lambda s, text: v.api("/api/session/" + s + "/prompt",
        dict(text=text, delivery="queue", resume=True))
    messages = lambda: v.api("/api/session/" + sid + "/message")["data"]
    prompt(sid, "Initial scheduling anchor")
    prompt(control, "Control scheduling anchor")
    wait(lambda: any(m["type"] == "assistant" and m.get("content") for m in messages()), "seed reply")
    (bridge / "config.json").write_text(json.dumps(dict(version=1, endpoint=origin,
        device_id="main", database_epoch="fixture", database=str(store),
        opencode_bin=str(P / "opencode"), keychain_service="agentview-bridge-" + 32*"a",
        inode=store.stat().st_ino)))
    def sync():
        # Force a fresh capture in this disposable profile, not a cadence benchmark.
        (bridge / "runtime-checked.json").unlink(missing_ok=True)
        return cli("bridge", "--state-dir", str(bridge), "sync-once")
    deliver = lambda: cli("bridge", "--state-dir", str(bridge), "deliver-once")
    db = sqlite3.connect(store)
    cleanup.callback(db.close)
    native_inputs = lambda text: db.execute(
        "SELECT count(*) FROM session_message WHERE session_id=? AND type='user' AND json_extract(data,'$.text')=?",
        (sid, text)).fetchone()[0]

    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 38, 160, 0, 0))
    dash = sp.Popen(args + ["--include-temp", "--include-external", "--refresh-ms", "400", "--theme", "light"],
                    stdin=slave, stdout=slave, stderr=slave, start_new_session=True)
    os.close(slave)
    def stop_dash():
        if dash.poll() is None:
            os.killpg(dash.pid, signal.SIGTERM)
        dash.wait(timeout=10)
        os.close(master)
    cleanup.callback(stop_dash)
    screen, decoder = pyte.Screen(160, 38), codecs.getincrementaldecoder("utf8")("replace")
    stream = pyte.Stream(screen)
    def rendered(visible):
        while select.select([master], [], [], .05)[0]:
            stream.feed(decoder.decode(os.read(master, 65536)))
        text = "\n".join(screen.display)
        return "Schedule QA Control" in text and ("Schedule QA Target" in text) == visible
    def row(visible):
        try:
            wait(lambda: rendered(visible), "PTY visible=" + str(visible), 20)
        except Exception:
            print("\n".join(screen.display), flush=True)
            raise
        print("RENDER", visible, [x.strip() for x in screen.display if "Schedule QA" in x], flush=True)
    row(True)
    sync()
    def reminders(history=True):
        rows, cursor = [], None
        while True:
            params = dict(session_id=full, include_history=history, limit=30)
            if cursor:
                params["cursor"] = cursor
            out = rpc("list_session_reminders", params)
            assert out["snapshot"] and out["snapshot"]["available"], out
            rows.extend(out["snapshot"]["reminders"])
            cursor = out.get("next_cursor")
            if not cursor:
                return rows
    assert rpc("session_brief", dict(query="Schedule QA Target"))["session"]["id"] == full
    assert reminders() == []

    def change(tool, operation, **extra):
        request = dict(operation_id=operation, session_id=full, **extra)
        queued = rpc(tool, request)
        assert queued["status"] == "queued", queued
        assert "true" in deliver(), "connector must lease the schedule operation"
        status = rpc("schedule_operation_status", dict(operation_id=operation))
        assert status["status"] == "applied", status
        replay = rpc(tool, request)
        assert replay["status"] == "applied", replay
        assert "false" in deliver(), "same operation replay must not get a second lease"
        sync()
        return status

    # Read-only admission guard: never accept title/raw ID/timezone-less timestamps.
    rpc("snooze_session", dict(operation_id="schedule_bad_id", session_id=sid,
        duration_seconds=60, text="bad"), error=True)
    rpc("set_session_reminder", dict(operation_id="schedule_bad_time", session_id=full,
        due_at="2099-12-01T10:00:00", text="bad"), error=True)
    before = db.execute("SELECT count(*) FROM session_message WHERE session_id=?", (sid,)).fetchone()[0]
    change("set_session_reminder", "schedule_create_visible", duration_seconds=3600, text="Cancel me")
    first = reminders()[0]
    assert not first["deferred"]
    row(True)
    changed_due = (dt.datetime.now(dt.timezone(dt.timedelta(hours=1))) + dt.timedelta(hours=2)).isoformat()
    change("set_session_reminder", "schedule_update_visible", reminder_id=first["reminder_id"],
           due_at=changed_due, text="Updated cancellation marker")
    rows = reminders()
    assert len(rows) == 1 and rows[0]["reminder_id"] == first["reminder_id"] and rows[0]["text"] == "Updated cancellation marker"
    assert dt.datetime.fromisoformat(rows[0]["due_at"]) == dt.datetime.fromisoformat(changed_due)
    change("cancel_session_reminder", "schedule_cancel_visible", reminder_id=first["reminder_id"])
    assert reminders()[0]["status"] == "cancelled" and reminders(False) == []
    assert db.execute("SELECT count(*) FROM session_message WHERE session_id=?", (sid,)).fetchone()[0] == before
    print("PASS create/update/cancel/list; exact operation replay; source history unchanged", flush=True)

    # Snooze affects review, not running native model/tool work.
    prompt(sid, "QA-SLOW scheduling does not cancel native work")
    change("snooze_session", "schedule_snooze_running", duration_seconds=3600, text="Long native snooze")
    snooze = next(r for r in reminders() if r["status"] == "pending")
    assert snooze["deferred"]
    row(False)
    assert rpc("session_brief", dict(query="Schedule QA Target"))["session"]["id"] == full
    review = rpc("list_visible_sessions")
    assert full not in [s["id"] for d in review["directories"] for s in d["sessions"]], review
    wait(lambda: any("SLOW_DONE" in json.dumps(m.get("content")) for m in messages()), "native job completed while snoozed")
    sync()
    review = rpc("list_visible_sessions")
    assert full not in [s["id"] for d in review["directories"] for s in d["sessions"]], review
    print("PASS native slow tool/model turn finishes while snoozed; default review excludes target", flush=True)
    change("unsnooze_session", "schedule_keep_running")
    assert not next(r for r in reminders() if r["status"] == "pending")["deferred"]
    row(True)
    change("cancel_session_reminder", "schedule_cancel_running", reminder_id=snooze["reminder_id"])

    marker = "SCHEDULE_NATIVE_WAKE_EXACTLY_ONCE_741b"
    change("snooze_session", "schedule_due_marker", duration_seconds=8, text=marker)
    due = next(r for r in reminders() if r["status"] == "pending")
    row(False)
    wait(lambda: dt.datetime.now(dt.timezone.utc) >= dt.datetime.fromisoformat(due["due_at"]), "wall clock due", 20)
    # Run the actual backend twice, with its normal locking/delivery path.
    for _ in range(2):
        result = sp.run(["python3", str(scripts / "wake-later.py"), "run"], capture_output=True, text=True, timeout=70)
        assert result.returncode == 0, (result.stdout, result.stderr)
        print("WAKE", result.stdout.strip(), flush=True)
    wait(lambda: native_inputs(marker) == 1, "actual native wake")
    sync()
    delivered = next(r for r in reminders() if r["reminder_id"] == due["reminder_id"])
    assert delivered["status"] == "delivered" and not delivered["deferred"], delivered
    row(True)
    assert native_inputs(marker) == 1
    assert not any(r["status"] == "pending" for r in reminders())
    assert db.execute("SELECT count(*) FROM session_message WHERE session_id=?", (sid,)).fetchone()[0] >= before
    print("PASS actual helper delivered exactly one native user marker across two backend runs; holds cleared and row restored", flush=True)
    # No connector pickup between create and cancellation: use the reserved cloud ID.
    offline_text = "OFFLINE_CANCEL_MUST_NOT_WAKE"
    offline = rpc("set_session_reminder", dict(operation_id="schedule_offline_create",
        session_id=full, duration_seconds=3600, text=offline_text))
    assert offline["status"] == "queued" and offline["reminder_id"].startswith("wl_mcp_"), offline
    cancelled = rpc("cancel_session_reminder", dict(operation_id="schedule_offline_cancel",
        session_id=full, reminder_id=offline["reminder_id"]))
    assert cancelled["status"] == "queued", cancelled
    assert "true" in deliver()
    assert "true" in deliver()
    assert "false" in deliver()
    for operation in ("schedule_offline_create", "schedule_offline_cancel"):
        assert rpc("schedule_operation_status", dict(operation_id=operation))["status"] == "applied"
    sync()
    assert next(r for r in reminders() if r["reminder_id"] == offline["reminder_id"])["status"] == "cancelled"
    assert native_inputs(offline_text) == 0
    print("PASS offline queued create/cancel uses reserved exact reminder ID and native FIFO", flush=True)

    # Synthetic volume only: real native publication must not cap full history at the 1000-row runtime summary.
    reminder_store = P / ".local/state/wake-later/reminders.json"
    original = json.loads(reminder_store.read_text())
    bulk = [dict(original[0], id="wl_bulk_" + str(i), text="Synthetic pagination row " + str(i),
                 status="cancelled", bridge_operations={}) for i in range(1105)]
    reminder_store.write_text(json.dumps(original + bulk))
    sync()
    paginated = reminders()
    assert len(paginated) == len(original) + 1105, len(paginated)
    assert len({r["reminder_id"] for r in paginated}) == len(paginated)
    assert any(r["reminder_id"] == "wl_bulk_1104" for r in paginated)
    print("PASS full native paged transport", len(paginated), "history rows, no runtime-summary cap or duplicates", flush=True)
    print(json.dumps(dict(result="PASS", native_wake_inputs=native_inputs(marker),
        latency_ms={k: stats(v) for k, v in latencies.items()},
        binary_sha256=hashlib.sha256(Path(binary).read_bytes()).hexdigest(),
        wake_later_sha256=hashlib.sha256((scripts / "wake-later.py").read_bytes()).hexdigest(),
        limitations="Loopback Worker HTTPS and PostgreSQL; DO storage process-local; Linux Keychain read alone substituted; deterministic model; no deployed Worker or macOS Keychain."), indent=2), flush=True)