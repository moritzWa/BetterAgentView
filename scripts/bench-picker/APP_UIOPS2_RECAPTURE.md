# Exact190 coarse UI diagnostic: usable recapture

## Finding

A real slow opening was captured in launch1: **201.215 ms wall / 80 ms quantized UI-thread CPU**. It was not a terminal-draw stall. App::open_restore_picker took **63.598 ms wall / 10 ms CPU**, and picker_inventory_seed took **39.003 ms wall / 30 ms CPU**. The opening frame's terminal.draw took only **0.688 ms**, including ui::render **0.193 ms**.

This localizes substantial elapsed time to popup setup and a genuine seed-copy CPU phase, with a large non-CPU component somewhere in opening. It does NOT identify the exact original64.6 ms interval's cause, distinguish scheduling from blocking, or fully attribute the opening envelope: **97.900 ms wall remains outside the coarse named operations**. No production fix, acceptance result, baseline comparison or claim of a PTY root cause follows from these two launches.

Launch0's opening envelope was16.646 ms, popup-open1.408 ms, seed1.001 ms, and terminal.draw2.207 ms. Both slow and ordinary outcomes are retained.

## Scope and capture integrity

Exactly TWO fresh unheld archiv lic recapture launches, no rebuild. Same already-built exact190 observer binary SHA256 d1a29e32dc142ce92fceb19ced34f10e0fdd812d61ebb46e7bdd099d39813c09. Source190af1f20dd0326439e01b175e9dcec51e42ff3e; releaseopt3, nativeAArch64, debugassertionsfalse. Same complete frozen indices and rawPTY/pyte160x50 setup, CLI/path stubs and refresh-disabled configuration as earlier work. Fresh APP readers, not a cache-cold claim. No SQL, matrix, full suite, production variant, install, merge or Space lifecycle action.

Before recapture, source review confirmed Escape behavior: clear filter, close picker, dismiss any composer, then quit dashboard. Repaired harness sends at most8Escapes150 ms apart, checks waitpid and stops immediately when the process exits. These launches each exited normally with status0 after **3** Escapes (the route did not require the maximum), not the initially predicted4. All shutdown keys occur AFTER the recorded two-second measurement window.

Native Stdout backend is unchanged. No primitive write wrapper, timing, counter or getrusage exists. Coarse boundary stamps only, fixed-size Copy records in an8192-capacity preallocated Vec, no growth when full. No diagnostic serialization or file output while measuring. Compact numeric frame-state records replace the earlier synchronous per-draw JSON observer. Existing production perf logs remain enabled and unchanged.

Launch0/1 recovered337/278 records, **zero dropped records**. Buffer serialized ONCE through256KiB BufWriter from the main-scope Drop guard after dashboard/terminal teardown. Dump started386.379/389.400 ms after measurement ended and took **0.366/1.173 ms**, outside all search timing. No per-frame dump or flush. Repaired runner and job hashes verified inside Space before launch; source manifest and original build provenance preserved.

## Opening operation timeline

Times below are relative to the actual query paste. Popup key is sent earlier; the query is pasted as soon as the harness observes the popup, without an artificial backend hold. Parent spans are not added to their nested children.

| Operation | Launch0 wall / CPU ms | Launch1 wall / CPU ms | Launch1 start relative to query |
|---|---:|---:|---:|
| Opening busy envelope |16.646 /0|201.215 /80|-210.009 ms|
| App::open_restore_picker |1.408 /0|63.598 /10|-171.744 ms|
| picker_inventory_seed, including its production log |1.001 /0|39.003 /30|-102.451 ms|
| search-project in this opening envelope |0.084 /0|0.008 /0|-9.548 ms|
| Whole opening frame |3.551 /0|0.707 /0|-9.503 ms|
| terminal.draw, nested in frame |2.207 /0|0.688 /0|-9.499 ms|
| ui::render, nested in draw |0.194 /0|0.193 /0|-9.464 ms|
| Uninstrumented envelope remainder (wall) |10.603|97.900|Several gaps|

Launch1 popup-open ends at query−108.146 ms; seed ends at−63.448 ms; opening envelope ends at−8.794 ms. In particular, this is NOT an exact reproduction of the old input−48.56..+16.04 ms interval. Ctrl+G-to-query-write was55.811 ms in launch0 and213.198 ms in launch1, so measuring only latency after query would hide the slow popup.

The production seed log reports **37.194 ms** before its final perf write in launch1, versus the complete function boundary39.003 ms. Thus most of that function's elapsed interval precedes the logging tail and includes the actual container clones; the CPU boundary charges30 ms at native quantization. The seed contains2467 rows. This is not the later89-hit metadata lookup.

The201.215/80 envelope has roughly121 ms more wall than charged threadCPU. Popup-open63.598/10 has roughly54 ms excess wall. This is evidence of substantial non-CPU elapsed time at coarse resolution, not proof of a specific descheduling event, mutex, syscall, page fault, perf-log lock or blocking operation. No scheduler/blocking trace was collected. CPU residual40 ms is only subtraction of rounded parent/child counters and is not a separately measured function.

A concurrent production warm-worker log says246MB read-ahead/210.029 ms in launch1 and0MB/1.175 ms in launch0. This is context only. Temporal overlap is NOT sufficient to name it as the cause or justify a variant.

## Draw versus render, bounded conclusions

Across the actual measurement window, launch0/1 maximum terminal.draw was **2.207/2.912 ms**; ui::render max **0.404/0.472 ms**; whole-frame max **7.632/5.917 ms**. Adoption max **0.055/0.029 ms** and search projection max **1.498/1.224 ms**. The largest measured opening work is therefore outside terminal.draw in launch1.

Whole-frame includes selection settlement, draw, title and native-note work, but not all earlier snapshot/event handling or the publisher after its scope. terminal.draw−render is only an aggregate ratatui/backend remainder. We intentionally did NOT instrument primitive writes, flushes, ioctl/autoresize or buffer diff, so none of these can be separately blamed or timed from this build. Their total time was bounded by the measured small draw in this captured slow opening.

Reported clock resolution remains1ns; observed positive boundaryCPU increments are **10 ms**. A printed0 ms means unresolved subquantum CPU, NOT no CPU; CPU may exceed a short span's wall because of coarse accounting. Do not sum overlapping parent/child CPU records or treat sub10 ms attribution as precise. Boundary observer overhead has no matched uninstrumented control; its structure is now bounded operations, not thousands of per-write probes.

## Actual search and physical screens (diagnostic only)

| Event | Launch0 query-relative ms | Launch1 query-relative ms |
|---|---:|---:|
| Current-query indexed99 frame after draw |128.681|46.229|
| First captured physical history rows/snippets |135.98|53.01|
| First complete indexed2204, inventoryEOF frame |421.743|304.634|

These are not acceptance/baseline results. The compact state records prove current query/generation and matching history count but do not export every title/snippet/selectedID; physical screens corroborate real stored history rows and snippets. Firstcurrent99 frames still have loading=true/complete=false. Final frames have loading=false/complete=true and15315 candidates. The first physical settled history screen may precede authoritative inventoryEOF; it is not a completeness signal.

Actual metadata phases remain submillisecond: launch0 **89probes/89hydrated,0.686 ms**; launch1 **89/89,0.407 ms**. The combined FAST99 includes10OpenCode hits, not99catalogprobes. Three provider runtimes verified in both logs. Concurrent provider durations are not added as user latency.

All captured popup heights23rows; zero literal No matching screen. Early query frames visibly say Loading saved sessions rather than claiming no answer. No new fullmap/ordering/action/migration matrix was run. Earlier32-map parity/action evidence and104ms/history65ms/UI failures remain unchanged and are not superseded by these diagnostic observations.

## External observation and shutdown

Unchanged250ms read-only external CPU/load observer: max per-read8.416/6.372 ms. AppRSS sampled about20ms:254.73/273.34 MiB, sampled maxima not guaranteed true peaks. Full observation windows, unavailable-pressure/cgroup fields and all outliers retained. No process-level causality inferred from these samples.

Post-measurement exit envelopes include82.551 ms/10CPU and76.662 ms/0CPU while normal shutdown proceeds. These are retained in raw evidence but are explicitly outside the two-second measured window, not silently dropped as noise.

All6 indexsize+mtime receipts unchanged before/after, same binary hash unchanged. Own APP, reader/sampler threads, job and watchdog processes ended. The only matching codexstubprocesspid3295 has elapsed35766seconds and predates this job; untouched. Space, indices, current binaries and all old evidence preserved. No monitor or background job remains for this diagnostic.

## Evidence

- results/app-uiops2exit-unheld-archiv_lic-r0/r1-boundaries.json: original fixed-size boundary records dumped after exit.
- results/app-uiops2exit-unheld-archiv_lic-r0/r1.json: input/popup/measurement/exit timestamps, physical screens, samples, dump receipts.
- results/app-uiops2exit-unheld-archiv_lic-r0/r1-dump.json: dump timing, record loss, native clock resolution.
- results/perf-app-uiops2exit-*.log: unchanged production phase logs.
- results/app-uiops2exit-analysis.json: mapped operation intervals, all envelopes and flags.
- results/app-uiops2exit-index-receipt.json: samebinary/no-build/frozen-index receipt.
- app-uiops2-hooks.patch, bench_uiops2.rs, results/app-uiops2-sources.json: corrected observer provenance.
- APP_UIOPS_INVALID.md and APP_UIOPS2.md: intrusive observer and failed initial exits remain preserved.

**Concrete remaining barrier:** coarse boundaries establish a slow popup function, CPU-heavy seed copying and substantial non-CPU elapsed time, but leave97.9 ms of the reproduced opening unattributed and do not distinguish blocking from descheduling. They cannot retrospectively explain the original64.6 ms interval. No further launch/build or production edit was started.
