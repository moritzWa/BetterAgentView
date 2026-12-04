# Semantic prepared-adoption matched APP gate

## Outcome: adoption works; latency gate FAILS

Exact c357e5dcb1a67f6c7d9b95af2c12e6c83e9f5522 now actually adopts prepared inventory in all four cases, with zero rejection receipts and atomic EOF. History-only first answers remain141.72/175.12ms, both at EOF, and initial complete answers183.72–211.68ms. These fail the unchanged first-history<=100ms/full-final p95<=100ms gates. No full migration matrix, install or merge was started.

All32 full metadata/snippet-map and complete order exports match. All intended history-only target render/Enter and stale Enter refusal checks pass. Candidate UI busy max15.2ms, zero>=16ms including seed/open/adopt/draw. Warm final-key p95 passes83.40ms, but does not rescue initial failure. Early-pin history-only scenario is genuinely unavailable before atomic EOF, not manufactured with input delay.

## Exact matched scope

Baseline1e6d57306c86f2690e3e1e7df736d85ceb10cf4f versus candidatec357e5dcb1a67f6c7d9b95af2c12e6c83e9f5522. New own diagnostic worktree /Users/m/Code/agentview-app-adopt, same surgical observer50added/twochanged lines over four files, preserving new App/terminal implementation and explicit rejection/phase events. Source validation receipt embedded in priorityapp-status.json:done/exit0, unchanged four hashes after ONE Rust1.75 full1254lib+23main+all nonignoredintegration/doc/strictalltargetsClippy/fmt pass. Only app.rs runtime changes versus1e6.

Both release binaries rebuilt serially, not cached timing reports. Full source/harness upload hashes verified inside running local:bench-picker2. Baseline SHA256 d7cb16d5f9b16668c1b6ed2b7f23e3d18b0d36194919142a5b489fd5d89d6b94 equals prior1e6 binary. Candidate SHA256 ba0be8d3c9c85928b2452bcaa6217579e077ae1c8094c6b57f224319ef1eea48. Staging1b99f01/run armed8c9eaea, exact source manifests/patches/raw logs published with this report.

Eight actual APP cases, two arms/two counterbalanced repeats, reversed query order onrepeat2. Same84 typing keys per arm/168total at60/90/120ms, raw PTY+pyte160x50, same popup-visible input gate. Full frozen real15315-ID eligible inventory/all three Claude/Codex/OpenCode indices. Runtime provider coverage proven every case. Refresh disabled, unrelated provider CLI stubs and path/session stub unchanged. No corpus cap/reset/index mutation/newtargetscan/SQL experiment/Space lifecycle change. Proven frozen history-only target reused.

Fresh APP/readers are not true cache-cold. No cache flush or Space restart, shared host/gVisor cache remains. Initial cases and warm typing are separated; this test cannot claim cold-cache acceptance. No artificial input hold or synthetic inventory pause.

## Actual APP wall times

Milliseconds from actual query writes; none means absent in top rows, not zero latency. Lead first rows are labels, not history. Provider sums are never used as APP latency.

|Arm/repeat/query|Echo|First label|First history top|EOF|Full visible answer|UI busy max|
|---|---:|---:|---:|---:|---:|---:|
|baseline/0/lead|0.76|0.76|none|286.76|286.76|10.20|
|baseline/0/archiv lic|0.43|none|222.43|225.43|225.43|10.10|
|integrated/0/lead|1.21|1.21|none|84.21|205.21|9.80|
|integrated/0/archiv lic|1.12|none|175.12|175.12|207.12|15.20|
|integrated/1/archiv lic|1.72|none|141.72|141.72|183.72|10.20|
|integrated/1/lead|0.68|0.68|none|80.68|211.68|9.60|
|baseline/1/archiv lic|0.69|none|192.69|195.69|277.69|10.00|
|baseline/1/lead|0.45|0.45|none|273.45|273.45|9.70|

Candidate first-history n2 p50=141.72/p95=max175.12ms. Candidate initial full n4 p50=205.21/p95=max211.68ms. Two isolated observations/query are not robust production percentiles. Per-key echo/label/history/worker-ready/complete/EOF/late-ID times in app-adopt-analysis.json; raw draws retained. Atomic candidate EOF is visible as inventory jumps to all15315 IDs, with target availability at that same EOF.

## Actual adoption and phase costs

All four candidate cases emit picker-inventory-adopt, none picker-inventory-reject. Baseline1e6 has no successful adopt receipts. Reported submicrosecond swaps are coarse clock observations, not a guarantee of zero time. Worker preparation is not UI blocking.

|Candidate case|Seed UI ms|Worker prepare ms|Merge ms|Labels ms|Receive/adopt input-relative ms|Adopt cost|EOF ms|
|---|---:|---:|---:|---:|---:|---:|---:|
|r0 lead|0.424|92.557|56.772|35.785|80.21|708ns|84.21|
|r0 archiv lic|0.411|100.914|54.910|46.004|169.12|0ns reported|175.12|
|r1 archiv lic|0.537|88.505|47.235|41.271|134.72|125ns|141.72|
|r1 lead|0.561|87.559|54.741|32.818|75.68|583ns|80.68|

Seed2467 rows occurs55–58ms BEFORE query input during real open, included in UI evidence. Prepared15315 rows includes all IDs; received fallback12856 rows. Longer history-query metadata arrival is real: receive/adopt134.72/169.12ms, first visible matching history141.72/175.12ms. Successful swap removes incremental inventory tail but does not make worker preparation/arrival or deep search <100ms. Existing phase evidence separates merge and label work; no extra diagnostic or fix was made here. Exact receipts in app-adopt-phases.json and perf-app-adopt-* logs, including events preceding query input.

## Warm typing, UI and memory

|Arm|Meaningful typing n|First p50/p95/max ms|Whole-query final n|Final p50/p95/max ms|Coalesced|
|---|---:|---:|---:|---:|---:|
|1e6 baseline|84|7.60/11.75/13.51|12|63.13/68.19/68.19|0|
|c357 candidate|84|8.44/13.13/16.55|12|64.38/83.40/83.40|0|

Per60/90/120ms pass distributions included in analysis. The16.55ms meaningful-answer wall time is not a UI busy stretch. All candidate UI intervals remain<16ms, max15.2 in r0archivlic; other runs9.8/10.2/9.6ms. Baseline max10.2ms, zero>=16. No intervals hidden or discarded. Expensive map export is explicitly outside query timers; diagnostic overlap checks retained.

All866 observed popup states stay23rows (510control/356candidate). Zero literal No matching screens, no loading-frame search-error notice. No false-empty success inferred from echo.

Direct20ms PID sampling: baseline max318.59MiB, candidate293.97MiB. VmHWM unavailable, true process peak unknown; no general RAM claim. Direct APP/runner samples and aggregate Space/watchdog CSVs retained. Terminal ps check found no own APP/watchdog process left.

## Full recall and intended-ID safety

All32 expected exports present,16/query. Full metadata/distance/partial/timestamp/snippet-map signatures and complete choice order identical across arms/repeats/initial+typing states. lead2510 indexedhits/2506choices and archivlic2204/2169, unchanged frozen eligibility. Three runtime providers verified in all eight logs.

History-only target codex:host:01a23fd5-0b34-7690-9318-f75303ff66d2 is absent initially, false label match, true indexed history match, present in final choices. Candidate first availability equals EOF:84.21/80.68ms lead,175.12/141.72ms archivlic. Physical target page/render+fenced Enter occurs218.21/222.68ms lead and731.12/689.72ms archivlic, the latter includes deliberate bounded navigation to position2082, not backend latency. All eight target actions and stale Enter refusals pass.

Lead pre-EOF Down/Up/Down pins pass2/2 in each arm, stable through inventory adoption/refinement. Candidate archivlic cannot pin while loading because first history choices arrive atomically at EOF; both early-pin checks are unexercised/FAIL, not wrong-ID actions. No synthetic hold or relaxed acceptance. Runner exit1 reflects those failed early-pin checks. All eight APP runs completed with failure=null, not crashes. Initial latency independently fails.

## Publication and scope

All full original indices/current binaries/prior reports preserved. No additional job, cleanup, SQL sweep, migration matrix, install/deploy or merge. UI/runtime owners and parent receive actual adoption proof plus unchanged latency failure. Full matrix stays gated. Any next candidate/run needs owner receipt and authorized scope; no speculative rerun.
