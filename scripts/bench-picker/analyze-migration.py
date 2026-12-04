#!/usr/bin/env python3
"""analyze-migration.py results/fix-migration-<x>.json : migration timing, resources, typing latency during/after."""
import json, re, sys
f = sys.argv[1]
r = json.load(open(f))
log = f.replace("fix-migration", "perf-fix-migration").replace(".json", ".log")
L = r["launch_wall_ms"]
print("migration wall s:", r["migration_wall_s"], " picker opened at s:", r["picker_opened_ms_after_start"] / 1000)
s = r["samples"]
print("RSS max MB:", round(max(x.get("rss_kb", 0) for x in s) / 1024), " VmHWM max MB:", round(max(x.get("hwm_kb", 0) for x in s) / 1024))
peak = max(sum(v for k, v in x["files"].items() if "v2" in k or ".tmp" in k) for x in s)
print("peak new-file bytes (v2 + tmp) MB:", round(peak / 1e6))
print("final files MB:", {k: round(v / 1e6) for k, v in r["state_after"].items() if "v2" in k and not k.endswith(("-shm", "-wal"))})
for m in r["perf_summary"]["phases"] + r["perf_summary"]["migrated"]:
    print(f"  t+{(m['t_ms']-L)/1000:7.1f}s {m['text'][:110]}")
for k in ("iso_all:during-migration", "iso_all:after-migration", "slow_all:during-migration", "slow_all:after-migration"):
    if k in r:
        a = r[k]["all"]
        print(f"{k}: n={a['n']} p50={a['p50']:.0f} p95={a['p95']:.0f} max={a['max']:.0f} timeouts={r[k]['timeouts']} coalesced={r[k]['coalesced']} heights={r[k]['popup_rows']['distinct']}")
ps = r["perf_summary"]
print("searches served by legacy index:", ps["history_search_legacy"], " by v2:", ps["history_search_v2"])
print("UI busy stretches >=8ms:", ps["busy_ms"], ps["busy_phases"])
print("observed frame heights (0 = no popup in the polled frame):", r["observed_popup_heights"])
big = []
for line in open(log, errors="replace"):
    p = line.split(" ", 3)
    if len(p) > 3 and p[2] == "bench-busy":
        m = re.search(r"ms=([0-9.]+)", line)
        if float(m.group(1)) >= 50:
            big.append((round((int(p[0]) - L) / 1000, 1), float(m.group(1))))
print("busy >= 50 ms (t+s, ms):", big[:40])
