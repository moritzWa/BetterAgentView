# Short matched actual APP gate: priority + prepared inventory

## Outcome: FAIL, no migration matrix

Exact candidate 1e6d57306c86f2690e3e1e7df736d85ceb10cf4f removes the observed 1.5-second prime-before-deep tail in this pair. It preserves full recall/order/snippets/actions and UI responsiveness. Initial meaningful history still takes 212–217 ms and initial complete answers 215–300 ms, failing the unchanged <100 ms bars. No production install, merge or full migration matrix was performed.

A concrete next finding: all four candidate cases emit seed/prepare/received but **none emits picker-inventory-adopt**. Inventory still grows incrementally. The prepared O(1) adoption path was not exercised. Existing source has generation/candidates-epoch/snapshot-epoch guards; these logs do not identify which guard rejected it. UI owner received the exact raw paths. No runtime source edit or extra experiment was started.

## Exact setup and provenance

Baseline ab08c27b9ee21506a5e1b834172c77483fad880f. Candidate 1e6d57306c86f2690e3e1e7df736d85ceb10cf4f on fix/picker-async-stable combines prepared Initial 955a3aa, prime priority 42166e6 and origin/main Died-status merge. Owner validation JSON reports done/exit0 with source hashes unchanged before/after one Rust1.75 suite:1252 library+23 main+all nonignored integration/doc, strict all-target Clippy and fmt. That validation is embedded in priorityapp-status.json.

Own diagnostic candidate worktree /Users/m/Code/agentview-app-priority. Same surgical observer port as baseline:50 added/two changed lines over four files, never old App/terminal body overlays. New candidate inventory implementation and phase events preserved. Full source/harness hashes matched inside Space before builds, including picker_search.rs. Both arms rebuilt serially using the heavy queue and bounded memory watchdog. Baseline binary SHA256 2462f94a38b697f693534f7bd45a8101892d43629976ce3279de03934bd387c9 matches the previous ab08 binary exactly. Candidate SHA256 d7cb16d5f9b16668c1b6ed2b7f23e3d18b0d36194919142a5b489fd5d89d6b94. Harness source manifest and patches are published beside raw results (staged at1d2e420, run armed eb344e7).

Eight fresh actual APP/reader/worker cases: two arms/two repeats, baseline→candidate then candidate→baseline, reverse query order on repeat2. Same84 typing keys per arm (168 total),60/90/120ms per key. Raw PTY+pyte160x50,23-row popup. Full frozen real indices,15315 eligible inventory IDs, all three Claude/Codex/OpenCode providers verified in every running log. Refresh disabled and unrelated provider CLI stubs/session-path stub unchanged. No source index mutation/reset, corpus reduction, target requery or Space lifecycle operation.

**Cache scope:** fresh APP/reader is NOT cache-cold. No cache flush or data-holding Space restart was performed. Typing passes are warm; initial cases use shared host/gVisor caches. This pair cannot establish truly cold-cache performance, and its initial failure already blocks acceptance. Two isolated samples per query are not a robust production percentile.

## Actual concurrent APP wall times

Milliseconds from actual query write, two repeat values. Echo is not a search answer. Lead top rows are label matches, not proof of early history.

| Arm/query | Echo | First labels | First meaningful history top | Inventory EOF | Full visible answer |
|---|---:|---:|---:|---:|---:|
| ab08 / lead |76.66,4.22 |76.66,4.22 |label-filled top |702.66,117.22 |2287.66,224.22 |
| candidate / lead |0.61,1.82 |0.61,1.82 |label-filled top |211.61,203.82 |246.61,235.82 |
| ab08 / archiv lic |4.75,2.66 |none |129.75,203.66 |132.75,206.66 |221.75,1665.66 |
| candidate / archiv lic |0.43,2.47 |none |212.43,217.47 |215.43,300.47 |215.43,300.47 |

Candidate archiv lic history appears3/83 ms before EOF but misses <100 ms. Candidate complete n4 nearest-rank p95=max300.47ms. No provider-duration sums were used to infer user-visible time. Baseline variability is retained: one first lead case had three UI stretches and slow EOF, two baseline cases primed before deep; no sample was discarded.

## Inventory phase evidence, including open/seed before input

| Candidate case | Seed UI cost ms | Worker prepare ms | Received relative input ms | Adopt event | EOF ms |
|---|---:|---:|---:|---|---:|
| r0 lead |0.630 |96.119 |83.61 |absent |211.61 |
| r0 archiv lic |0.613 |95.172 |84.43 |absent |215.43 |
| r1 archiv lic |0.458 |108.030 |175.47 |absent |300.47 |
| r1 lead |0.607 |91.818 |81.82 |absent |203.82 |

Seed2467 rows occurs roughly56ms before query input, inside actual open, not excluded from UI checks. Worker prepares15315 rows; received events show12856 fallback rows. Worker preparation is not UI blocking time. NO successful adopt receipt exists, so do not claim an O(1) adoption timing. Exact seed/open/receive/draw raw events and all busy intervals are retained in app-priority-phases.json and perf logs.

Representative r0 archiv lic: worker fast99 ready32.43ms, prepare complete82.43, received84.43, worker full ready206.43, main accepts208.43, first visible history212.43, final/EOF215.43. R1 fast ready47.47, received175.47, worker full214.47, main215.47, firsthistory217.47, EOF300.47. Pending fast history is still not visible before metadata projection; raw event counts do not establish which adoption guard fails.

Candidate has no primed-in receipt blocking the initial deep path. Full worker durations are roughly167–204ms; full-ready input-relative206–241ms. That removes the earlier ~1.5s starvation but does not meet the latency target.

## Warm typing, UI and memory

| Arm | Meaningful typing n | First p50/p95/max ms | Final whole-query n | Final p50/p95/max ms | Coalesced |
|---|---:|---:|---:|---:|---:|
| ab08 |84 |7.50/11.85/12.29 |12 |64.13/80.90/80.90 |0 |
| candidate |84 |7.24/11.56/15.83 |12 |64.52/97.59/97.59 |0 |

Both warm final-key samples pass<=100ms; candidate is slower here than control and close to the bar. Warm success does not rescue initial failure. Per-pass n/p50/p95/max, per-key echo/history/complete timing and all coalescing are in app-priority-analysis.json.

Candidate max UI busy10.2ms, zero>=16ms across seed/open/loading/draw. Four per-run max9.4,10.2,9.8,9.6ms. Baseline r0 lead has43.4/65.4/46.9ms draw stretches, none overlapping diagnostic exports; all retained. Other baseline cases max<=10.1ms. All1021 captured popup states are23 rows (465 baseline,556 candidate), zero literal No matching screens and no loading-frame search-error notices. Observer full-map exports occur outside timed query intervals and overlap attribution is retained.

Direct20ms APP PID sampling: baseline max673.70MiB, candidate326.10MiB. VmHWM unavailable: true peak unknown, no general RAM-benefit claim. Raw direct process samples and aggregate Space/watchdog CSVs retained. No own APP/watchdog process remained in terminal ps check.

## Recall and action safety

All32 expected exports present:16 per query. All full metadata/snippet-map signatures and complete choice orders equal across both arms/repeats/initial and typing visits. lead2510 indexed hits/2506 choices; archiv lic2204/2169, unchanged full frozen eligibility policy. All three runtime providers verified in all eight cases.

History-only target codex:host:01a23fd5-0b34-7690-9318-f75303ff66d2 remains absent initially, not matched by label haystack, present in actual indexed history and final choices. Candidate target availability occurs at EOF203–300ms; actual physical page render/fenced Enter is256.61/250.82ms for lead and1047.43/1120.47ms for archiv lic. The latter includes deliberate bounded navigation to position2082, not search delay. All eight intended-ID target render/Enter and stale Enter refusal checks pass.

Candidate early-loading ID pin passes both lead cases and r1 archiv lic. R0 archiv lic firsthistory→EOF window is only3ms; Down/Up/Down finishes after EOF, so the pre-EOF pin bar is unexercised/FAIL, not an observed wrong-ID action. Candidate pins at19.61ms/17.82ms for lead and248.47ms for r1 archiv lic remain stable through subsequent actual inventory growth/refinement. Baseline lead passes; baseline archiv lic fails pre-EOF exercise both times. No synthetic pause, retiming or weakened acceptance was used.

All eight runs completed without APP exception. Runner exit1 reflects the candidate pre-EOF check failure, not a crash. Raw failure checks preserved. Initial-history/full-answer latency independently fails.

## Scope and follow-up gate

No additional SQL microvariant, migration matrix, install/deploy/merge, Space lifecycle change or cleanup. Full original indices, all previous results/current binaries and this pair retained. Owner fixes belong to runtime/UI owners; this task only staged observers, ran the authorized pair, analyzed and published. Initial history<100ms/full p95<=100ms/UI<16ms and full recall/action requirements remain unchanged. Prepared-adoption rejection and genuine cold-cache coverage remain unproven. Parent must choose the next candidate before another job.
