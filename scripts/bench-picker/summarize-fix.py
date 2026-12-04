#!/usr/bin/env python3
"""Before/after markdown: summarize-fix.py [results-dir]. Needs baseline-* and fix-{cold,warm1,warm2}.json;
adds fix-migration-*.json and fix-firstkey-*.json rows when present."""
import glob, json, os, sys

d = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "results")


def load(label):
    out = {}
    for p in ("cold", "warm1", "warm2"):
        f = os.path.join(d, f"{label}-{p}.json")
        if os.path.exists(f):
            out[p] = json.load(open(f))
    return out


def pct(v, p):
    v = sorted(x for x in v if x is not None)
    if not v:
        return None
    k = (len(v) - 1) * p / 100
    lo = int(k)
    hi = min(lo + 1, len(v) - 1)
    return v[lo] + (v[hi] - v[lo]) * (k - lo)


def cell(vals):
    vals = [x for x in vals if x is not None]
    if not vals:
        return "-"
    return f"{pct(vals,50):.0f} / {pct(vals,95):.0f} / {max(vals):.0f}"


def lat(runs, key, passes=None):
    return [r["latency_ms"] for p, run in runs.items() if passes is None or p in passes for r in run[key]]


def coalesced(runs):
    rows = [r for run in runs.values() for r in run["slow"]]
    return 100.0 * sum(1 for r in rows if r.get("coalesced")) / max(1, len(rows))


def heights(runs):
    s = set()
    for run in runs.values():
        for key in ("isolated", "slow"):
            s |= {r["popup_rows"] for r in run[key]}
    return sorted(s)


def changes(runs):
    n = 0
    for run in runs.values():
        h = [r["popup_rows"] for r in run["slow"]]
        n += sum(1 for a, b in zip(h, h[1:]) if a != b)
    return n


def burst(runs):
    return [b["latency_ms"] for run in runs.values() for b in run["burst"]]


base, fix = load("baseline"), load("fix")
print("| metric (ms, p50 / p95 / max) | baseline main 9ae9528 | fix b5abff5 |\n|---|---|---|")
rows = [
    ("isolated keystroke, all passes", lat(base, "isolated"), lat(fix, "isolated")),
    ("isolated keystroke, warm passes", lat(base, "isolated", ("warm1", "warm2")), lat(fix, "isolated", ("warm1", "warm2"))),
    ("slow typing 60-120 ms/key, all passes", lat(base, "slow"), lat(fix, "slow")),
    ("slow typing, warm passes", lat(base, "slow", ("warm1", "warm2")), lat(fix, "slow", ("warm1", "warm2"))),
    ("burst (whole string, ms to final frame)", burst(base), burst(fix)),
]
for name, a, b in rows:
    print(f"| {name} | {cell(a)} | {cell(b)} |")
print(f"| slow typing: coalesced keystrokes | {coalesced(base):.0f}% | {coalesced(fix):.0f}% |")
print(f"| popup rows seen per keystroke (distinct) | {heights(base)} | {heights(fix)} |")
print(f"| popup height changes in slow typing | {changes(base)} | {changes(fix)} |")
for label, runs in (("baseline", base), ("fix", fix)):
    for p, run in runs.items():
        o = run.get("observed_popup_heights")
        dr = run["internal_picker_draw_ms"]
        print(f"<!-- {label} {p}: observed frame heights {o}; picker-draw p50 {dr['p50']} p95 {dr['p95']} max {dr['max']} -->")
print()
print("Per pass (isolated p50/p95/max | slow p50/p95/max | slow coalesced):\n")
print("| pass | baseline isolated | fix isolated | baseline slow | fix slow | fix coalesced | fix draw p95/max |\n|---|---|---|---|---|---|---|")
for p in ("cold", "warm1", "warm2"):
    if p in fix and p in base:
        fs = fix[p]["slow"]
        co = 100.0 * sum(1 for r in fs if r.get("coalesced")) / max(1, len(fs))
        dr = fix[p]["internal_picker_draw_ms"]
        print(f"| {p} | {cell(lat({p: base[p]}, 'isolated'))} | {cell(lat({p: fix[p]}, 'isolated'))} | "
              f"{cell(lat({p: base[p]}, 'slow'))} | {cell(lat({p: fix[p]}, 'slow'))} | {co:.0f}% | {dr['p95']:.1f} / {dr['max']:.1f} |")
print()
for f in sorted(glob.glob(os.path.join(d, "fix-migration-*.json"))):
    r = json.load(open(f))
    print(f"**{os.path.basename(f)}**: migration wall {r.get('migration_wall_s')} s")
    for key in ("iso_all:during-migration", "iso_all:after-migration", "slow_all:during-migration", "slow_all:after-migration"):
        if key in r:
            s = r[key]["all"]
            print(f"- {key}: n={s['n']} p50 {s['p50']:.0f} p95 {s['p95']:.0f} max {s['max']:.0f}; timeouts {r[key]['timeouts']}; "
                  f"coalesced {r[key]['coalesced']}; popup heights {r[key]['popup_rows']['distinct']}")
print()
for f in sorted(glob.glob(os.path.join(d, "fix-firstkey-*.json"))):
    r = json.load(open(f))
    keys = " ".join(f"{k['key']}:{k['latency_ms']:.0f}" for k in r["first_keys"])
    print(f"- {os.path.basename(f)} (open delay {r['open_delay_s']} s): {keys}")
