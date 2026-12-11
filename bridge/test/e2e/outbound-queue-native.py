import os, subprocess as sp, json, time, urllib.request, ssl, sqlite3, tempfile, signal
from pathlib import Path
from contextlib import ExitStack

assert Path(
    "/tmp/bav-hidden-e2e-disposable-space"
).is_file(), "Run only in the disposable Linux Space described in OUTBOUND-QUEUE-NATIVE.md"
P = Path(tempfile.mkdtemp(dir="/home/cua", prefix="queueqa"))
binary = os.environ["BAV"]
state = P / "state"
store = P / "data/opencode/history-v1.db"
bridge = P / "bridge"
bridge.mkdir(mode=0o700)
(state / "agentview").mkdir(parents=True, mode=0o700)
(state / "agentview/onboarding.json").write_text('{"guided_setup_seen":true}')
os.environ.update(
    AGENTVOICE_FIXTURE_ROOT=str(P),
    AGENTVOICE_TEST_NATIVE_OPENCODE="/tmp/native/package/bin/opencode",
    AGENTVIEW_OPENCODE_API="v2",
    AGENTVIEW_OPENCODE_SERVICE_FILE=str(P / "service.json"),
    XDG_STATE_HOME=str(state),
    XDG_DATA_HOME=str(P / "data"),
    XDG_CACHE_HOME=str(P / "cache"),
    XDG_CONFIG_HOME=str(P / "config-home"),
    OPENCODE_DB=str(store),
    CURL_CA_BUNDLE="/tmp/cert.pem",
)
import vm_environment as v

origin = "https://127.0.0.1:31844"
tls = ssl.create_default_context(cafile="/tmp/cert.pem")
reader = Path("/tmp/qa-reader.token").read_text()
connector = Path("/tmp/qa-connector.token").read_text()


def post(path, token, body):
    req = urllib.request.Request(
        origin + path,
        data=json.dumps(body).encode(),
        headers={
            "Authorization": "Bearer " + token,
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
        },
    )
    return json.load(urllib.request.urlopen(req, context=tls, timeout=30))


def rpc(name, args):
    out = post(
        "/mcp",
        reader,
        dict(jsonrpc="2.0", id=1, method="tools/call", params=dict(name=name, arguments=args)),
    )["result"]
    assert not out.get("isError"), out
    return json.loads(out["content"][0]["text"])


def wait(fn, label, timeout=20):
    end = time.monotonic() + timeout
    last = None
    while time.monotonic() < end:
        try:
            last = fn()
            if last:
                return last
        except (ConnectionError, urllib.error.URLError) as e:
            last = e
        time.sleep(0.2)
    raise AssertionError(str((label, last)))


args = [binary, "--opencode-bin", str(P / "opencode")]


def cli(*xs):
    return sp.check_output(args + list(xs), text=True, timeout=60).strip()


with ExitStack() as cleanup:
    proc = sp.Popen(["python3", str(Path(__file__).with_name("vm_environment.py")), "serve"])
    cleanup.callback(lambda: (proc.terminate(), proc.wait(timeout=10)))
    wait(lambda: v.api("/api/info"), "native server")
    sid = v.api(
        "/api/session",
        {
            "title": "Outbound queue QA",
            "location": {"directory": str(P / "work")},
            "model": {"providerID": "fixture", "id": "echo"},
        },
    )["data"]["id"]

    def messages():
        return v.api("/api/session/" + sid + "/message")["data"]

    def replies():
        return [m for m in messages() if m["type"] == "assistant" and m.get("content")]

    v.api(
        "/api/session/" + sid + "/prompt",
        {"text": "Initial anchor turn", "delivery": "queue", "resume": True},
    )
    wait(lambda: replies(), "native seed reply")
    (bridge / "config.json").write_text(
        json.dumps(
            dict(
                version=1,
                endpoint=origin,
                device_id="main",
                database_epoch="fixture",
                database=str(store),
                opencode_bin=str(P / "opencode"),
                keychain_service="agentview-bridge-" + 32 * "a",
                inode=store.stat().st_ino,
            )
        )
    )
    sync = lambda: cli("bridge", "--state-dir", str(bridge), "sync-once")
    deliver = lambda: cli("bridge", "--state-dir", str(bridge), "deliver-once")
    db = sqlite3.connect(store)

    def native_inputs(text):
        return db.execute(
            "SELECT count(*) FROM session_message WHERE session_id=? AND type=? AND json_extract(data,'$.text')=?",
            (sid, "user", text),
        ).fetchone()[0]

    sync()
    A, B, B2, C = "QA-A retract this draft", "QA-B original draft", "QA-B2 exact replacement", "QA-C picked up before cancel"
    a = rpc("send_session_message", dict(operation_id="qa_cancel_a", session_id=sid, text=A))
    b = rpc("send_session_message", dict(operation_id="qa_edit_b", session_id=sid, text=B))
    listed = rpc("list_outbound_messages", dict(session_id=sid))["messages"]
    assert [m["message_id"] for m in listed] == [b["message_id"], a["message_id"]], listed
    assert all(m["can_edit"] and m["can_cancel"] for m in listed)
    cancelled = rpc("cancel_message", dict(message_id=a["message_id"], confirmed=True))
    assert cancelled["outcome"] == "cancelled" and cancelled["status"] == "cancelled", cancelled
    edited = rpc(
        "edit_queued_message",
        dict(message_id=b["message_id"], expected_revision=listed[0]["revision"], text=B2, confirmed=True),
    )
    assert edited["outcome"] == "edited" and edited["message_id"] == b["message_id"], edited
    print("QUEUE retracted A and edited B before pickup", flush=True)

    assert "true" in deliver(), "the connector must pick up the edited message"
    assert rpc("message_status", dict(message_id=b["message_id"]))["status"] == "accepted"
    wait(lambda: any(m["id"] == b["message_id"] for m in messages()), "native input B")
    wait(lambda: len(replies()) >= 2, "native reply to B")
    assert "false" in deliver(), "the retracted message must never be leased"
    assert native_inputs(B2) == 1 and native_inputs(B) == 0 and native_inputs(A) == 0
    print("NATIVE exactly one input with the replacement text; none for the retracted or original text", flush=True)

    late = rpc("cancel_message", dict(message_id=b["message_id"], confirmed=True))
    assert late["outcome"] == "already_accepted" and late["status"] == "accepted", late
    assert rpc(
        "edit_queued_message",
        dict(message_id=b["message_id"], expected_revision=edited["revision"], text="too late", confirmed=True),
    )["outcome"] == "already_accepted"
    assert native_inputs(B2) == 1 and native_inputs("too late") == 0
    print("RACE accepted message refused cancel and edit, never reported cancelled", flush=True)

    c = rpc("send_session_message", dict(operation_id="qa_leased_c", session_id=sid, text=C))
    leased = post("/v1/connector/lease", connector, {})["message"]
    assert leased["message_id"] == c["message_id"], leased
    for tool, extra in (("cancel_message", {}), ("edit_queued_message", dict(text="too late", expected_revision=listed[0]["revision"]))):
        out = rpc(tool, dict(message_id=c["message_id"], confirmed=True, **extra))
        assert out["outcome"] == "delivery_started" and out["status"] == "leased", out
    assert native_inputs(C) == 0
    print("RACE leased message refused cancel and edit; waiting for the real connector to retry it", flush=True)
    wait(lambda: "true" in deliver(), "connector retry after lease expiry", 120)
    wait(lambda: any(m["id"] == c["message_id"] for m in messages()), "native input C")
    assert rpc("message_status", dict(message_id=c["message_id"]))["status"] == "accepted"
    assert native_inputs(C) == 1
    assert rpc("cancel_message", dict(message_id=c["message_id"], confirmed=True))["outcome"] == "already_accepted"
    # A message that reaches the session while a turn runs must join that turn, not wait
    # for it to end: the agent may be about to act on what the message corrects.
    D, E = "QA-SLOW first instruction", "QA-E correction sent while the turn runs"
    d = rpc("send_session_message", dict(operation_id="qa_running_d", session_id=sid, text=D))
    assert "true" in deliver(), "the connector must pick up the first instruction"
    wait(lambda: any(m["id"] == d["message_id"] for m in messages()), "native input D")
    e = rpc("send_session_message", dict(operation_id="qa_running_e", session_id=sid, text=E))
    assert not any("SLOW_DONE" in str(m.get("content")) for m in messages()), "the turn must still be running"
    assert "true" in deliver(), "the connector must pick up the correction"
    wait(lambda: any("SLOW_DONE" in str(m.get("content")) for m in replies()), "native reply to D", 60)
    ordered = sorted(messages(), key=lambda m: m["time"]["created"])
    first_done = next(i for i, m in enumerate(ordered) if m["type"] == "assistant" and "SLOW_DONE" in str(m.get("content")))
    placed = next(i for i, m in enumerate(ordered) if m["id"] == e["message_id"])
    assert placed < first_done, ("the correction waited for the running turn to end", placed, first_done)
    done = str(ordered[first_done].get("content"))
    assert E in done and D in done, done
    print("RUNNING a correction sent mid-turn joined the running turn and the agent saw it before its first reply", flush=True)
    print("PASS outbound queue: retract, edit, and race outcomes verified through the real connector and OpenCode", sid, flush=True)
