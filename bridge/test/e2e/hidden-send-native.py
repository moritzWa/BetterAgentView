import os, subprocess as sp, json, time, pathlib, urllib.request, ssl, sqlite3, tempfile, sys, select, pty, struct, fcntl, termios, pyte, codecs, signal
from pathlib import Path

assert Path(
    "/tmp/bav-hidden-e2e-disposable-space"
).is_file(), "Run only in the disposable Linux Space described in HIDDEN-SEND.md"
P = Path(tempfile.mkdtemp(dir="/home/cua", prefix="hiddenqa"))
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
    TERM="xterm-256color",
)
import vm_environment as v
from contextlib import ExitStack

origin = "https://127.0.0.1:31844"
tls = ssl.create_default_context(cafile="/tmp/cert.pem")
reader = Path("/tmp/qa-reader.token").read_text()


def rpc(name, args):
    req = urllib.request.Request(
        origin + "/mcp",
        data=json.dumps(
            dict(
                jsonrpc="2.0",
                id=1,
                method="tools/call",
                params=dict(name=name, arguments=args),
            )
        ).encode(),
        headers={
            "Authorization": "Bearer " + reader,
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
        },
    )
    out = json.load(urllib.request.urlopen(req, context=tls, timeout=30))["result"]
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
        time.sleep(0.1)
    raise AssertionError(str((label, last)))


args = [binary, "--opencode-bin", str(P / "opencode")]


def cli(*xs):
    return sp.check_output(args + list(xs), text=True, timeout=30).strip()


with ExitStack() as cleanup:
    proc = sp.Popen(
        ["python3", str(Path(__file__).with_name("vm_environment.py")), "serve"]
    )
    cleanup.callback(lambda: (proc.terminate(), proc.wait(timeout=10)))
    wait(lambda: v.api("/api/info"), "native server")
    title = "Hidden QA Target"
    create = lambda t: v.api(
        "/api/session",
        {
            "title": t,
            "location": {"directory": str(P / "work")},
            "model": {"providerID": "fixture", "id": "echo"},
        },
    )["data"]["id"]
    sid = create(title)
    control = create("QA Control Row")
    full = "opencode:host:" + sid

    def prompt(s, text):
        return v.api(
            "/api/session/" + s + "/prompt",
            {"text": text, "delivery": "queue", "resume": True},
        )

    def messages():
        return v.api("/api/session/" + sid + "/message")["data"]

    prompt(sid, "Initial anchor turn")
    wait(
        lambda: any(m["type"] == "assistant" and m.get("content") for m in messages()),
        "native seed reply",
    )
    prompt(control, "Control row initial turn")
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

    def sync():
        return cli("bridge", "--state-dir", str(bridge), "sync-once")

    def deliver():
        return cli("bridge", "--state-dir", str(bridge), "deliver-once")

    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 38, 160, 0, 0))
    dash = sp.Popen(
        args
        + [
            "--include-temp",
            "--include-external",
            "--refresh-ms",
            "400",
            "--theme",
            "light",
        ],
        stdin=slave,
        stdout=slave,
        stderr=slave,
        start_new_session=True,
    )
    os.close(slave)
    cleanup.callback(
        lambda: (
            os.killpg(dash.pid, signal.SIGTERM) if dash.poll() is None else None,
            dash.wait(timeout=5),
            os.close(master),
        )
    )
    screen = pyte.Screen(160, 38)
    stream = pyte.Stream(screen)
    dec = codecs.getincrementaldecoder("utf8")("replace")

    def rendered(visible):
        while select.select([master], [], [], 0.05)[0]:
            stream.feed(dec.decode(os.read(master, 65536)))
        lines = "\n".join(screen.display)
        return "QA Control Row" in lines and (title in lines) == visible

    def row(visible):
        try:
            wait(lambda: rendered(visible), "PTY " + str(visible), 12)
        except:
            print("\n".join(screen.display))
            raise
        print(
            "RENDER",
            visible,
            [
                line.strip()
                for line in screen.display
                if title in line or "QA Control Row" in line
            ],
            flush=True,
        )

    row(True)
    cli("sessions", "hide", full)
    row(False)
    print("SYNC", sync(), flush=True)
    brief = rpc("session_brief", {"query": title})
    print(
        "BRIEF", brief.get("found"), brief.get("session", {}).get("listing"), flush=True
    )
    assert brief["session"]["listing"] == "history_only"
    assert (
        brief["found"]
        and brief["session"]["session_id"] == sid
        and brief["send_params"]
    )
    msg = "Retry exactly once native QA"
    args2 = {**brief["send_params"], "operation_id": "hidden_retry_case", "text": msg}
    saved = rpc("send_session_message", args2)
    assert saved["enqueued"]
    assert "true" in deliver()
    delivery = rpc("message_status", {"operation_id": "hidden_retry_case"})["status"]
    print("DELIVERY", delivery, flush=True)
    assert delivery == "accepted"
    mid = saved["message_id"]
    wait(lambda: any(m["id"] == mid for m in messages()), "native input")
    row(True)
    again = rpc("send_session_message", args2)
    assert again["message_id"] == mid
    retry = deliver()
    print("RETRY", retry, flush=True)
    assert "false" in retry
    db = sqlite3.connect(store)
    count = db.execute(
        "SELECT count(*) FROM session_message WHERE session_id=? AND type=? AND json_extract(data,'$.text')=?",
        (sid, "user", msg),
    ).fetchone()[0]
    assert count == 1
    print(
        "PASS", sid, mid, "native_inputs", count, "PTY dashboard restored", flush=True
    )
