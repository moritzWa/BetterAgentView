#!/usr/bin/env python3
"""tmux-leak-test.py [no-output|none|pause]: does a control-mode client polling capture-pane grow the tmux server's RSS?"""
import os, subprocess, sys, time
mode = sys.argv[1] if len(sys.argv) > 1 else "none"
subprocess.run(["tmux", "kill-server"], stderr=subprocess.DEVNULL); time.sleep(0.3)
subprocess.check_call(["tmux", "-f", "/dev/null", "new-session", "-d", "-s", "t", "-x", "160", "-y", "50", "sh -c 'while :; do printf \"\\033[2J\\033[Hhello %s\\n\" $RANDOM; sleep 0.05; done'"])
p = subprocess.Popen(["tmux", "-C", "attach", "-t", "t"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0)
buf = b""
def cmd(c):
    global buf
    p.stdin.write(c.encode() + b"\n")
    while True:
        while b"\n" not in buf:
            buf += os.read(p.stdout.fileno(), 1 << 20)
        line, buf = buf.split(b"\n", 1)
        if line.startswith(b"%end") or line.startswith(b"%error"):
            return
if mode == "no-output": cmd("refresh-client -f no-output")
if mode == "pause": cmd("refresh-client -f pause-after=1")
def rss():
    pid = subprocess.check_output(["pgrep", "-f", "tmux: server|new-session -d -s t"]).split()[0].decode()
    return int([l for l in open(f"/proc/{pid}/status") if l.startswith("VmRSS")][0].split()[1]) // 1024
t0 = time.time(); n = 0
while time.time() - t0 < 25:
    cmd("capture-pane -p -t t"); n += 1
    if n % 4000 == 0: print(mode, n, "polls", round(time.time() - t0), "s tmux RSS MB", rss(), flush=True)
print(mode, "final", n, "polls, tmux RSS MB", rss())
subprocess.run(["tmux", "kill-server"])
