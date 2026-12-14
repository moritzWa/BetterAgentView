#!/usr/bin/env python3
"""Real managed-service restart tests. Only local fake model/HTTP endpoints.

Run in an isolated Linux Space, never against a user's service/profile.
All inherited OpenCode/XDG settings are removed, and every profile owns its DB.
"""
import argparse
import base64
import json
import os
import pathlib
import shlex
import signal
import socket
import sqlite3
import statistics
import subprocess
import threading
import time
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def until(fn, timeout=60):
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        try:
            value = fn()
            if value:
                return value
        except Exception as error:
            last = error
        time.sleep(0.1)
    raise AssertionError(f"condition timed out: {last}")


class Provider(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    calls = []
    holds = []
    scripts = {}
    release = threading.Event()

    def log_message(self, *args):
        pass

    def do_GET(self):
        Provider.holds.append(f"{self.command} {self.path}")
        Provider.release.wait(180)
        data = b"read-only fixture result"
        try:
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_POST(self):
        if self.path.startswith("/hold/"):
            # Inert local write-shaped fixture. Count receipt but change no
            # external state, send nothing, and wait until the test releases.
            self.rfile.read(int(self.headers.get("Content-Length", 0)))
            self.do_GET()
            return
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        Provider.calls.append(body)
        messages = body.get("messages", [])
        all_text = json.dumps(messages)
        case = next((key for key in Provider.scripts if f"CASE_{key}" in all_text), None)
        called = any(item.get("tool_calls") for item in messages)
        available = {tool["function"]["name"] for tool in body.get("tools", [])}
        tool = Provider.scripts.get(case)
        tools_to_call = tool if isinstance(tool, list) else [tool]
        delta = {"role": "assistant", "content": "Fixture observed results without repeating actions."}
        finish = "stop"
        if tool and not called and all(item[0] in available for item in tools_to_call):
            delta = {"role": "assistant", "tool_calls": [{"index": index,
                "id": f"call_{case}_{index}", "type": "function",
                "function": {"name": item[0], "arguments": json.dumps(item[1])}}
                for index, item in enumerate(tools_to_call)]}
            finish = "tool_calls"
        chunk = {"id": "fixture", "object": "chat.completion.chunk",
            "created": int(time.time()), "model": "fixture",
            "choices": [{"index": 0, "delta": delta, "finish_reason": None}]}
        final = {**chunk, "choices": [{"index": 0, "delta": {}, "finish_reason": finish}]}
        data = (f"data: {json.dumps(chunk)}\n\ndata: {json.dumps(final)}\n\ndata: [DONE]\n\n").encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


class Profile:
    instances = []

    def __init__(self, root, binary, bav, provider_port, codemode):
        self.root, self.binary, self.bav = root, binary, bav
        root.mkdir(parents=True, exist_ok=False)
        self.work = root / "work"
        self.work.mkdir()
        # Match the normal dashboard's private common registry root in both
        # before/after runs, including the legacy direct-restart baseline.
        (root / "state/agentview").mkdir(mode=0o700, parents=True)
        self.port = free_port()
        self.registration = root / "service.json"
        self.env = {key: os.environ[key] for key in ("PATH", "LANG", "LC_ALL", "TERM", "TMPDIR")
            if key in os.environ}
        self.env.update({"HOME": str(root), "OPENCODE_DB": str(root / "history.db"),
            "OPENCODE_SERVICE_FILE": str(self.registration),
            "OPENCODE_CONFIG_DIR": str(root / "config"),
            "OPENCODE_DISABLE_FILEWATCHER": "true", "OPENCODE_DISABLE_MODELS_FETCH": "true",
            "OPENCODE_FLAGS": "full_codemode" if codemode else "-full_codemode",
            "AGENTVIEW_OPENCODE_API": "v2",
            "AGENTVIEW_OPENCODE_SERVICE_FILE": str(self.registration),
            **{f"XDG_{key}_HOME": str(root / key.lower()) for key in ("CONFIG", "DATA", "STATE", "CACHE")}})
        config = {"model": "fixture/fixture", "small_model": "fixture/fixture",
            "permissions": [{"action": "*", "resource": "*", "effect": "allow"}],
            "providers": {"fixture": {"package": "@opencode/ai/providers/openai/chat",
                "settings": {"baseURL": f"http://127.0.0.1:{provider_port}/v1", "apiKey": "fixture"},
                "models": {"fixture": {"capabilities": {"tools": True},
                    "limit": {"context": 200000, "output": 4096}}}}}}
        self.env["OPENCODE_CONFIG_CONTENT"] = json.dumps(config)
        # Both test binaries use the same managed-service configuration.
        config_dir = root / "config"
        config_dir.mkdir()
        for name in ("service.json", "service-local.json"):
            (config_dir / name).write_text(json.dumps({"hostname": "127.0.0.1", "port": self.port, "password": "fixture-secret"}))
        Profile.instances.append(self)
        self.run([binary, "service", "start"])
        until(lambda: self.registration.exists())
        self.info = json.loads(self.registration.read_text())
        self.base = self.info["url"].rstrip("/")
        self.auth = "Basic " + base64.b64encode(f"opencode:{self.info['password']}".encode()).decode()

    def run(self, command):
        result = subprocess.run(command, env=self.env, cwd=self.work, text=True, capture_output=True, timeout=120)
        if result.returncode:
            raise AssertionError(f"{command}: {result.returncode}\n{result.stdout}\n{result.stderr}")
        return result.stdout

    def api(self, route, body=None, method=None):
        request = urllib.request.Request(self.base + route, method=method or ("POST" if body is not None else "GET"),
            data=None if body is None else json.dumps(body).encode(),
            headers={"Authorization": self.auth, "Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=30) as response:
            raw = response.read()
            if not raw:
                return None
            value = json.loads(raw)
        return value.get("data", value) if isinstance(value, dict) else value

    def session(self, name, tool):
        Provider.scripts[name] = tool
        session = self.api("/api/session", {"location": {"directory": str(self.work)},
            "title": name, "model": {"providerID": "fixture", "id": "fixture"}})
        self.api(f"/api/session/{session['id']}/prompt", {"text": f"CASE_{name}"})
        return session["id"]

    def jobs(self):
        return self.api("/api/experimental/job")

    def messages(self, session):
        return self.api(f"/api/session/{session}/message")

    def restart(self):
        started = time.perf_counter()
        output = self.run([self.bav, "--opencode-bin", self.binary, "--json", "opencode", "restart"])
        return {"elapsed_ms": (time.perf_counter() - started) * 1000, "report": json.loads(output)}

    def stop(self):
        if self.registration.exists():
            self.run([self.binary, "service", "stop"])


def shell_command(root, case):
    pid = root / f"{case}.pid"
    release = root / f"{case}.release"
    script = f"import os,time,pathlib; pathlib.Path({str(pid)!r}).write_text(str(os.getpid()))\nwhile not pathlib.Path({str(release)!r}).exists(): time.sleep(.1)\nprint('COMPLETED_{case}',flush=True)"
    return "python3 -c " + shlex.quote(script), pid, release


def survived_shell(args, provider_port, codemode):
    label = "codemode_shell" if codemode else "native_shell"
    profile = Profile(args.root / label, args.opencode, args.bav, provider_port, codemode)
    try:
        command, pid_file, release = shell_command(profile.work, label)
        tool = ("execute", {"code": f"return await tools.shell({json.dumps({'command':command})})", "background": True}) if codemode else ("shell", {"command": command, "background": True})
        session = profile.session(label, tool)
        until(lambda: pid_file.exists())
        before = int(pid_file.read_text())
        until(lambda: any(job.get("sessionID") == session and job["status"] == "running" for job in profile.jobs()))
        until(lambda: not profile.api("/api/session/active"))
        shells_route = "/api/shell?" + urllib.parse.urlencode({"location[directory]": str(profile.work)})
        shell = until(lambda: next((item for item in profile.api(shells_route)
            if item.get("metadata", {}).get("sessionID") == session and item["status"] == "running"), None))
        restart = profile.restart()
        os.kill(before, 0)
        retained = until(lambda: next((item for item in profile.api(shells_route) if item["id"] == shell["id"]), None))
        assert retained["pid"] == shell["pid"]
        assert retained["status"] == "running"
        release.touch()
        def completed():
            messages = profile.messages(session)
            return messages if any(item.get("type") == "synthetic" and
                f"COMPLETED_{label}" in item.get("text", "") for item in messages) else None
        messages = until(completed)
        text = json.dumps(messages)
        assert "could not resume" not in text, text
        completions = sum(item.get("type") == "synthetic" and f"COMPLETED_{label}" in item.get("text", "") for item in messages)
        assert completions == 1, messages
        restart.update({"case": label, "pid_before": before, "same_pid_alive_after_restart": True,
            "shell_id": shell["id"], "shell_pid_before": shell["pid"], "shell_pid_after": retained["pid"],
            "completions": completions, "lost_notice_count": text.count("these background jobs could not resume")})
        return restart
    finally:
        profile.stop()


def lost_fetch_scope(args, provider_port):
    profile = Profile(args.root / "fetch_scope", args.opencode, args.bav, provider_port, True)
    sessions = {}
    try:
        for case in ("visible_fetch", "hidden_fetch", "archived_fetch", "stopped_fetch"):
            tools = [("execute", {"code": f'return await fetch("http://127.0.0.1:{provider_port}/hold/{case}/{index}", {{method: "POST", body: "inert-fixture-only"}}).then(r => r.text())',
                "background": True}) for index in range(2 if case == "visible_fetch" else 1)]
            sessions[case] = profile.session(case, tools)
        until(lambda: len([job for job in profile.jobs() if job["status"] == "running"]) == 5)
        until(lambda: not profile.api("/api/session/active"))
        hidden_path = profile.root / "state/agentview/hidden-sessions.json"
        hidden_path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        hidden_path.write_text(json.dumps({"version": 1, "sessions": [{
            "id": f"opencode:host:{sessions['hidden_fetch']}", "hidden_at_ms": 1}]}))
        hidden_path.chmod(0o600)
        profile.api(f"/api/session/{sessions['archived_fetch']}", {"archived": True}, method="PATCH")
        # Fixture-only durable stopped state. No user's DB is opened for writes.
        with sqlite3.connect(profile.root / "history.db") as db:
            db.execute("update session_v2 set idle_outcome='interrupted' where id=?", (sessions["stopped_fetch"],))
        def model_calls(case):
            return sum(bool(call.get("tools")) and f"CASE_{case}" in json.dumps(call.get("messages")) for call in Provider.calls)
        counts_before = {case: model_calls(case) for case in sessions}
        holds_before = len(Provider.holds)
        result = profile.restart()
        visible = sessions["visible_fetch"]
        until(lambda: "these background jobs could not resume" in json.dumps(profile.messages(visible)))
        until(lambda: not profile.api("/api/session/active"))
        notices = {case: json.dumps(profile.messages(session)).count("these background jobs could not resume")
            for case, session in sessions.items()}
        calls_after = {case: model_calls(case) - counts_before[case] for case in sessions}
        assert notices == {"visible_fetch": 1, "hidden_fetch": 0, "archived_fetch": 0, "stopped_fetch": 0}, notices
        assert calls_after == {"visible_fetch": 1, "hidden_fetch": 0, "archived_fetch": 0, "stopped_fetch": 0}, calls_after
        assert len(Provider.holds) == holds_before, "lost fetch was replayed"
        # An extra boot/retry must not readmit or wake the completed operation.
        profile.restart()
        until(lambda: not profile.api("/api/session/active"))
        assert json.dumps(profile.messages(visible)).count("these background jobs could not resume") == 1
        assert model_calls("visible_fetch") - counts_before["visible_fetch"] == 1
        result.update({"case": "lost_non_idempotent_fetch_scope", "notice_counts": notices,
            "continuations": calls_after, "fetch_replays": len(Provider.holds) - holds_before})
        return result
    finally:
        profile.stop()


def failed_preparation(args, provider_port):
    profile = Profile(args.root / "failed_preparation", args.opencode, args.bav, provider_port, True)
    block = profile.root / "cache/opencode/codemode"
    saved = block.with_name("codemode-fixture-saved")
    try:
        command, pid_file, release = shell_command(profile.work, "failed_preparation")
        session = profile.session("failed_preparation", ("execute", {
            "code": f"return await tools.shell({json.dumps({'command':command})})", "background": True}))
        until(lambda: pid_file.exists())
        child = int(pid_file.read_text())
        until(lambda: any(job.get("sessionID") == session and job["status"] == "running" for job in profile.jobs()))
        until(lambda: not profile.api("/api/session/active"))
        original = json.loads(profile.registration.read_text())["pid"]
        # Force snapshot persistence to fail AFTER the script suspends. Only
        # this profile's cache is affected, and the prior directory is kept.
        if block.exists():
            block.rename(saved)
        block.write_text("fixture forces ENOTDIR on snapshot persistence")
        error = None
        try:
            profile.restart()
        except AssertionError as failure:
            error = str(failure)
        assert error is not None, "failed preparation unexpectedly stopped the server"
        assert json.loads(profile.registration.read_text())["pid"] == original
        os.kill(original, 0)
        os.kill(child, 0)
        block.unlink()
        if saved.exists():
            saved.rename(block)
        release.touch()
        def settled():
            messages = profile.messages(session)
            return messages if any(message.get("type") == "synthetic" and
                "COMPLETED_failed_preparation" in message.get("text", "") for message in messages) else None
        messages = until(settled)
        completions = sum(message.get("type") == "synthetic" and
            "COMPLETED_failed_preparation" in message.get("text", "") for message in messages)
        assert completions == 1, messages
        assert "these background jobs could not resume" not in json.dumps(messages)
        return {"case": "failed_snapshot_prepare", "original_server_pid": original,
            "child_pid": child, "original_server_retained": True, "completions": completions,
            "error": error}
    finally:
        if block.is_file():
            block.unlink()
        if saved.exists():
            saved.rename(block)
        profile.stop()


def crashed_supervisor(args, provider_port):
    profile = Profile(args.root / "supervisor_crash", args.opencode, args.bav, provider_port, False)
    try:
        marker = profile.root / "crash-supervisor-once"
        marker.touch()
        calls = profile.root / "safe-cli-calls"
        wrapper = profile.root / "fixture-opencode"
        wrapper.write_text("#!/usr/bin/python3\nimport os,pathlib,signal,subprocess,sys\n"
            + f"code=subprocess.call([{args.opencode!r},*sys.argv[1:]])\n"
            + "if '--safe' in sys.argv:\n"
            + f" with open({str(calls)!r},'a') as file: file.write('safe\\n')\n"
            + f" marker=pathlib.Path({str(marker)!r})\n"
            + " if code==0 and marker.exists():\n  marker.unlink()\n  os.kill(os.getppid(),signal.SIGKILL)\n"
            + "sys.exit(code)\n")
        wrapper.chmod(0o700)
        profile.binary = str(wrapper)
        command, pid_file, release = shell_command(profile.work, "supervisor_crash")
        session = profile.session("supervisor_crash", ("shell", {"command": command, "background": True}))
        until(lambda: pid_file.exists())
        child = int(pid_file.read_text())
        until(lambda: not profile.api("/api/session/active"))
        original = json.loads(profile.registration.read_text())["pid"]
        failed = False
        try:
            profile.restart()
        except AssertionError:
            failed = True
        assert failed and not marker.exists(), "fixture did not interrupt the disposable supervisor"
        pending = profile.root / "state/agentview/opencode/restart-safe.json"
        assert pending.exists()
        operation = json.loads(pending.read_text())["scope"]["id"]
        successor = json.loads(profile.registration.read_text())["pid"]
        assert successor != original
        os.kill(child, 0)
        recovered = profile.restart()
        assert recovered["report"]["pid"] == successor, recovered
        assert calls.read_text().splitlines() == ["safe"], "successor was restarted again"
        assert not pending.exists()
        release.touch()
        def completed():
            messages = profile.messages(session)
            matches = [item for item in messages if item.get("type") == "synthetic" and
                "COMPLETED_supervisor_crash" in item.get("text", "")]
            return matches if matches else None
        assert len(until(completed)) == 1
        return {"case": "supervisor_crash_after_cli_success", "restart_id": operation,
            "original_pid": original, "successor_pid": successor, "retained_child_pid": child,
            "safe_cli_calls": 1, "completion_count": 1}
    finally:
        profile.stop()


def bench(args, provider_port):
    profile = Profile(args.root / "benchmark", args.opencode, args.bav, provider_port, True)
    try:
        source = json.loads(args.real_data.read_text())["sessions"]
        seed = profile.api("/api/session", {"location": {"directory": str(profile.work)},
            "title": "Benchmark fixture template", "model": {"providerID": "fixture", "id": "fixture"}})
        with sqlite3.connect(profile.root / "history.db") as db:
            db.row_factory = sqlite3.Row
            template = dict(db.execute("select * from session_v2 where id=?", (seed["id"],)).fetchone())
            ids = {row["id"] for row in source}
            for row in source:
                values = {**template, **row, "parent_id": row["parent_id"] if row["parent_id"] in ids else None,
                    "time_suspended": None, "resume_attempts": 0}
                db.execute(f"insert into session_v2 ({','.join(values)}) values ({','.join('?' for _ in values)})", tuple(values.values()))
        builds = {"before": args.bav_before, "after": args.bav} if args.bav_before else {"after": args.bav}
        samples = {label: [] for label in builds}
        # Alternate order within matched pairs to reduce shared-host drift.
        for index in range(args.bench_samples):
            order = list(builds) if index % 2 == 0 else list(reversed(builds))
            for label in order:
                profile.bav = builds[label]
                samples[label].append(profile.restart()["elapsed_ms"])
        def stats(values):
            ordered = sorted(values)
            return {"samples_ms": values, "n": len(values), "p50_ms": statistics.median(values),
                "p95_ms": ordered[min(len(ordered)-1, int(len(ordered)*.95))], "max_ms": max(values)}
        return {"case": "real_metadata_idle_restart", "builds": {label: stats(values) for label, values in samples.items()},
            "paired_alternating_order": True, "real_metadata_rows": len(source),
            "transcripts_copied": 0, "real_jobs_executed": 0, "provider_calls": 0}
    finally:
        profile.stop()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--opencode", required=True)
    parser.add_argument("--bav", required=True)
    parser.add_argument("--bav-before")
    parser.add_argument("--root", type=pathlib.Path, required=True)
    parser.add_argument("--output", type=pathlib.Path, required=True)
    parser.add_argument("--bench-only", action="store_true")
    parser.add_argument("--case", choices=("all", "native", "codemode", "fetch", "failure", "crash"), default="all")
    parser.add_argument("--bench-samples", type=int, default=7)
    parser.add_argument("--real-data", type=pathlib.Path)
    args = parser.parse_args()
    assert str(args.root).startswith("/home/cua/"), "must run in the isolated Linux Space"
    args.root.mkdir(parents=True, exist_ok=False)
    provider = ThreadingHTTPServer(("127.0.0.1", 0), Provider)
    threading.Thread(target=provider.serve_forever, daemon=True).start()
    results = []
    failure = None
    try:
        if args.bench_only:
            assert args.real_data, "benchmark requires the read-only real metadata snapshot"
            results.append(bench(args, provider.server_port))
        else:
            if args.case in ("all", "native"):
                results.append(survived_shell(args, provider.server_port, False))
            if args.case in ("all", "codemode"):
                results.append(survived_shell(args, provider.server_port, True))
            if args.case in ("all", "fetch"):
                results.append(lost_fetch_scope(args, provider.server_port))
            if args.case in ("all", "failure"):
                results.append(failed_preparation(args, provider.server_port))
            if args.case in ("all", "crash"):
                results.append(crashed_supervisor(args, provider.server_port))
    except Exception as error:
        failure = f"{type(error).__name__}: {error}"
        raise
    finally:
        Provider.release.set()
        for profile in Profile.instances:
            profile.stop()
        provider.shutdown()
        args.output.write_text(json.dumps({"results": results, "provider_calls": len(Provider.calls),
            "hold_requests": Provider.holds, "failure": failure, "external_writes": 0}, indent=2))
    print(args.output.read_text())


if __name__ == "__main__":
    main()
