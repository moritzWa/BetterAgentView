# Owned one-pass inventory: exact short matched APP proof

## Outcome: FAIL, no full matrix

Exact8efa3ba ownership candidate actually adopts prepared inventory4/4 with atomic EOF, zero rejects, full32metadata/snippet-map/order parity and intended-ID actions intact. It does not pass latency or UI gates in this sample: history-only first305/331ms, initial complete383–1155ms, warm final-key p95193.94ms, nine UI stretches>=16ms/max59.2ms. No sample was discarded.

The same matched c357 baseline is also much slower/jankier than in the prior pair (initialfull350–1037ms, seven UI stretches/max104ms). This is not controlled proof that the ownership change intrinsically regressed performance. Both arms' slowdown is real; host/load cause was not established by this test. No repeat or extra diagnostic was started to chase a preferred result.

New actionable attribution: candidate list control work takes157–775ms versus catalogs0–5.3ms/union0.29–0.38ms. Worker preparation108–207ms is largely merge_and_labels, while base_labels is0.075–0.260ms. These are actual wall costs under this run, not projected benefits or provider-sum user latency.

## Immutable sources and matched harness

Baselinec357e5dcb1a67f6c7d9b95af2c12e6c83e9f5522, candidate8efa3ba0a4fd8abb5773cedc7eae03f84d90d77a (1a23022one-pass labels/sessionmove plus8efa3ba testoraclefix). UI supplied pushedgreenreceipt; fetchedexactcommit and verified fresh picker-ownership-validation.json done/exit0/unchanged4sourcehashes, ONE Rust1.75full1256lib+23main+allnonignoredintegration/doc/strictalltargetsClippy/fmt. Validation embedded in priorityapp-status.json.

Own diagnostic worktree /Users/m/Code/agentview-app-owned, identical surgical observer implementation as baseline. App ownership/fallback and changed terminal paths remain intact; never an old App/terminal body overlay. All five source and harness upload hashes verified before serial release builds. Exact source manifests/hooks/build logs retained. Staging1172fac, runarmed6e6c87c.

Baseline rebuilt SHA256 ba0be8d3c9c85928b2452bcaa6217579e077ae1c8094c6b57f224319ef1eea48 exactly equals priorc357 binary. Candidate SHA256 a0c7eb845994f3c68845ae9eb56fc4366c71fbd44a4cf11dbe3f1c7272ba1402. Both rebuilt and run in this pair; no cached latency baseline.

Eight actual APP cases:two arms/two counterbalanced repeats, reversed query order in repeat2, same84typingkeys/arm at60/90/120ms, rawPTY+pyte160x50, popup23rows. Same full frozen15315eligible inventory/all3real indices/proven history-only targets. Runtime Claude/Codex/OpenCode coverage verified all eight logs. Provider CLI/pathstub and refreshdisabled unchanged. No subset/index mutation/reset/newtargetquery/Space restart or lifecycle change. Heavy queue and bounded independent memory watchdog used.

Initial fresh APP/reader does not mean cold OS/gVisor cache. No flush and no data-holding Space restart; truly cold acceptance is unproven. Warm typing separated below. No artificial user-input hold, no synthetic loading pause, no SQL variants.

## Actual APP wall times

ms from actual query writes. Labels/echo do not count as meaningful history; none in lead history column reflects label-filled top rows. Durations are concurrent APP observations, never sums across providerworkers.

|Arm/repeat/query|Echo|Label|First history top|EOF|Full visible answer|UI busy max|UI>=16 count|
|---|---:|---:|---:|---:|---:|---:|---:|
|baseline/0/lead|5.20|5.20|none|557.20|1037.20|24.60|3|
|baseline/0/archiv lic|61.37|none|873.37|906.37|906.37|73.70|2|
|integrated/0/lead|5.75|5.75|none|946.75|1154.75|50.40|7|
|integrated/0/archiv lic|46.68|none|330.68|330.68|446.68|59.20|2|
|integrated/1/archiv lic|1.62|none|304.62|304.62|382.62|12.00|0|
|integrated/1/lead|1.73|1.73|none|269.73|606.73|12.10|0|
|baseline/1/archiv lic|0.95|none|266.95|266.95|349.95|15.20|0|
|baseline/1/lead|33.58|33.58|none|487.58|487.58|104.00|2|

Candidate initial complete n4 p50=446.68/p95=max1154.75ms. History-only first n2 p50=304.62/p95=max330.68ms and coincides with EOF. Small-n nearest-rank percentiles are not robust production distributions. Per-key worker-current/display/late-target timing in app-owned-analysis.json. Candidate late-ID availability equals atomicEOF; physical navigation is separate.

## Inventory listing, preparation and actual adoption

All four candidates emit successfuladopt; no reject. All four baseline cases also adopt. Submicrosecond swap receipts have coarse clock precision, not guaranteed zero cost. Seed/open UI cost is retained even before the query starts. Worker listing/preparation is not itself UI busy time.

|Candidate case|Seed UI ms|List control ms|Catalog ms|Union ms|List total ms|Prepare ms|Base labels ms|Merge+labels ms|Receive/adopt relative input ms|EOF ms|
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
|r0lead|4.753|774.971|5.259|0.334|785.187|206.830|0.260|206.570|923.75|946.75|
|r0archivlic|1.824|268.279|0.0008|0.285|272.374|108.253|0.075|108.179|320.68|330.68|
|r1archivlic|1.368|226.970|4.214|0.377|233.765|114.455|0.096|114.360|295.62|304.62|
|r1lead|0.708|156.868|4.827|0.301|164.203|153.247|0.081|153.166|261.73|269.73|

Candidate adopt costs1.25µs/166ns/292ns/709ns. Same runtime candidate accepted full12856worker rows into15315inventory. Seed2467 rows occurs56–83ms preinput, included in full UI interval evidence.

Baseline prepare256.91/358.23/194.53/186.34ms, with merge149.80/299.96/122.60/141.69 and labels107.11/58.28/71.93/44.66. Candidate prepare is lower in this small matched sample, but phases/work differ and all are affected by wall scheduling. No claim of stable percentage improvement or causal CPU savings. Listing telemetry is new on candidate, so no matched baselinecontrol breakdown exists. List+prepare is a serial worker path, distinct from concurrently running history providers; it is not used to synthesize a query latency number.

## Warm typing and UI

|Arm|Meaningful typing n|First p50/p95/max ms|Whole-query final n|Final p50/p95/max ms|Coalesced|
|---|---:|---:|---:|---:|---:|
|c357|84|10.27/18.57/32.12|12|76.28/115.03/115.03|0|
|8efa|84|9.03/17.38/31.69|12|76.29/193.94/193.94|0|

Both warmfinalp95 fail<=100ms here. Initial failure independent. All691 observed popup states remain23rows (363baseline/328candidate). Zero literal No matching screens and no loading-frame search-error notice. All typing keys retained, no coalescing.

All >=16ms intervals, including open/seed/loading/draw, follow. None overlaps diagnostic fullmap export. No removal as scheduling noise or baseline contamination; report is observed FAIL rather than a clean causal regression claim.

- app-owned-baseline-r0-lead: 17.8ms, end 1796393063105, diagnostic export overlap=false.
- app-owned-baseline-r0-lead: 24.6ms, end 1796393063237, diagnostic export overlap=false.
- app-owned-baseline-r0-lead: 18.8ms, end 1796393063710, diagnostic export overlap=false.
- app-owned-baseline-r0-archiv_lic: 28.2ms, end 1796393065883, diagnostic export overlap=false.
- app-owned-baseline-r0-archiv_lic: 73.7ms, end 1796393065961, diagnostic export overlap=false.
- app-owned-integrated-r0-lead: 50.4ms, end 1796393071193, diagnostic export overlap=false.
- app-owned-integrated-r0-lead: 19.8ms, end 1796393071286, diagnostic export overlap=false.
- app-owned-integrated-r0-lead: 16.1ms, end 1796393071536, diagnostic export overlap=false.
- app-owned-integrated-r0-lead: 27.4ms, end 1796393071739, diagnostic export overlap=false.
- app-owned-integrated-r0-lead: 23.6ms, end 1796393072308, diagnostic export overlap=false.
- app-owned-integrated-r0-lead: 21.9ms, end 1796393073632, diagnostic export overlap=false.
- app-owned-integrated-r0-lead: 16.3ms, end 1796393073999, diagnostic export overlap=false.
- app-owned-integrated-r0-archiv_lic: 33ms, end 1796393074306, diagnostic export overlap=false.
- app-owned-integrated-r0-archiv_lic: 59.2ms, end 1796393074382, diagnostic export overlap=false.
- app-owned-baseline-r1-lead: 104ms, end 1796393089656, diagnostic export overlap=false.
- app-owned-baseline-r1-lead: 21.6ms, end 1796393089704, diagnostic export overlap=false.

Direct20ms PIDsample max baseline299.42MiB/candidate294.29MiB. VmHWM unavailable, true processpeak unknown. APP/runner and aggregateSpace/watchdog samples retained. The final own-process check found no APP/watchdog remaining. Host/load reason for broad slowdown was not measured or established; do not invent a cause.

## Correctness and selection

All32expected exports present16/query: fullmetadata/distance/partial/timestamp/snippet signatures and complete choice order match across arms/repeats/initial and typing states. lead2510indexed/2506choices, archivlic2204/2169 under unchanged full eligibility. All3providers verified in every runtime log.

Frozen history-only target codex:host:01a23fd5-0b34-7690-9318-f75303ff66d2 remains initially absent, false labelmatch, true historyindexmatch, available at candidateEOF. Candidate physicalpage/render/fencedEnter1178.75/624.73mslead and982.68/914.62msarchivlic includes deliberate bounded navigation, especially position2082. Do not call that backend latency. All8targetrender/Enter and staleEnterrefusal checks pass.

Lead preEOF Down/Up/Down pins2/2 each arm and selectedID stays fixed through adoption/refinement. Candidate history-only first choices arrive at atomicEOF, so earlyloadingpinunexercised2/2, honestlyFAIL not wrong-IDclaim. No inputdelay or scenario faking. Eight APP runs have failure=null; exit1 reflects candidate earlypin check failures, not crashes. Latency/UI also independently fail.

## Scope

Published report/raw/manifests/phaseanalysis with terminalstatus only after push. No extra job, fullmatrix, SQL experiment, install/deploy/merge or cleanup. All full sourceindices/currentbinaries/earlierproofs retained, local:bench-picker2 kept alive. Parent/UI/runtime receive this failed gate and new listcontrol attribution. Next scope/candidate belongs to owners; no speculative rerun.

### Discovery overlap and current-load limitation

Counterbalanced arms share the same real corpus and harness, but external host/discovery concurrency was not frozen or directly timestamped in this pair. No per-discovery overlap ledger exists, so whether another discovery job overlapped any long interval is unknown. Aggregate memory watchdog samples are not proof of equal CPU/I/O scheduling. Broad baseline slowdown prevents a clean intrinsic regression conclusion. All observed stretches remain failures; no unchanged rerun was launched. A controlled matched repeat or metadata-first route requires the parent’s next scope decision.
