#!/usr/bin/env python3
"""Why do slow-typing keystrokes time out? Runs one query through calibrate + run_slow and prints the diff
between the last frame and the calibrated target of the last key."""
import importlib.util, os, random, sys, time, difflib
spec = importlib.util.spec_from_file_location("b", os.path.expanduser("~/bench-picker/bench.py")); b = importlib.util.module_from_spec(spec); spec.loader.exec_module(b)
class A: pass
a = A(); a.label = "dbg"; a.binary = os.path.expanduser("~/bin-fix/agentview"); a.cols = 160; a.rows = 50; a.seed = 7
tmux, perf, t0, tw = b.launch(a)
try:
    b.wait_for(tmux, "describe a task", 120)
    tmux.send("C-g"); b.wait_for(tmux, "find session", 30); b.settle(tmux, expect="", quiet=1.0, limit=120)
    q = sys.argv[1] if len(sys.argv) > 1 else "lead"
    targets, _ = b.calibrate(tmux, [q])
    rows = b.run_slow(tmux, [q], targets, random.Random(7))
    print([ (r["state"], None if r["latency_ms"] is None else round(r["latency_ms"])) for r in rows])
    last = len(b.steps_for(q)) - 1
    time.sleep(1)
    p = b.popup(tmux.screen())
    tgt = targets[(q, last)]
    print("final rows", p[0], "target rows", tgt[0], "equal", p[1] == tgt[1])
    for l in difflib.unified_diff(tgt[1].split("\n"), p[1].split("\n"), "target", "frame", lineterm="", n=0):
        print(l)
    print("\n".join(tmux.screen()[:30]))
finally:
    tmux.close()
