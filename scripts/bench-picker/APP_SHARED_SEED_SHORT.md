# Shared-row seed: reliable matched SHORT8

## Outcome: seed capture faster; short latency gates FAIL

Exact190af1f versus ef6abe8, same read-only observer and full frozen indices. The candidate's measured seed capture was **0.026–0.116 ms**, versus **0.988–3.618 ms** for190 across four openings per arm. This supports the sampled thin-seed wall-time improvement, not a CPU-allocation count or a claim that the original30 ms CPU spike always recurs.

The candidate is **not accepted**:
- Unheld archiv lic first meaningful history: **177.419 ms**, failing100 ms.
- Unheld whole-query warm-final p95: **133.626 ms**, failing100 ms (6 final queries).
- Unheld maximum non-export UI busy interval: **57.635 ms**, failing16 ms.

All32 complete metadata/snippet-map and canonical-order signatures match. Every final exactID action and staleEnter refusal passes. Selection has zero observed ID drift through authoritative EOF. Held proper FAST metadata plus exactID Enter passes4/4, including lead at its legitimate lower-ranked ordinal12. No full matrix, production fix, merge or installation followed.

## Exact sources, validation and build provenance

Baseline190af1f20dd0326439e01b175e9dcec51e42ff3e. Candidateef6abe834e1cc4f3d3eecc17f8d671b7a557d5a7 fetched from pushed origin/fix/picker-async-stable. Candidate receipt verified before building: Rust1.75,1275lib+23CLI+all nonignored integration/doc tests, strict all-target Clippy/fmt, exit0. All4 production hashes identical before/after that validation; candidate App hash f774b56bab4d99db1b6336929af20c24c8cce66c2b6e836cd07034577a926966. Receipt and log are committed under app-arc-candidate-green*.

Both instrumented builds are nativeAArch64, Rust1.98.1, opt-level3, debugassertionsfalse, debuginfo0, not test-profile builds. ELF machine verified with readelf. Binary hashes:
-190:75ce611ec590f8f28b9b55ff4d2c5e31a2a5171e2256553ce450a1f0d5a1b10f.
-ef6:08d9d4e457c438d15a8c4ca7e52b9beae8914f1605315e653a8d2c2e3254961a.

The production candidate remained frozen. Only isolated observer/fence/no-refresh/index-force code was added. Both arms have identical terminal observers and the same boundary module. The UI owner independently reviewed the actual helper bytes SHA256dddbb156dfd2e6fa6f8854c7d1905bb187b46db520af9c532dbe96fcf0a5ce97, including recursive call paths. Static review is recorded separately from these runtime results.

## Scope and observer integrity

Exactly4held and4unheld cases in the valid batch. Held order190→ef6, querieslead→archiv lic; unheld orderef6→190, queriesarchiv lic→lead. One fresh APP/query/arm/condition, not repeated samples or a robust per-query p95. Same60/90/120 ms per-key visits,42typing keys per arm/condition,168total, no coalesced meaningful-key frames.32exports,16perquery. Same rawPTY+pyte160x50 and23rowpopup,15315 eligible candidates,673318 frozen indexed documents and3 provider runtimes. CLI/path stubs, history-limit1 discovery fixture, refresh disabled, no migration/backfill. Fresh reader is NOT cache-cold; no cache flush or corpus reduction.

No primitive I/O timer/counter, per-row clock, hot JSON, per-frame file write or flush. Boundary records use a capped preallocated vector. Live numeric frames use fixed append-only shared-memory slots and acquire/release counters. They publish memory only, without per-frame I/O syscalls. Exact selected IDs are copied without truncation; capacity overflow fails explicitly. Both frame caches are borrowed only after the real draw, with epoch/sizes/work-only and shape checks. Missing/stale cache is UNKNOWN, not empty or complete. Runtime: **zero lost records and zero unknown-cache frames in all8 cases**.

The pure page-length helper uses the exact production constants and the already-drawn cached needle. It never calls hidden_rows_per_page, which would recursively call picker_needle. No observer calls a query/cache builder. The first canonical proper-history scan is requested once after current FAST; the control handler waits actual priority drain even when a zero-change batch emits no new draw. The scan only reads the cached order and labels.

Page proof strings are copied only at requested diagnostic checkpoints. Full-map/order copies occur after the query-end timestamp. Typed stashes serialize once through BufWriter after measurement and normal exit. All8 exit status0; dump begins384.6–512.8 ms after measurement ended and takes18.764–55.737 ms. Dumps do not enter first/final/UI timers. Full-map capture intervals are explicitly marked; raw non-export UI intervals, including all opening jank, remain in the acceptance check. Scripted navigation is not first-answer latency.

## Actual APP latency

Milliseconds from actual query write, not sums of concurrent providers. Lead's top rows remain useful strong label matches; none of these runs pretends its lower-ranked history proof is a top10 first answer. EOF and final refinement are distinct.

| Condition/arm/query | Echo | First label | First history top10 | Inventory EOF | Complete answer | Max UI busy, non-export |
|---|---:|---:|---:|---:|---:|---:|
| held/base/lead | 2.335 | 2.335 | none | 1079.559 | 1079.559 | 11.243 |
| held/base/archiv lic | 3.029 | none | 65.825 | 1024.116 | 1024.116 | 10.814 |
| held/candidate/lead | 28.317 | 28.317 | none | 1070.591 | 1070.591 | 33.908 |
| held/candidate/archiv lic | 1.645 | none | 68.414 | 1043.327 | 1043.327 | 10.646 |
| unheld/candidate/archiv lic | 59.129 | none | 177.419 | 463.470 | 463.470 | 57.635 |
| unheld/candidate/lead | 5.881 | 5.881 | none | 363.052 | 391.688 | 21.720 |
| unheld/base/archiv lic | 1.333 | none | 90.245 | 320.861 | 357.897 | 46.876 |
| unheld/base/lead | 19.192 | 19.192 | none | 7657.215 | 7728.448 | 563.616 |

Candidate unheld177.419ms fails100ms. Baseline's matched archiv lic sample90.245ms passes that isolated bar, but its own UI and warm-final bars fail. This small sample does not establish an intrinsic regression caused by row sharing. The baseline lead7.728second final and563.616ms UI outlier are retained, not discarded or used to imply a semantic candidate improvement.

## Typing, kept separate by condition

| Condition/arm | First meaningful p50/p95/max ms (n42) | Whole-query final p50/p95/max ms (n6) | Coalesced |
|---|---:|---:|---:|
| held190 |9.275/15.411/21.157|99.204/136.310/136.310|0|
| heldef6 |9.053/14.064/16.244|82.672/259.940/259.940|0|
| unheld190 |16.114/47.208/52.803|279.902/1839.260/1839.260|0|
| unheldef6 |8.561/16.420/18.161|83.629/133.626/133.626|0|

Whole-query final is the completed full query at each60/90/120 ms visit, not each partial prefix. Meaningful typing is fast in the candidate, but does not rescue its failed whole-query final or UI maximum. No p95 pooling of held/unheld cases or provider-duration addition.

## Held proof: legitimate lower-ranked lead history

The same global barrier blocks List/Catalog before catalog read/refresh/prepare/publication in both arms. It releases on proper current FAST render plus fenced Enter or the unchanged2second deadline. The fresh barrier remains750ms after fresh entry. Production queues fresh after global List, so at the FAST checkpoint the fresh gate is armed but has not yet entered. No claim of two simultaneously entered waits.

For lead, both arms choose the first actual current history-only canonical row at **ordinal12**. The controller sends **one PageDown then two Down keys**. It does not change query, ranking, order or cursor directly. The captured page contains the exact stored name, nonempty cwd and matching snippet; cached labels do not contain lead. Both checkpoints have currentgeneration6, indexed260, loadingtrue and completefalse, with global release still absent. Exact fenced Enter matches the checkpoint ID. The selected row is codex:host:01a23fd5-0b34-7690-9318-f75303ff66d2. Candidate proof checkpoint145.738ms and action158.599ms are NAVIGATION DIAGNOSTICS, not first-answer latency. Original top10 lead failure remains unchanged.

For archiv lic, the proper FAST row is canonicalordinal0 in both arms. Currentgeneration12/indexed99/loadingtrue/completefalse and exact fenced Enter pass. Candidate proof checkpoint86.838ms/action99.233ms; first meaningful top10 render68.414ms, kept distinct. Selected IDcodex:host:01a23fb2-262c-7a73-aef5-2a5f70f6102b. FAST99 combines89filemetadata hits and10OpenCode hits; it is not99catalogprobes.

Held proofs pass4/4. Global work between entry/release:0. False-complete frames while globally held:0. All EOF frames follow production fresh-done. Original failed top10 capture and earlier harness failures stay in their own reports.

## Opening residual boundaries

All values below are measured wall milliseconds. Every named child is inside BrowseHidden dispatch; sums exclude nested parent spans.

| Arm/condition/query | List+lock+clone | Popup open | Pending drop | History indices | Seed | Job construct | Send | Whole BrowseHidden | Gaps |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
|190 heldlead|.628|1.190|.032|.004|1.811|.020|.026|3.878|.166|
|190 heldarchiv|.387|3.058|.021|.003|.988|.010|.018|4.789|.304|
|ef6 heldlead|.431|1.526|.060|.021|.113|.006|.170|2.716|.390|
|ef6 heldarchiv|1.779|2.145|.008|.013|.047|.006|.013|4.206|.196|
|ef6 unheldarchiv|.256|1.676|.017|.010|.116|.006|.014|2.241|.147|
|ef6 unheldlead|.385|4.667|.004|.003|.026|.003|.009|5.169|.072|
|190 unheldarchiv|.518|2.565|.011|.008|1.978|.007|.034|5.261|.140|
|190 unheldlead|.921|1.648|.030|.011|3.618|.245|2.451|11.495|2.571|

The candidate's direct seed capture is thin in these samples. The earlier97.9ms uninstrumented residual did NOT recur in BrowseHidden, so it cannot be retrospectively assigned to hidden_sessions.list, pending drop, indices, job construction or send. Current candidate dispatch gaps are under.4ms. These new boundaries narrow the current samples; they do not invent an explanation for the old event.

## New real UI stretch near query entry

The candidate unheld archiv lic run contains a **57.635ms busy interval**, from query−22.670ms to+34.965ms, charged10ms threadCPU. The typed query is not yet the rendered filter during the overlapping empty-query draw.

- Whole-frame:40.199ms/10msCPU, startsquery−13.839ms.
- terminal.draw:28.561ms/10msCPU, starts−10.013ms.
- ui::render callback:8.836ms/0quantizedCPU, starts+1.688ms.
- Whole-frame outside draw:11.638ms wall.
- Busy envelope outside whole-frame:17.436ms wall, including a.085ms projection call and uninstrumented loop work.

BrowseHidden had already completed atquery−61.751ms in2.241ms, including.116ms seed capture. That direct main-thread seed operation is not inside the57.635ms interval. Indirect worker/resource effects were not tested. The stretch has roughly48ms more wall than charged CPU, but10ms native CPU quantization prevents precise CPU subtraction or attribution of sub10ms operations.

Draw minus render is **19.725ms**, not a PTY-write timer. It contains ratatui/autoresize/diff/cursor/backend/write/flush work plus any scheduling gaps. No primitive probes were added, so writes, flushes, ioctl and descheduling cannot be separated. Likewise render8.836ms/0does NOT mean no render CPU; it is below the observed10ms counter quantum. The whole-frame tail includes the bounded read-only numeric observer, title and native-note work. No matched uninstrumented control proves observer overhead zero.

Other candidate failures are retained: heldlead33.908ms and29.029ms, unheldlead21.720ms. Baseline has many longer stretches, including563.616ms/20msCPU and a232.409ms/110msCPU interval with206.001ms whole-frame time. These are not silently filtered as noise.

##177ms search timeline and limits

Actual query write timestamp1796407735855.5696ms. First query-filter frame+59.129ms, physical echo+63.031ms. Full-query worker start is approximately+83.564ms, inferred from the fast-answer event and its86.866ms elapsed field; no explicit UI-receive or enqueue boundary was recorded. Concurrent provider wrapper entries are approximately+91.16..91.29ms, inferred separately from their end times/durations. These wrappers include reader/cache/native-query work, not SQL alone.

Claude full-query provider ends+93.430ms, OpenCode+153.430ms, Codex+167.430ms. Actual89metadata probes/hydration take.596ms near+167.430ms. Combined FAST99 event is+170.430ms, first priority batch+174.430ms, actual current history draw+177.419ms, first physical64row history screen+182.429ms and89row screen+192.428ms. More precise queue/nativeSQL/controller-read attribution needs additional evidence; the current records do not supply it.

The independent PTY reader thread uses select/os.read/pyte.feed and is never intentionally stopped during frame parsing, navigation, control waits or map-copy waits. It shares the PythonGIL and a screen lock with the controller. No per-read timestamps, syscall durations or GIL/scheduling trace were recorded. Thus this code audit does not prove uninterrupted draining and does not establish PTY backpressure as the cause.

## Correctness, geometry and observation limits

All32 expected complete map/order exports match: lead2510indexed/2506orderedchoices; archivlic2204/2169. Three runtime providers are present in all8 logs. No recall cap, canonical reorder, metadata/snippet discrepancy or action mismatch. Exact selected IDs have zero observed drift through EOF8/8. The original strict growth predicate fails for both unheldarchiv cases (too few later count increments), and remains FAIL rather than being renamed to ID stability. Independent ID drift remains0.

All640 popup observations are23rows. No literal No matching screen in this batch. Candidate count and complete flags remain pending until authoritative EOF. No forced-error or migration matrix was run in this short scope.

Sampled APP RSS within measurement windows: candidate max343.60MiB, baseline309.75MiB; not guaranteed true peaks. Post-exit dump allocation is separately timed and not presented as production RSS. The external read-only observer remains250ms. Its read-wall maxima range2.126–6.579ms in held/candidate cases, but reach80.905ms in unheldbaselinearchiv and1137.629ms in unheldbaselinelead. These delays are retained evidence of an uneven environment, not proof that the observer or host caused any particular stall. Unavailable pressure/cgroup counters remain errors/unknowns, not zero.

Native CPU reported resolution1ns but observed positive increments10ms in every case. Do not sum overlapping parent/child CPU records or interpret0as no CPU. Every actual data/geometry/action failure and every slow run remains in the raw evidence.

## Failure history, storage recovery and cleanup

APP_ARC_OBSERVER_INVALID.md preserves the first short8 whose observer prepared labels. APP_ARCRO_OBSERVER_PANIC.md preserves the recursive page-helper panic8 and guard compile failure. Neither batch is used as the baseline for this corrected proof. Earlier intrusive per-write and lost-exit diagnostics remain preserved too.

The pure build then hit guest ENOSPC twice before any valid APP launch. Synthetic gVisor8EiB free-space reporting was rejected.43owned duplicate stageTARs (1.254GiB) were SHA-verified in durable host backups before exact guest archive copies were removed. All extracted source, current binaries, raw evidence and indices stayed in place. A64MiB write/fsync probe passed. One bounded native waiter resumed the same queued matched builds and SHORT8. No Space stop/restart or corpus reduction occurred. Detailed receipts are in APP_ARCPURE_RESOURCE_RECOVERY.md.

Final frozen-data receipt: all6 DB size/mtime pairs and registry size/mtime/SHA unchanged. All8 APPs and their sampler/reader threads exited; job/watchdog ended; no app-arcpure shared-memory files remain. The pre-existing codexstubpid3295 predates this work and was not touched. No monitor/waiter remains armed for this finished short batch. No full matrix, merge, install or additional APP case was started after the short bars failed.

## Reproduction evidence

results/app-arcpure-analysis.json contains every mapped boundary, query visit, UI stretch, parity map, held page/action proof and cache-known flag. results/app-arcpure-*.json and perf-app-arcpure*.log preserve original APP/dump/clock/build/gate records. app-arcpure-*-hooks.patch plus arcpure_app_helpers.rs, bench_arc.rs, arcpure_runtime.py and the source manifest reproduce both observers. The matched production candidate is still unaccepted despite the sampled seed improvement.

## Priority premise correction for subsequent work

The earlier nice10 historyworker sample is NOT evidence that interactive picker-search/providers ran at nice10. Exactef6 creates picker-search from the UI without demotion; scoped provider threads inherit its priority. history_index::Worker::start is maintenance, and picker-warm has its own demotion. No priority inversion is claimed from this short8. A separately authorized scratch diagnostic must record actual TIDs/priorities first; it must not remove maintenance or warm demotion.
