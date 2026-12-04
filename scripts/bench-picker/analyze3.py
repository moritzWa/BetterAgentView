#!/usr/bin/env python3
"""analyze3.py LABEL-PREFIX [results-dir] : first-answer latency (key -> first draw that shows results for THAT query),
final-frame latency, reorders under the cursor, peak RSS. Reads <prefix>-{cold,warm1,warm2}.json + perf-<prefix>-*.log
(needs the picker-draw line with answers= and top=, from the fix3 bench hook)."""
import ast, collections, json, os, re, sys
prefix = sys.argv[1]
d = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "results")

def pct(v, p):
    v = sorted(x for x in v if x is not None)
    if not v: return None
    k = (len(v) - 1) * p / 100; lo = int(k); hi = min(lo + 1, len(v) - 1)
    return v[lo] + (v[hi] - v[lo]) * (k - lo)

def cell(v):
    v = [x for x in v if x is not None]
    return "-" if not v else f"{pct(v,50):.0f} / {pct(v,95):.0f} / {max(v):.0f} (n={len(v)})"

DRAW = re.compile(r'^(\d+) \S+ picker-draw filter=(".*?") ms=([0-9.]+) answers=(".*?") top=(.*)$')
def draws(path):
    out = []
    if not os.path.exists(path): return out
    for line in open(path, errors="replace"):
        m = DRAW.match(line.rstrip("\n"))
        if not m: continue
        try:
            filt, ans = ast.literal_eval(m.group(2)), ast.literal_eval(m.group(4))
        except Exception:
            continue
        out.append((int(m.group(1)), filt.lower(), ans, m.group(5).split(",") if m.group(5) else []))
    return out

def first_answer(dr, t0, state):
    for ts, filt, ans, _ in dr:
        if ts < t0: continue
        if filt != state: continue
        if len(state.strip()) < 3 or ans == state: return ts - t0
    return None

def key_rows(run):
    rows = []
    for k in ("isolated", "slow", "first_keys", "iso_all", "slow_all"):
        for r in run.get(k, []):
            if "t_ms" in r: rows.append((k, r))
    return rows

def analyze(label_or_files):
    res = collections.defaultdict(list)
    reorder = collections.Counter(); rss = []
    for tag, jf, lf in label_or_files:
        if not os.path.exists(os.path.join(d, jf)): continue
        run = json.load(open(os.path.join(d, jf)))
        dr = draws(os.path.join(d, lf))
        # the run's slow keys are sent every 60-120 ms: a key whose own answer frame came after the NEXT key
        # was sent was coalesced (its frame never showed on its own)
        by_t = sorted((r["t_ms"], r["state"], r.get("query")) for k, r in key_rows(run) if k in ("slow", "slow_all"))
        for kind, r in key_rows(run):
            fa = first_answer(dr, r["t_ms"], r["state"])
            if kind in ("slow", "slow_all"):
                nxt = [t for t, st, q in by_t if t > r["t_ms"]]
                limit = (nxt[0] - r["t_ms"]) if nxt else None
                res["slow_first"].append(fa)
                res["slow_own_frame"].append(1 if (fa is not None and (limit is None or fa <= limit)) else 0)
                if r["latency_ms"] is not None: res["slow_final"].append(r["latency_ms"])
            elif kind in ("isolated", "iso_all"):
                res["iso_first"].append(fa)
                if r["latency_ms"] is not None: res["iso_final"].append(r["latency_ms"])
            elif kind == "first_keys":
                res["firstkeys"].append((r["state"], None if fa is None else round(fa), round(r["latency_ms"])))
        # reorders: after the first answer of a filter, count top-10 changes between consecutive draws with the same filter
        last = {}; answered = set(); frames = 0
        for ts, filt, ans, top in dr:
            if len(filt.strip()) >= 3 and ans == filt: answered.add(filt)
            elif len(filt.strip()) >= 3: continue
            if filt in answered or len(filt.strip()) < 3:
                if filt in last:
                    frames += 1
                    if top != last[filt]:
                        reorder["changed"] += 1
                        reorder["reordered" if sorted(top) == sorted(last[filt]) else "set_changed"] += 1
                last[filt] = top
        reorder["frames"] += frames
        rss += [x["rss_kb"] for x in run.get("rss_samples", []) if x.get("rss_kb")] + [x["rss_kb"] for x in run.get("samples", []) if x.get("rss_kb")]
    return res, reorder, rss

passes = [(p, f"{prefix}-{p}.json", f"perf-{prefix}-{p}.log") for p in ("cold", "warm1", "warm2")]
for name, subset in (("all passes", passes), ("warm passes", passes[1:])):
    res, reorder, rss = analyze(subset)
    own = res["slow_own_frame"]
    print(f"**{name}** ({prefix})")
    print(f"- isolated key -> FIRST answer frame (ms p50/p95/max): {cell(res['iso_first'])}; key -> final frame: {cell(res['iso_final'])}")
    print(f"- slow typing key -> first answer: {cell(res['slow_first'])}; key -> final frame: {cell(res['slow_final'])}")
    print(f"- slow typing keys whose own answer frame appeared before the next key: {100*sum(own)/max(1,len(own)):.0f}% (coalesced/skipped {100-100*sum(own)/max(1,len(own)):.0f}%), n={len(own)}")
    print(f"- top-10 changes between consecutive frames after the first answer: {reorder['changed']} of {reorder['frames']} frames ({reorder['reordered']} same rows reordered, {reorder['set_changed']} rows replaced)")
    if rss: print(f"- app RSS sampled: max {max(rss)/1024:.0f} MB")
for p, jf, lf in passes:
    run = json.load(open(os.path.join(d, jf))) if os.path.exists(os.path.join(d, jf)) else None
res, _, _ = analyze(passes)
