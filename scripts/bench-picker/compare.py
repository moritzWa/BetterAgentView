#!/usr/bin/env python3
"""compare.py BASE_LABEL FIX_LABEL [results-dir] : markdown before/after from <label>-{cold,warm1,warm2}.json + perf logs."""
import json, os, re, sys, collections
b, f = sys.argv[1], sys.argv[2]
d = sys.argv[3] if len(sys.argv) > 3 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "results")
P = ("cold", "warm1", "warm2")
def load(l): return {p: json.load(open(os.path.join(d, f"{l}-{p}.json"))) for p in P if os.path.exists(os.path.join(d, f"{l}-{p}.json"))}
def pct(v, p):
    v = sorted(x for x in v if x is not None)
    if not v: return None
    k = (len(v) - 1) * p / 100; lo = int(k); hi = min(lo + 1, len(v) - 1)
    return v[lo] + (v[hi] - v[lo]) * (k - lo)
def cell(v):
    v = [x for x in v if x is not None]
    return "-" if not v else f"{pct(v,50):.0f} / {pct(v,95):.0f} / {max(v):.0f}"
def lat(runs, key, passes=P): return [r["latency_ms"] for p, run in runs.items() if p in passes for r in run[key]]
def burst(runs, passes=P): return [x["latency_ms"] for p, run in runs.items() if p in passes for x in run["burst"]]
def coal(runs, passes=P):
    rows = [r for p, run in runs.items() if p in passes for r in run["slow"]]
    return 100.0 * sum(1 for r in rows if r.get("coalesced")) / max(1, len(rows)), sum(1 for r in rows if r["latency_ms"] is None)
def heights(runs):
    s = set(); ch = 0
    for run in runs.values():
        s |= {r["popup_rows"] for k in ("isolated", "slow") for r in run[k]}
        h = [r["popup_rows"] for r in run["slow"]]; ch += sum(1 for x, y in zip(h, h[1:]) if x != y)
    return sorted(s), ch
def dur(t):
    m = re.match(r"([0-9.]+)(ns|µs|us|ms|s)$", t)
    return float(m.group(1)) * {"ns": 1e-6, "µs": 1e-3, "us": 1e-3, "ms": 1.0, "s": 1000.0}[m.group(2)] if m else None
def perf(label):
    out = collections.defaultdict(list); busy = []
    for p in P:
        fn = os.path.join(d, f"perf-{label}-{p}.log")
        if not os.path.exists(fn): continue
        lines = open(fn, errors="replace").read().splitlines()
        for i, l in enumerate(lines):
            q = l.split(" ", 3)
            if len(q) < 4: continue
            n, rest = q[2], q[3]
            if n == "picker-choices":
                m = re.search(r" in (\S+)$", rest); out["choices"].append(dur(m.group(1)))
            elif n == "picker-draw":
                out["draw"].append(float(re.search(r"ms=([0-9.]+)", rest).group(1)))
            elif n == "bench-set-index" and rest.startswith("total_ms"):
                out["set_index"].append(float(re.search(r"total_ms=([0-9.]+)", rest).group(1)))
            elif n == "bench-busy":
                m = re.search(r"ms=([0-9.]+) last_phase=(\S+)", rest); ms = float(m.group(1))
                ctx = " ".join(x.split(" ", 3)[2] for x in lines[max(0, i - 8):i] if len(x.split(" ", 3)) > 2)
                busy.append((ms, m.group(2), ctx))
            elif n == "picker-search":
                m = re.search(r'"(.*?)" (first answer|answered) in (\S+):', rest)
                if m: out["ans_" + ("first" if m.group(2) == "first answer" else "final")].append((len(m.group(1)), dur(m.group(3))))
    return out, busy
def row(label, name, runs, fn):
    print(f"| {name} | {fn(runs[0])} | {fn(runs[1])} |")
B, F = load(b), load(f)
print(f"| metric (ms, p50 / p95 / max) | {b} | {f} |\n|---|---|---|")
W = ("warm1", "warm2")
for name, fn in [
    ("isolated key to final frame, all passes", lambda r: cell(lat(r, "isolated"))),
    ("isolated, warm passes", lambda r: cell(lat(r, "isolated", W))),
    ("slow typing 60-120 ms/key, all", lambda r: cell(lat(r, "slow"))),
    ("slow typing, warm", lambda r: cell(lat(r, "slow", W))),
    ("slow typing coalesced % (timeouts)", lambda r: "%.0f%% (%d)" % coal(r)),
    ("burst final frame, all", lambda r: cell(burst(r))),
    ("burst final frame, warm", lambda r: cell(burst(r, W))),
    ("popup rows seen / changes in slow typing", lambda r: "%s / %d" % heights(r)),
]:
    print(f"| {name} | {fn(B)} | {fn(F)} |")
print("\nPer pass, isolated | slow | burst (p50/p95/max):\n")
print("| pass | base isolated | fix isolated | base slow | fix slow | base burst | fix burst |\n|---|---|---|---|---|---|---|")
for p in P:
    if p in B and p in F:
        print(f"| {p} | {cell(lat(B,'isolated',(p,)))} | {cell(lat(F,'isolated',(p,)))} | {cell(lat(B,'slow',(p,)))} | {cell(lat(F,'slow',(p,)))} | {cell(burst(B,(p,)))} | {cell(burst(F,(p,)))} |")
print("\nUI-thread costs from the perf log (all passes):\n")
print("| cost | " + b + " | " + f + " |\n|---|---|---|")
pb, bb = perf(b); pf, bf = perf(f)
def st(v):
    v = [x for x in v if x is not None]
    return "-" if not v else f"n={len(v)} p50 {pct(v,50):.1f} p95 {pct(v,95):.1f} max {max(v):.1f}"
for key, name in [("draw", "picker frame draw"), ("choices", "compute_choice_order (picker-choices)"), ("set_index", "set_history_index total")]:
    print(f"| {name} | {st(pb[key])} | {st(pf[key])} |")
def bs(busy, lim): return f"{sum(1 for x in busy if x[0] >= lim)}"
for lim in (16, 50, 100, 500):
    print(f"| UI loop stretches >= {lim} ms | {bs(bb,lim)} | {bs(bf,lim)} |")
print("\nFinal-answer latency of the worker search by needle length (ms, p50 / max):\n")
print("| len | " + b + " first | " + b + " final | " + f + " first | " + f + " final |\n|---|---|---|---|---|")
for n in range(3, 9):
    def g(p, k):
        v = [x[1] for x in p["ans_" + k] if x[0] == n and x[1] is not None]
        return "-" if not v else f"{pct(v,50):.0f} / {max(v):.0f}"
    print(f"| {n} | {g(pb,'first')} | {g(pb,'final')} | {g(pf,'first')} | {g(pf,'final')} |")
print("\nUI stretches >= 16 ms by preceding event (fix):")
c = collections.Counter(); big = sorted(bf, reverse=True)[:12]
for ms, ph, ctx in bf:
    if ms >= 16:
        key = "set-index" if "bench-set-index" in ctx else "choices" if "picker-choices" in ctx else "search" if "picker-search" in ctx else "other"
        c[key] += 1
print(dict(c)); print("worst 12:", [(round(m), ph) for m, ph, _ in big])
