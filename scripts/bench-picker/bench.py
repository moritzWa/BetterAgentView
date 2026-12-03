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
import argparse, json, os, random, re, select, shutil, statistics, subprocess, sys, time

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
        self.proc = subprocess.Popen(["tmux", "-C", "attach", "-t", SESSION], stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, bufsize=0)
        self.buf = b""
        self.cmd(f"refresh-client -C {cols}x{rows}")
        self.cmd(f"resize-window -x {cols} -y {rows}")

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


def popup(lines):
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
    body = [re.sub(r"\s+", " ", ln[j0 + 1:right]).strip()[:24] for ln in lines[i0:bottom + 1]]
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
    while time.perf_counter() < end:
        p = popup(tmux.screen())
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
        for k, (kind, key, state) in enumerate(steps_for(q)):
            t0 = time.perf_counter()
            tmux.send(key, literal=(kind == "type"))
            p = settle(tmux, expect=state)
            if first:
                targets[(q, k)] = p
            rows.append(dict(query=q, step=k, kind=kind, key=key, state=state, popup_rows=p[0],
                             latency_ms=(settle.first_seen - t0) * 1000.0,
                             matches_first_pass=(first or p[1] == targets[(q, k)][1])))
    return targets, rows


def run_slow(tmux, queries, targets, rng, spacing=(0.060, 0.120)):
    rows = []
    for q in queries:
        steps = steps_for(q)
        sent, pending = [], []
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
                                             latency_ms=(t - sent[j]) * 1000.0, coalesced=(j != hit),
                                             popup_rows=targets[(q, j)][0]))
                            pending.remove(j)
            if k == len(steps) and not pending:
                break
            if deadline and time.perf_counter() > deadline:
                for j in pending:
                    rows.append(dict(query=q, step=j, kind=steps[j][0], key=steps[j][1], state=steps[j][2],
                                     latency_ms=None, coalesced=False, popup_rows=targets[(q, j)][0]))
                break
        settle(tmux, expect="")
    return rows


def run_burst(tmux, queries, targets):
    rows = []
    for q in queries:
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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", default=os.path.expanduser("~/agentview/target/release/agentview"))
    ap.add_argument("--label", default="run")
    ap.add_argument("--repeats", type=int, default=3, help="slow-run repeats of the whole query list")
    ap.add_argument("--cols", type=int, default=160)
    ap.add_argument("--rows", type=int, default=50)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--queries", nargs="*", default=QUERIES)
    ap.add_argument("--out", default=os.path.expanduser("~/bench/results"))
    ap.add_argument("--no-calibration-reuse", action="store_true")
    args = ap.parse_args()

    home = os.path.expanduser("~")
    bench = os.path.join(home, "bench")
    perf = os.path.join(bench, f"perf-{args.label}.log")
    open(perf, "w").close()
    env = dict(AGENTVIEW_PERF_LOG=perf, AGENTVIEW_BENCH_NO_REFRESH="1", CODEX_HOME="/Users/m/.codex",
               CLAUDE_CONFIG_DIR="/Users/m/.claude", PATH=f"{bench}/bin:" + os.environ["PATH"], HOME=home)
    flags = ["--opencode-bin", f"{bench}/bin/opencode", "--claude-bin", f"{bench}/bin/claude",
             "--codex-bin", f"{bench}/bin/codex", "--include-external", "--include-interactive",
             "--history-limit", "1", "--theme", "dark"]
    for p in ["pi", "cursor", "copilot", "antigravity", "mistral-vibe", "muse", "qwen", "kimi", "omp", "grok",
              "kilo", "openhands", "hermes", "mastracode", "devin"]:
        flags.append("--no-host-" + p)
    command = " ".join([args.binary] + flags)
    t_launch = time.perf_counter()
    tmux = Tmux(args.cols, args.rows, command, env)
    result = dict(label=args.label, binary=args.binary, cols=args.cols, rows=args.rows, queries=args.queries)
    try:
        wait_for(tmux, "describe a task", 120)
        result["startup_s"] = time.perf_counter() - t_launch
        tmux.send("C-g")
        first = time.perf_counter()
        wait_for(tmux, "find session", 30)
        result["picker_open_ms"] = (time.perf_counter() - first) * 1000.0
        settle(tmux, expect="", quiet=1.0, limit=120)
        shown = popup(tmux.screen())
        result["picker_empty_popup_rows"] = shown[0] if shown else None
        result["screen_after_open"] = tmux.screen()
        # First text query on this process pays the cold-cache cost; report it separately.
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
        tmux.send("Escape")
    finally:
        tmux.close()
    # perf-log probe: agentview's own frame cost while the picker was open
    draws = []
    for line in open(perf, errors="replace"):
        m = re.search(r"picker-draw filter=(.*) ms=([0-9.]+)", line)
        if m:
            draws.append(float(m.group(2)))
    result["internal_picker_draw_ms"] = dict(n=len(draws), p50=pct(draws, 50), p95=pct(draws, 95), max=max(draws) if draws else None)
    os.makedirs(args.out, exist_ok=True)
    path = os.path.join(args.out, f"{args.label}.json")
    with open(path, "w") as fh:
        json.dump(result, fh, indent=1)
    shutil.copy(perf, os.path.join(args.out, f"perf-{args.label}.log"))
    s = result["slow_summary"]
    print(json.dumps(dict(label=args.label, path=path, startup_s=round(result["startup_s"], 1),
                          first_key_settle_ms=round(result["first_key_settle_ms"]),
                          isolated_first=result["isolated_first_summary"]["all"], isolated=result["isolated_summary"]["all"],
                          slow_all=s["all"], popup_rows=s["popup_rows"],
                          timeouts=s["timeouts"], internal_draw=result["internal_picker_draw_ms"]), indent=1))


if __name__ == "__main__":
    main()
