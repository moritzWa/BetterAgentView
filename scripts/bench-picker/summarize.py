#!/usr/bin/env python3
"""Markdown summary of results/<label>-{cold,warm1,warm2}.json:  summarize.py baseline [results-dir]"""
import json, os, sys

label = sys.argv[1] if len(sys.argv) > 1 else "baseline"
d = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "results")
passes = {p: json.load(open(os.path.join(d, f"{label}-{p}.json"))) for p in ("cold", "warm1", "warm2")}


def pct(v, p):
    v = sorted(x for x in v if x is not None)
    if not v:
        return None
    k = (len(v) - 1) * p / 100
    lo = int(k)
    hi = min(lo + 1, len(v) - 1)
    return v[lo] + (v[hi] - v[lo]) * (k - lo)


def row(name, vals):
    vals = [x for x in vals if x is not None]
    return f"| {name} | {len(vals)} | {pct(vals,50):.0f} | {pct(vals,95):.0f} | {max(vals):.0f} |"


def table(title, key, extra=None):
    print(f"### {title}\n")
    print("| pass | keystrokes | p50 ms | p95 ms | max ms |\n|---|---|---|---|---|")
    allv = []
    for p, r in passes.items():
        v = [x["latency_ms"] for x in r[key]]
        allv += v
        print(row(p, v))
    print(row("**all passes**", allv))
    print()
    print("| query | keystrokes | p50 ms | p95 ms | max ms |\n|---|---|---|---|---|")
    for q in passes["cold"]["queries"]:
        print(row(q, [x["latency_ms"] for r in passes.values() for x in r[key] if x["query"] == q]))
    for kind in ("type", "backspace"):
        print(row(f"(all {kind} keys)", [x["latency_ms"] for r in passes.values() for x in r[key] if x["kind"] == kind]))
    print()


table("Isolated keystrokes (one key, wait until quiet, next key)", "isolated")
table("First isolated pass of each run (includes cold index pages)", "isolated_first_pass")
table("Realistic typing, 60-120 ms between keys (includes queueing behind a busy UI)", "slow")
print("### Burst (whole string in one write), ms to final frame\n")
print("| query | mode | cold | warm1 | warm2 |\n|---|---|---|---|---|")
for i, b in enumerate(passes["cold"]["burst"]):
    cells = [passes[p]["burst"][i]["latency_ms"] for p in passes]
    print(f"| {b['query']} | {b['mode']} | " + " | ".join("-" if c is None else f"{c:.0f}" for c in cells) + " |")
print("\n### Popup height (rows of the picker box) per filter state\n")
r = passes["cold"]
print("| query | heights while typing -> after each backspace |\n|---|---|")
for q in r["queries"]:
    rows = [x["popup_rows"] for x in r["isolated_first_pass"] if x["query"] == q]
    print(f"| {q} | {' '.join(str(x) for x in rows)} |")
s = r["slow_summary"]["popup_rows"]
print(f"\nDistinct heights {s['distinct']}; {s['changes']} height changes over {s['keystrokes']} keystrokes per pass "
      f"(min {s['min']}, max {s['max']}). Empty-filter popup: {r['picker_empty_popup_rows']} rows.\n")
print("### agentview's own picker frame cost (perf log `picker-draw`)\n")
print("| pass | frames | p50 ms | p95 ms | max ms |\n|---|---|---|---|---|")
for p, r in passes.items():
    i = r["internal_picker_draw_ms"]
    print(f"| {p} | {i['n']} | {i['p50']:.1f} | {i['p95']:.1f} | {i['max']:.1f} |")
