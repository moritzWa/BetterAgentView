# Global inventory worker priority diagnostic

**Do not ship the priority change.** On `local:bench-picker2`, lowering only the global inventory worker to nice 10 made the first history answer 28.2 ms faster in the first pair and 22.9 ms slower in the second. Neither demoted run met the 100 ms history or strict 16 ms UI bar. The four fresh runs cannot measure warm-final p95.

Both arms started from exact `ef6abe834e1cc4f3d3eecc17f8d671b7a557d5a7`. The two optimized Linux arm64 builds used the same pure App observer, coarse priority instrumentation, full frozen indices, and native 160×50 raw PTY harness. Each launch pasted `archiv lic` once without a hold gate. Build hashes and staged file hashes are in `results/app-prio-build.json` and `results/app-prio-sources.json`. The global worker was already active during all four first FAST searches. No production source, query, ranking, refresh, or migrations changed.

| Launch order | First history | Final | Peak UI busy | Paste to enqueue start | Enqueue end to receipt start | FAST coordinator wall / own CPU | Codex fetch + streamed rank wall / CPU | OpenCode fetch + streamed rank wall / CPU |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Baseline 0 | 144.8 | 582.8 | 16.6 | 3.51 | 0.09 | 133.6 / 20 | 113.9 / 60 | 86.2 / 50 |
| Global demotion 0 | 116.5 | 401.0 | 23.5 | 2.85 | 0.12 | 109.4 / 20 | 98.4 / 60 | 84.9 / 40 |
| Baseline 1 | 87.5 | 355.9 | 15.7 | 2.43 | 0.06 | 79.2 / 10 | 71.0 / 50 | 46.7 / 40 |
| Global demotion 1 | 110.5 | 408.3 | 16.3 | 0.81 | 0.01 | 101.1 / 0 | 87.1 / 70 | 68.0 / 70 |

Times are milliseconds. Paste time is the harness timestamp immediately before the PTY write, not write completion. Receipt to FAST entry adds 0.02–0.04 ms after the receipt marker ends. Final is the first settled current-query frame, not the earlier inventory EOF. Peak UI busy excludes post-timing map export and shutdown. The longest terminal draw by case was 5.5, 2.6, 1.7, and 2.2 ms. These runs did not reproduce the earlier 83.6 ms paste-to-FAST gap or 28.6 ms terminal draw.

## CPU versus elapsed time

The prior 86.9 ms FAST coordinator span had no thread CPU measurement, so it cannot be split retroactively. Here the coordinator used 0–20 ms of measured own CPU over 79–134 ms of elapsed time. Its remaining wall time includes waiting for concurrent providers and is not evidence of scheduler starvation. Codex finished last in all four cases. Its combined SQLite fetch and streamed ranking used 50–70 ms of CPU, leaving about 17–54 ms of wall time not charged as that thread's CPU. OpenCode in the first baseline closely matched the old 86 ms scale: 86.2 ms elapsed, 50 ms CPU, roughly 36 ms not charged to that thread. The providers overlapped: do not add their elapsed times or subtract their summed CPU from coordinator wall time. PK metadata spans were 0.01–1.17 ms and were not the slow phase.

Both thread CPU and `RUSAGE_THREAD` deltas advanced in 10 ms ticks despite the nominal 1 ns clock resolution. A measured zero can mean sub-tick work. If a sampled CPU delta exceeds elapsed wall time, the remainder is unknown, not negative. The startup-only `/proc/self/task/<tid>/schedstat` probe returned ENOENT in all four processes. Rusage context-switch deltas were zero and do not establish continuous running. These measurements do not split the residual among runnable delay, I/O, lock waits, or other waits. They do not prove priority inversion or PTY backpressure.

## Actual thread identity

| Launch | Main | Picker coordinator | Global inventory | Fresh provider I/O | Maintenance | Warm | Claude / Codex / OpenCode FAST |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Baseline 0 | 11204 | 11212 | 11209 | 11208 | 11210 | 11242 | 11252 / 11253 / 11254 |
| Global demotion 0 | 11280 | 11288 | 11285 | 11284 | 11286 | 11321 | 11326 / 11325 / 11327 |
| Baseline 1 | 11343 | 11351 | 11348 | 11347 | 11349 | 11381 | 11391 / 11392 / 11393 |
| Global demotion 1 | 11406 | 11414 | 11411 | 11410 | 11412 | 11444 | 11454 / 11455 / 11456 |

All shown priority reads reported errno 0 and policy 0 (SCHED_OTHER). Main, coordinator, providers, and fresh I/O were nice 0 in both arms. Maintenance and warm were nice 10 in both arms. The global worker stayed nice 0 in baseline and changed from 0 to 10 on its own TID in each experiment. The earlier nice-10 history-worker sample was maintenance, not interactive search.

## Evidence integrity

- Exactly four launches, all normal exits. All priority dumps followed measurement. Both observers lost zero records; the priority dump had zero unpublished slots.
- Each launch recorded the final enqueue, receipt, first FAST coordinator, three FAST provider fetch/rank and metadata spans, and three DEEP providers. All eight enqueued generations per launch had matching receipt or coalesced-receipt records. Startup identities, frame/draw spans, and inventory work counts matched expectations.
- Four final maps matched the prior valid ef6 export: 2,204 history entries and 2,169 ordered choices, with the same metadata/snippet signature and choice-order hash. Inventory EOF followed fresh completion in all cases. All 28 popup observations were 23 rows, with no false-empty captures. This one-paste run did not separately retest navigation or Enter actions.
- Six DB size/mtime receipts and the hidden registry size/mtime/SHA matched before and after, and matched the previous short run. Guest and host evidence archives were retained. The guest tar's broad glob also included older `app-priority` evidence; that evidence was unchanged and excluded from this analysis. No owned job or app process remained. The Space and prior binaries stayed intact.

Raw records, per-thread rusage deltas, global prepare and catalog spans, frame timings, and validation are in `results/app-prio-*`. No full matrix, merge, installation, or new production change.
