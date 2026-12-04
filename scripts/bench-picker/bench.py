#!/usr/bin/env python3
"""Ctrl+G picker keystroke-latency benchmark. Runs INSIDE the Space.

Starts the real agentview TUI in a tmux pane, opens the picker with Ctrl+G, types queries
and measures, per keystroke, the time from the key being sent until a frame showing that
query's results is on screen. Branch-agnostic: it only watches the rendered pane (tmux
control mode, no fork per poll), so the same script measures any build of agentview.

    python3 bench.py --binary ~/agentview/target/release/agentview --label warm

Method
  1. Calibration: each query is typed slowly and the settled popup text is recorded per
     prefix (and per backspace step). That text is the "target frame" for the keystroke.
  2. Slow run: keys are sent every 60-120 ms (random). A keystroke's latency is the time
     until the first polled frame whose popup equals that keystroke's target, or the target
     of a later keystroke (coalesced=true: the app skipped the intermediate frame).
  3. Fast run: the whole string is sent in one burst (and backspaces in one burst); latency
     is the time until the final target appears.
  Popup rows = height of the picker box (corner to corner) in the frame; constant is ideal.
"""
import argparse, collections, glob, json, os, random, threading, re, select, shutil, statistics, subprocess, sys, time

QUERIES = ["archivlicht", "archiv licht", "lead", "error", "the"]
SESSION = "bench"
TL = "╭┌┏╔"
BL = "╰└┗╚"
TR = "╮┐┓╗"


class Tmux:
    """One persistent tmux control-mode client: commands cost a pipe write, not a fork."""

    def __init__(self, cols, rows, command, env):
        subprocess.run(["tmux", "kill-server"], stderr=subprocess.DEVNULL)
        time.sleep(0.2)
        subprocess.check_call(["tmux", "-f", "/dev/null", "new-session", "-d", "-s", SESSION, "-x", str(cols),
                               "-y", str(rows), "-e", "TERM=xterm-256color", *sum((["-e", f"{k}={v}"] for k, v in env.items()), []), command])
        subprocess.check_call(["tmux", "set-option", "-g", "window-size", "manual"])
        self.cols, self.rows = cols, rows
        self.attach()

    def attach(self):
        self.proc = subprocess.Popen(["tmux", "-C", "attach", "-t", SESSION], stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, bufsize=0)
        self.buf = b""
        cols, rows = self.cols, self.rows
        # Without this tmux queues every pane update for this control client in ITS memory while the
        # client is not reading (it grew to 8 GB in a 10-minute pass and OOM-stopped the Space).
        self.cmd("refresh-client -f no-output")
        self.cmd(f"refresh-client -C {cols}x{rows}")
        self.cmd(f"resize-window -x {cols} -y {rows}")

    def reattach(self):
        """Drop the control client and attach a new one. The tmux server keeps memory per control client
        (it grew to 13 GB in a 7-minute pass, even with no-output); a new client starts from zero. Called
        between queries, while nothing is being timed."""
        try:
            self.proc.stdin.close()
        except OSError:
            pass
        try:
            self.proc.wait(timeout=5)
        except Exception:
            self.proc.kill()
        self.attach()

    def _line(self, timeout):
        end = time.perf_counter() + timeout
        while b"\n" not in self.buf:
            left = end - time.perf_counter()
            if left <= 0:
                return None
            if select.select([self.proc.stdout], [], [], left)[0]:
                chunk = os.read(self.proc.stdout.fileno(), 1 << 20)
                if not chunk:
                    raise RuntimeError("tmux control client exited")
                self.buf += chunk
        line, self.buf = self.buf.split(b"\n", 1)
        return line.decode("utf-8", "replace")

    def cmd(self, text, timeout=10):
        self.proc.stdin.write(text.encode() + b"\n")
        body, inside = [], False
        while True:
            line = self._line(timeout)
            if line is None:
                raise TimeoutError(f"tmux: no reply to {text!r}")
            if line.startswith("%begin"):
                inside = True
            elif line.startswith("%end") or line.startswith("%error"):
                if line.startswith("%error"):
                    raise RuntimeError(f"tmux {text!r}: {' '.join(body)}")
                return body
            elif inside:
                body.append(line)

    def screen(self):
        return self.cmd(f"capture-pane -p -t {SESSION}")

    def send(self, *keys, literal=False):
        flag = "-l " if literal else ""
        quoted = " ".join("'" + k.replace("'", "'\\''") + "'" for k in keys)
        self.cmd(f"send-keys -t {SESSION} {flag}{quoted}")

    def close(self):
        try:
            self.proc.stdin.close()
        except OSError:
            pass
        subprocess.run(["tmux", "kill-server"], stderr=subprocess.DEVNULL)


class PtyTerm:
    """Drop-in for Tmux without tmux: the app runs on a pty, a reader thread feeds a pyte terminal emulator, and
    screen() returns its rows. tmux 3.4 in the Space leaked memory in its server at about 35 MB/s while a control
    client polled capture-pane (13 GB in 7 minutes, OOM-stopping the whole Space), so it cannot be used for passes.
    Answers the terminal queries the app sends (device attributes, background colour, cursor position)."""

    KEYS = {"C-g": b"\x07", "BSpace": b"\x7f", "Escape": b"\x1b", "Enter": b"\r", "Up": b"\x1b[A", "Down": b"\x1b[B"}

    def __init__(self, cols, rows, command, env):
        import fcntl, pty, struct, termios, threading
        import pyte
        self.lock = threading.Lock()
        self.screen_ = pyte.Screen(cols, rows)
        self.stream = pyte.ByteStream(self.screen_)
        full_env = dict(os.environ); full_env.update(env); full_env["TERM"] = "xterm-256color"
        pid, fd = pty.fork()
        if pid == 0:
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
            os.execvpe("/bin/sh", ["sh", "-c", "exec " + command], full_env)
        self.pid, self.fd = pid, fd
        fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        self.alive = True
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self):
        while self.alive:
            try:
                if not select.select([self.fd], [], [], 0.2)[0]:
                    continue
                data = os.read(self.fd, 1 << 16)
            except OSError:
                break
            if not data:
                break
            reply = b""
            if b"\x1b[c" in data or b"\x1b[0c" in data:
                reply += b"\x1b[?62;c"
            if b"\x1b]11;?" in data:
                reply += b"\x1b]11;rgb:0000/0000/0000\x1b\\"
            if b"\x1b[6n" in data:
                reply += b"\x1b[1;1R"
            if reply:
                try:
                    os.write(self.fd, reply)
                except OSError:
                    pass
            with self.lock:
                self.stream.feed(data)
        self.alive = False

    def screen(self):
        time.sleep(0.0008)  # the polling interval tmux's round trip used to impose
        with self.lock:
            return list(self.screen_.display)

    def send(self, *keys, literal=False):
        data = b"".join(k.encode() if literal else self.KEYS.get(k, k.encode()) for k in keys)
        os.write(self.fd, data)

    def reattach(self):
        pass

    def close(self):
        self.alive = False
        try:
            os.kill(self.pid, 9)
        except OSError:
            pass
        try:
            os.waitpid(self.pid, 0)
        except OSError:
            pass
        try:
            os.close(self.fd)
        except OSError:
            pass


HEIGHTS = collections.Counter()


def popup(lines):
    p = _popup(lines)
    HEIGHTS[p[0] if p else 0] += 1
    return p


def _popup(lines):
    """(rows, text) of the picker box: from its top-left corner to its bottom-left corner, cut at
    the box's columns so the dashboard behind it cannot change the comparison. None if absent."""
    top = None
    for i, line in enumerate(lines):
        for j, ch in enumerate(line):
            if ch in TL:
                top = (i, j)
                break
        if top:
            break
    if not top:
        return None
    i0, j0 = top
    right = None
    for j in range(j0 + 1, len(lines[i0])):
        if lines[i0][j] in TR:
            right = j
            break
    bottom = None
    for i in range(i0 + 1, len(lines)):
        if j0 < len(lines[i]) and lines[i][j0] in BL:
            bottom = i
            break
    if right is None or bottom is None:
        return None
    # Rows are compared by their first 24 characters (whitespace collapsed): the age column ticks
    # over, which shifts padding and where a long name is cut, but never the start of the row.
    # The selection marker is dropped: where the cursor sits depends on typing speed (the fix keeps the
    # selected session across async updates), and that must not make equal result lists look different.
    body = [re.sub(r"\s+", " ", ln[j0 + 1:right].replace("›", " ")).strip()[:24] for ln in lines[i0:bottom + 1]]
    return bottom - i0 + 1, "\n".join(body)


def shows(p, expect):
    """The popup's filter line (first line inside the box) shows the expected filter text."""
    if p is None:
        return False
    if expect is None:
        return True
    line = p[1].split("\n")[1] if "\n" in p[1] else ""
    return ("type a name" in line) if expect == "" else (expect.strip() in line)


def settle(tmux, expect=None, quiet=0.5, limit=60.0, want_popup=True):
    """Poll until the popup shows the expected filter and has not changed for `quiet` seconds
    (a search that blocks the UI leaves the old frame up, so unchanged alone is not settled)."""
    end = time.perf_counter() + limit
    last, since = None, time.perf_counter()
    settle.echo_seen = None
    while time.perf_counter() < end:
        p = popup(tmux.screen())
        if settle.echo_seen is None and shows(p, expect):
            settle.echo_seen = time.perf_counter()
        if p != last:
            last, since = p, time.perf_counter()
        elif time.perf_counter() - since >= quiet and (p or not want_popup) and shows(p, expect):
            settle.first_seen = since
            return p
    raise TimeoutError(f"picker did not settle on {expect!r}")


def wait_for(tmux, text, limit=60.0):
    end = time.perf_counter() + limit
    while time.perf_counter() < end:
        screen = "\n".join(tmux.screen())
        if text in screen:
            return screen
        time.sleep(0.05)
    raise TimeoutError(f"never saw {text!r}:\n" + "\n".join(tmux.screen()))


def steps_for(query):
    """Typed characters, then one backspace per character back to the empty filter."""
    steps = [("type", ch, query[: i + 1]) for i, ch in enumerate(query)]
    steps += [("backspace", "BSpace", query[: len(query) - 1 - i]) for i in range(len(query))]
    return steps


def calibrate(tmux, queries, targets=None):
    """Fully settled pass: one key, wait for the picker to go quiet, next key. Returns
    ({(query, step): (rows, text)}, rows) where each row is the ISOLATED latency of that keystroke
    (key sent -> first frame of the final popup; no queued keys involved)."""
    first = targets is None
    targets = {} if first else targets
    rows = []
    for q in queries:
        tmux.reattach()
        for k, (kind, key, state) in enumerate(steps_for(q)):
            t_wall = int(time.time() * 1000)
            t0 = time.perf_counter()
            tmux.send(key, literal=(kind == "type"))
            p = settle(tmux, expect=state)
            if first:
                targets[(q, k)] = p
            rows.append(dict(query=q, step=k, kind=kind, key=key, state=state, popup_rows=p[0], t_ms=t_wall,
                             latency_ms=(settle.first_seen - t0) * 1000.0, echo_ms=(settle.echo_seen - t0) * 1000.0,
                             matches_first_pass=(first or p[1] == targets[(q, k)][1])))
    return targets, rows


def run_slow(tmux, queries, targets, rng, spacing=(0.060, 0.120)):
    rows = []
    for q in queries:
        tmux.reattach()
        steps = steps_for(q)
        sent, sent_wall, pending = [], [], []
        t_next = time.perf_counter() + 0.4
        k = 0
        deadline = None
        while True:
            now = time.perf_counter()
            if k < len(steps) and now >= t_next:
                kind, key, state = steps[k]
                t0 = time.perf_counter()
                tmux.send(key, literal=(kind == "type"))
                sent.append(t0)
                sent_wall.append(int(time.time() * 1000))
                pending.append(k)
                k += 1
                t_next = t0 + rng.uniform(*spacing)
                if k == len(steps):
                    deadline = t0 + 20.0
            if pending:
                p = popup(tmux.screen())
                t = time.perf_counter()
                if p:
                    # newest target first: a later keystroke's frame also answers earlier ones
                    hit = next((j for j in sorted(pending, reverse=True) if p[1] == targets[(q, j)][1]), None)
                    if hit is not None:
                        for j in [x for x in pending if x <= hit]:
                            rows.append(dict(query=q, step=j, kind=steps[j][0], key=steps[j][1], state=steps[j][2],
                                             latency_ms=(t - sent[j]) * 1000.0, coalesced=(j != hit), t_ms=sent_wall[j],
                                             popup_rows=targets[(q, j)][0]))
                            pending.remove(j)
            if k == len(steps) and not pending:
                break
            if deadline and time.perf_counter() > deadline:
                for j in pending:
                    rows.append(dict(query=q, step=j, kind=steps[j][0], key=steps[j][1], state=steps[j][2], t_ms=sent_wall[j],
                                     latency_ms=None, coalesced=False, popup_rows=targets[(q, j)][0]))
                break
        settle(tmux, expect="")
    return rows


def run_burst(tmux, queries, targets):
    rows = []
    for q in queries:
        tmux.reattach()
        steps = steps_for(q)
        n = len(q)
        for name, lo, hi in (("fast-type", 0, n), ("fast-backspace", n, 2 * n)):
            keys = [s[1] for s in steps[lo:hi]]
            target = targets[(q, hi - 1)]
            t0 = time.perf_counter()
            if name == "fast-type":
                tmux.send("".join(keys), literal=True)
            else:
                tmux.send(*keys)
            latency = None
            while time.perf_counter() - t0 < 30.0:
                p = popup(tmux.screen())
                if p and p[1] == target[1]:
                    latency = (time.perf_counter() - t0) * 1000.0
                    break
            rows.append(dict(query=q, mode=name, keys=len(keys), latency_ms=latency, popup_rows=target[0]))
            settle(tmux, expect=steps[hi - 1][2])
    return rows


def pct(values, p):
    values = sorted(values)
    if not values:
        return None
    k = (len(values) - 1) * p / 100.0
    lo, hi = int(k), min(int(k) + 1, len(values) - 1)
    return values[lo] + (values[hi] - values[lo]) * (k - lo)


def summarize(rows):
    def stats(vals):
        vals = [v for v in vals if v is not None]
        return dict(n=len(vals), p50=pct(vals, 50), p95=pct(vals, 95), max=max(vals) if vals else None)
    out = dict(all=stats([r["latency_ms"] for r in rows]))
    for kind in ("type", "backspace"):
        out[kind] = stats([r["latency_ms"] for r in rows if r["kind"] == kind])
    for q in sorted({r["query"] for r in rows}):
        out["q:" + q] = stats([r["latency_ms"] for r in rows if r["query"] == q])
    out["timeouts"] = sum(1 for r in rows if r["latency_ms"] is None)
    out["coalesced"] = sum(1 for r in rows if r.get("coalesced"))
    heights = [r["popup_rows"] for r in rows]
    out["popup_rows"] = dict(min=min(heights), max=max(heights), distinct=sorted(set(heights)),
                             changes=sum(1 for a, b in zip(heights, heights[1:]) if a != b), keystrokes=len(heights))
    return out


def dur_ms(text):
    m = re.match(r"([0-9.]+)(ns|µs|us|ms|s)$", text)
    if not m:
        return None
    return float(m.group(1)) * {"ns": 1e-6, "µs": 1e-3, "us": 1e-3, "ms": 1.0, "s": 1000.0}[m.group(2)]


def perf_summary(path):
    """What the perf log says: which index answered, search times, UI-thread busy stretches."""
    lines = []
    for p in (path + ".1", path):
        if os.path.exists(p):
            lines += open(p, errors="replace").read().splitlines()
    out = dict(history_search_legacy=0, history_search_v2=0, first_answer_ms=[], answered_ms=[], choices_ms=[], busy_ms=[],
               busy_phases=collections.Counter(), migrated=[], migration_failed=[], phases=[], primed=[], read_ahead=[],
               draw=[], dashboard_stalls=[])
    for line in lines:
        parts = line.split(" ", 3)
        if len(parts) < 3 or not parts[0].isdigit():
            continue
        ts, name, rest = int(parts[0]), parts[2], parts[3] if len(parts) > 3 else ""
        if name == "history-search":
            if "(legacy index)" in rest:
                out["history_search_legacy"] += 1
            elif "candidates" in rest:
                out["history_search_v2"] += 1
        elif name == "picker-search":
            m = re.search(r"(first answer|answered) in (\S+):", rest)
            if m:
                out["first_answer_ms" if m.group(1) == "first answer" else "answered_ms"].append(dur_ms(m.group(2)))
            elif rest.startswith("primed in"):
                out["primed"].append(dict(t_ms=ts, took_ms=dur_ms(rest.split()[-1])))
            elif rest.startswith("read ahead"):
                out["read_ahead"].append(dict(t_ms=ts, text=rest))
        elif name == "picker-choices":
            m = re.search(r" in (\S+)$", rest)
            if m:
                out["choices_ms"].append(dur_ms(m.group(1)))
        elif name == "picker-draw":
            m = re.search(r"ms=([0-9.]+)", rest)
            if m:
                out["draw"].append(float(m.group(1)))
        elif name == "bench-busy":
            m = re.search(r"ms=([0-9.]+) last_phase=(\S+)", rest)
            if m:
                out["busy_ms"].append(float(m.group(1)))
                out["busy_phases"][m.group(2)] += 1
        elif name == "history-index":
            if rest.startswith("migrated to v2"):
                out["migrated"].append(dict(t_ms=ts, text=rest))
            elif rest.startswith("migration failed") or rest.startswith("migration cancelled"):
                out["migration_failed"].append(dict(t_ms=ts, text=rest))
            elif rest.startswith("migration "):
                out["phases"].append(dict(t_ms=ts, text=rest))
        elif name in ("dashboard-stall", "dashboard-stall-end"):
            out["dashboard_stalls"].append(dict(t_ms=ts, name=name, text=rest))
    def st(v):
        v = [x for x in v if x is not None]
        return dict(n=len(v), p50=pct(v, 50), p95=pct(v, 95), max=max(v) if v else None)
    for k in ("first_answer_ms", "answered_ms", "choices_ms", "busy_ms", "draw"):
        out[k] = st(out[k])
    out["busy_phases"] = dict(out["busy_phases"])
    return out


def app_pid():
    for d in os.listdir("/proc"):
        if d.isdigit():
            try:
                argv = open(f"/proc/{d}/cmdline", "rb").read().split(b"\0")
            except OSError:
                continue
            if argv and argv[0].endswith(b"/agentview") and b"--opencode-bin" in argv:
                return int(d)
    return None


class Sampler(threading.Thread):
    """RSS, CPU and index-file sizes of the app every few seconds (migration mode)."""

    def __init__(self, state, interval=3.0):
        super().__init__(daemon=True)
        self.state, self.interval, self.rows, self.stop = state, interval, [], False

    def run(self):
        while not self.stop:
            row = dict(t_ms=int(time.time() * 1000))
            try:
                mi = dict(l.split(":", 1) for l in open("/proc/meminfo").read().splitlines())
                row["mem_used_mb"] = (int(mi["MemTotal"].split()[0]) - int(mi["MemAvailable"].split()[0])) // 1024
                row["mem_cached_mb"] = int(mi["Cached"].split()[0]) // 1024
            except Exception:
                pass
            pid = app_pid()
            if pid:
                try:
                    status = open(f"/proc/{pid}/status").read()
                    row["harness_rss_kb"] = int(re.search(r"VmRSS:\s+(\d+)", open("/proc/self/status").read()).group(1))
                    row["db_fds"] = sorted({os.readlink(f"/proc/{pid}/fd/{fd}") for fd in os.listdir(f"/proc/{pid}/fd") if "history-search" in os.readlink(f"/proc/{pid}/fd/{fd}")})
                    row["rss_kb"] = int(re.search(r"VmRSS:\s+(\d+)", status).group(1))
                    row["hwm_kb"] = int(re.search(r"VmHWM:\s+(\d+)", status).group(1))
                    stat = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()
                    row["cpu_ticks"] = int(stat[11]) + int(stat[12])
                except (OSError, AttributeError):
                    pass
            files = {}
            for p in glob.glob(os.path.join(self.state, "*history-search*")):
                try:
                    files[os.path.basename(p)] = os.stat(p).st_size
                except OSError:
                    pass
            row["files"] = files
            self.rows.append(row)
            time.sleep(self.interval)


def launch(args):
    home = os.path.expanduser("~")
    bench = os.path.join(home, "bench")
    perf = os.path.join(bench, f"perf-{args.label}.log")
    for p in (perf, perf + ".1"):
        if os.path.exists(p):
            os.remove(p)
    open(perf, "w").close()
    env = dict(AGENTVIEW_PERF_LOG=perf, AGENTVIEW_BENCH_FENCE_ACTIONS="1", AGENTVIEW_BENCH_NO_REFRESH="1", AGENTVIEW_BENCH_FORCE_OPENCODE_INDEX="1", CODEX_HOME="/Users/m/.codex",
               CLAUDE_CONFIG_DIR="/Users/m/.claude", PATH=f"{bench}/bin:" + os.environ["PATH"], HOME=home)
    flags = ["--opencode-bin", f"{bench}/bin/opencode", "--claude-bin", f"{bench}/bin/claude",
             "--codex-bin", f"{bench}/bin/codex", "--include-external", "--include-interactive",
             "--history-limit", "1", "--theme", "dark"]
    for p in ["pi", "cursor", "copilot", "antigravity", "mistral-vibe", "muse", "qwen", "kimi", "omp", "grok",
              "kilo", "openhands", "hermes", "mastracode", "devin"]:
        flags.append("--no-host-" + p)
    command = " ".join([args.binary] + flags) + f" 2>>{bench}/stderr-{args.label}.txt"
    t_launch = time.perf_counter()
    t_launch_wall = int(time.time() * 1000)
    if args.tmux:
        raise RuntimeError("tmux is forbidden for this benchmark; use PTY+pyte")
    tmux = PtyTerm(args.cols, args.rows, command, env)
    return tmux, perf, t_launch, t_launch_wall


def state_files(state):
    return {os.path.basename(p): os.stat(p).st_size for p in sorted(glob.glob(os.path.join(state, "*history-search*")))}


def tag_phase(rows, finished_ms):
    for r in rows:
        r["phase"] = "during-migration" if (finished_ms is None or r.get("t_ms", 0) < finished_ms) else "after-migration"


def mode_migration(args, tmux, perf, result):
    """Open the picker right after start while the app migrates old -> v2 in the background, and
    (with --typing) keep typing the whole time. Ends when every legacy file has a v2 sibling."""
    state = os.path.expanduser("~/.local/state/agentview")
    result["state_before"] = state_files(state)
    legacy = [n for n in result["state_before"] if re.match(r"(claude-|codex-)?history-search-[0-9a-f]{16}\.db$", n)]
    result["legacy_files"] = legacy
    sampler = Sampler(state)
    sampler.start()
    t_open = int(time.time() * 1000)
    tmux.send("C-g")
    wait_for(tmux, "find session", 30)
    settle(tmux, expect="", quiet=0.5, limit=120)
    result["picker_opened_ms_after_start"] = int(time.time() * 1000) - result["launch_wall_ms"]
    deadline = time.perf_counter() + args.migration_limit_min * 60
    rounds = []
    def done():
        s = perf_summary(perf)
        return len(s["migrated"]) + len(s["migration_failed"]) >= len(legacy)
    rng = random.Random(args.seed)
    post = 0
    while time.perf_counter() < deadline:
        finished = done()
        if args.typing:
            targets, iso = calibrate(tmux, args.queries)
            slow = []
            for r in run_slow(tmux, args.queries, targets, rng):
                slow.append(r)
            rounds.append(dict(iso=iso, slow=slow, finished_at_round_start=finished))
        else:
            # idle: probe one typed query every 60 s, otherwise leave the app alone
            time.sleep(60)
            targets, iso = calibrate(tmux, args.queries[:1])
            rounds.append(dict(iso=iso, slow=[], finished_at_round_start=finished))
        if finished:
            post += 1
            if post >= args.post_rounds:
                break
    summary = perf_summary(perf)
    finish_ms = max([m["t_ms"] for m in summary["migrated"]], default=None)
    sampler.stop = True
    result["rounds"] = rounds
    result["migration_finished_ms"] = finish_ms
    result["migration_wall_s"] = (finish_ms - result["launch_wall_ms"]) / 1000.0 if finish_ms else None
    result["samples"] = sampler.rows
    result["state_after"] = state_files(state)
    for rd in rounds:
        tag_phase(rd["iso"], finish_ms)
        tag_phase(rd["slow"], finish_ms)
    result["iso_all"] = [r for rd in rounds for r in rd["iso"]]
    result["slow_all"] = [r for rd in rounds for r in rd["slow"]]
    for key in ("iso_all", "slow_all"):
        for phase in ("during-migration", "after-migration"):
            sub = [r for r in result[key] if r["phase"] == phase]
            if sub:
                result[f"{key}:{phase}"] = summarize(sub)
    result["final_screen"] = tmux.screen()


def mode_firstkey(args, tmux, perf, result):
    """One trial: open the picker args.open_delay s after the dashboard is up, then type the first
    query one isolated key at a time and report each key (key 3 is the first real search)."""
    time.sleep(args.open_delay)
    tmux.send("C-g")
    t_open = time.perf_counter()
    wait_for(tmux, "find session", 30)
    result["picker_open_ms"] = (time.perf_counter() - t_open) * 1000.0
    settle(tmux, expect="", quiet=0.3, limit=120)
    q = args.queries[0]
    rows = []
    for k, (kind, key, state) in enumerate(steps_for(q)[: args.first_keys]):
        t_wall = int(time.time() * 1000)
        t0 = time.perf_counter()
        tmux.send(key, literal=(kind == "type"))
        p = settle(tmux, expect=state, quiet=0.4, limit=120)
        rows.append(dict(query=q, step=k, kind=kind, key=key, state=state, popup_rows=p[0], t_ms=t_wall,
                         latency_ms=(settle.first_seen - t0) * 1000.0))
    result["first_keys"] = rows
    result["open_delay_s"] = args.open_delay


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", default=os.path.expanduser("~/bin-fix/agentview"))
    ap.add_argument("--label", default="run")
    ap.add_argument("--mode", default="full", choices=["full", "migration", "firstkey"])
    ap.add_argument("--repeats", type=int, default=3, help="slow-run repeats of the whole query list")
    ap.add_argument("--cols", type=int, default=160)
    ap.add_argument("--rows", type=int, default=50)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--queries", nargs="*", default=QUERIES)
    ap.add_argument("--out", default=os.path.expanduser("~/bench/results"))
    ap.add_argument("--typing", action="store_true", help="migration mode: type continuously while it runs")
    ap.add_argument("--migration-limit-min", type=float, default=60.0)
    ap.add_argument("--post-rounds", type=int, default=1)
    ap.add_argument("--open-delay", type=float, default=0.0)
    ap.add_argument("--first-keys", type=int, default=6)
    ap.add_argument("--tmux", action="store_true", help="read the screen through tmux (leaks memory in the Space) instead of a pty + pyte")
    args = ap.parse_args()

    tmux, perf, t_launch, t_launch_wall = launch(args)
    result = dict(label=args.label, binary=args.binary, mode=args.mode, cols=args.cols, rows=args.rows,
                  queries=args.queries, launch_wall_ms=t_launch_wall)
    try:
        wait_for(tmux, "describe a task", 120)
        result["startup_s"] = time.perf_counter() - t_launch
        result["state_files_at_start"] = state_files(os.path.expanduser("~/.local/state/agentview"))
        sampler = None
        if args.mode != "migration":
            sampler = Sampler(os.path.expanduser("~/.local/state/agentview"), interval=1.0)
            sampler.start()
        if args.mode == "migration":
            mode_migration(args, tmux, perf, result)
        elif args.mode == "firstkey":
            mode_firstkey(args, tmux, perf, result)
        else:
            mode_full(args, tmux, perf, result)
        if sampler:
            sampler.stop = True
            result["rss_samples"] = [dict(t_ms=x["t_ms"], rss_kb=x.get("rss_kb"), mem_used_mb=x.get("mem_used_mb"), mem_cached_mb=x.get("mem_cached_mb")) for x in sampler.rows]
        tmux.send("Escape")
    finally:
        tmux.close()
    result["observed_popup_heights"] = dict(sorted(HEIGHTS.items()))
    result["perf_summary"] = perf_summary(perf)
    result["internal_picker_draw_ms"] = result["perf_summary"]["draw"]
    os.makedirs(args.out, exist_ok=True)
    path = os.path.join(args.out, f"{args.label}.json")
    with open(path, "w") as fh:
        json.dump(result, fh, indent=1)
    shutil.copy(perf, os.path.join(args.out, f"perf-{args.label}.log"))
    if os.path.exists(perf + ".1"):
        shutil.copy(perf + ".1", os.path.join(args.out, f"perf-{args.label}.log.1"))
    ps = result["perf_summary"]
    brief = dict(label=args.label, mode=args.mode, path=path, observed_popup_heights=result["observed_popup_heights"],
                 history_search_legacy=ps["history_search_legacy"], history_search_v2=ps["history_search_v2"],
                 busy_ms=ps["busy_ms"], internal_draw=ps["draw"], migrated=len(ps["migrated"]))
    if args.mode == "full":
        brief.update(isolated=result["isolated_summary"]["all"], slow_all=result["slow_summary"]["all"],
                     popup_rows=result["slow_summary"]["popup_rows"], first_key_settle_ms=round(result["first_key_settle_ms"]))
    if args.mode == "migration":
        brief.update(migration_wall_s=result["migration_wall_s"], rounds=len(result["rounds"]))
    print(json.dumps(brief, indent=1))


def mode_full(args, tmux, perf, result):
    tmux.send("C-g")
    first = time.perf_counter()
    wait_for(tmux, "find session", 30)
    result["picker_open_ms"] = (time.perf_counter() - first) * 1000.0
    settle(tmux, expect="", quiet=1.0, limit=120)
    shown = popup(tmux.screen())
    result["picker_empty_popup_rows"] = shown[0] if shown else None
    result["screen_after_open"] = tmux.screen()
    t0 = time.perf_counter()
    tmux.send(args.queries[0][0], literal=True)
    settle(tmux, expect=args.queries[0][0], quiet=0.5, limit=120)
    result["first_key_settle_ms"] = (settle.first_seen - t0) * 1000.0
    tmux.send("BSpace")
    settle(tmux, expect="")
    targets, iso_first = calibrate(tmux, args.queries)
    result["calibration_popups"] = {f"{q}|{k}": v[1] for (q, k), v in targets.items()}
    isolated = []
    for _ in range(args.repeats):
        isolated += calibrate(tmux, args.queries, targets)[1]
    result["isolated_first_pass"] = iso_first
    result["isolated"] = isolated
    result["isolated_summary"] = summarize(isolated)
    result["isolated_first_summary"] = summarize(iso_first)
    rng = random.Random(args.seed)
    slow = []
    for rep in range(args.repeats):
        for r in run_slow(tmux, args.queries, targets, rng):
            r["repeat"] = rep
            slow.append(r)
    result["slow"] = slow
    result["slow_summary"] = summarize(slow)
    burst = run_burst(tmux, args.queries, targets)
    result["burst"] = burst
    result["final_screen"] = tmux.screen()


if __name__ == "__main__":
    main()
