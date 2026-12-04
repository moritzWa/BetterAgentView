#!/usr/bin/env python3
"""reorder3.py PREFIX [results-dir]: top-10 changes between consecutive picker frames of ONE visit of a filter, after the
first frame that shows the answer for that filter. Split by how long ago the last key was sent: < 150 ms ("under the
cursor while typing") or later ("after a pause"). 'reorder' = same ten rows in a different order, else rows replaced.
Isolated and slow-typing phases are timestamped; burst keys are not (frames right after a burst count as pause)."""
import ast, bisect, json, os, re, sys
prefix = sys.argv[1]
d = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "results")
DRAW = re.compile(r'^(\d+) \S+ picker-draw filter=(".*?") ms=([0-9.]+) answers=(".*?") top=(.*)$')
tot = dict(frames=0, typing=0, pause=0, typing_reorder=0, pause_reorder=0, pause_from_empty=0)
ex = []
for p in ("cold", "warm1", "warm2"):
    jf = os.path.join(d, f"{prefix}-{p}.json")
    if not os.path.exists(jf):
        continue
    run = json.load(open(jf))
    keys = sorted(r["t_ms"] for k in ("isolated", "slow", "isolated_first_pass") for r in run.get(k, []))
    prev, seen, lasttop = None, False, None
    for line in open(os.path.join(d, f"perf-{prefix}-{p}.log"), errors="replace"):
        m = DRAW.match(line.rstrip("\n"))
        if not m:
            continue
        ts = int(m.group(1)); filt = ast.literal_eval(m.group(2)).lower(); ans = ast.literal_eval(m.group(4))
        top = m.group(5).split(",") if m.group(5) else []
        if filt != prev:
            prev, seen, lasttop = filt, len(filt.strip()) < 3, None
        if not seen:
            if ans == filt:
                seen, lasttop = True, top
            continue
        tot["frames"] += 1
        if lasttop is not None and top != lasttop:
            i = bisect.bisect_right(keys, ts) - 1
            gap = ts - keys[i] if i >= 0 else 10**9
            kind = "typing" if gap < 150 else "pause"
            tot[kind] += 1
            if sorted(top) == sorted(lasttop):
                tot[kind + "_reorder"] += 1
            if not lasttop:
                tot["pause_from_empty"] += 1
            if len(ex) < 8:
                ex.append((p, filt, kind, gap, lasttop[:3], top[:3]))
        lasttop = top
print(prefix, tot)
for e in ex:
    print("  change:", e)
