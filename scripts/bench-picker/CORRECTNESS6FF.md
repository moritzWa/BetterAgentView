# CORRECTNESS6FF: cancellation recovery and targeted real-app proof

**Exact6ff passes this correctness round. Search latency is not fixed.** Real-index cancellation leaves the retained reader usable; provider failures produce explicit non-complete errors instead of a successful empty answer. All576 cross-head recall/signature comparisons match immutable79. The actual app passes rapid input, stable intended-ID Enter and constant-height checks without an unexpected error notice.

Completion still exceeds100ms. Fresh native lead takes317/171ms; first app lead completes in435ms. UI busy stretches reach36.9ms in the stream and47.3ms in the retained page-navigation probe. No merge, install or full migration/cold/warm matrix was run.

## Exact runtime and frozen data

- Candidate:6ff54a7e14534e10472e6e9978827b7a828c50f7. The parent's later buffer-performance work is not included. Earlier041 results are not relabeled as validating this runtime.
- Full existing Claude/Codex/OpenCode legacy and v2 indices in local:bench-picker2. No index copy, reset, migration, source refresh, Space restart/deletion or live database write. Actual worker inventory is15,315 eligible IDs.
- Frozen reference: original79 full signatures from the earlier immutable diagnostic output. The baseline binaries/data were not changed and old041 timing was not rerun.
- Native tests add only cfg(test) probes. The app adds bench-only structured draw/error/action receipts, source-refresh suppression, forced discovery of the existing OpenCode index and a pre-side-effect action fence. Search/retry/snapshot/ranking logic stays exactly6ff.
- Actual app PTYs use raw PTY+pyte at160x50. No tmux, GUI window, browser or sound. The ordinary source-diff refresh is disabled. The OpenCode source session list/CLI is the existing small stub; live OpenCode model/session execution is absent. The actual full text indices and provider catalogs supply all message search and15,315 picker candidates.
- All three real v2 provider index paths were observed in app process file descriptors. Source/probe hashes, hooks, build manifests, stdout/perf logs and raw JSON are retained.

## Cancellation and provider-error correctness

### Actual SQLite statement cancellation through rollback

The deterministic interrupted_fetch_releases_read_snapshot_before_the_next_request regression passes five consecutive runs in the Space. The parent established that this test was red before the fix; this round did not rebuild an old broken runtime.

A separate real-data probe repeats the root case five times on each of the three full provider indices,15 cases total. It installs a progress callback every SQLite operation, reads a real lead row, sets cancellation, and keeps the flag true until fetch returns and transaction Drop finishes.

All15 cases pass:

- At least one actual row was read before cancellation.
- The fetch returns cancellation, not an exact empty answer.
- The cancellation flag stays true through cleanup.
- The retained connection reports autocommit after cleanup.
- Clearing cancellation and searching archiv lic on that same reader succeeds.
- Its ordered row IDs and full distance/partial/recency/snippet signature equal a fresh read-only reader.

No synthetic source mutation was needed. The source indices remain read-only.

### Poisoned retained reader and provider failure

All three real provider readers were also deliberately left in a read transaction with BEGIN on their read-only connections. The actual state_for path rejects the unusable reader, reopens it and answers lead. All three pass. This changes only connection state, not database content.

A mixed request with real good providers plus one missing scratch provider produces an explicit History search failed error. Every receipt in that failure sequence remains non-complete. The missing provider is not silently omitted to create a successful answer. Replacing it with the valid providers and asking archiv lic on the same worker recovers the exact expected full signature.

The committed fixture tests also pass for poisoned-reader reopening, query-start interrupt propagation and bounded missing-provider retries. The app-level provider_failure_keeps_previous_rows_and_displays_the_error test passes. That last test proves the intentional error/old-row policy at the app model layer; the ordinary PTY stream below observes no unexpected error notice, rather than forcing an error on screen.

### Repeated rapid prefixes, backspaces and switched queries

Two sequences per spacing at0,1,60,90 and120ms issue280 requests total. The schedule includes prefix narrowing, backspaces, changed queries, very-long-identifier-name-with-parts, literal percent/underscore, quotes, über, Σession and Chinese text. Every accepted complete receipt is checked against independent3000-row deep truth, not merely the last query in a sequence.

|spacing|requests|accepted complete maps checked|wrong complete|unexpected accepted error|stale receipt rejected|
|---|---|---|---|---|---|
|0ms|56|2|0|0|0|
|1ms|56|2|0|0|3|
|60ms|56|25|0|0|0|
|90ms|56|42|0|0|0|
|120ms|56|48|0|0|1|

All119 accepted complete maps match exact metadata/snippet truth. Legitimately empty special queries stay empty. No nonempty expected result is accepted as a false empty complete. Burst intermediates intentionally coalesce. All final current queries finish without a poisoned-transaction error.

## Full recall and schema comparison

The unchanged manifest has96 patterns total: the10 required queries plus86 seeded edge/random patterns. Seed790633; query-list SHA2560ea658d562e7b478fdc6d47edaefe35121a250041a975b6f97e72acff2da710c. It covers prefix, compound joined/split, multiword, literal percent/underscore and mixed ASCII case families.

All96 run at the original3000-row depth on three providers and both schemas. Every query finishes with status done. No timeout or failure is dropped.

- **576/576 exact cross-head cases match immutable79:** full ID sets/counts, distance/partial/recency/snippets, full order and top10.
- **30/30 required provider/query legacy-v2 comparisons pass.** The historical27-case subset therefore passes too.
- **287/288 seeded provider/query legacy-v2 comparisons pass.** Codex eNvIrOnMeNt remains the same preexisting difference: legacy2466 sessions, v22469. Its sets/order/top10 differ identically on old79 and new6ff. This is not a new6ff bug, and this report does not mark all migration recall comparisons green.

Native row budgets, predicates and recall were not reduced to pass these checks.

## Current latency, not a performance fix

### Small fresh-worker queries

Each sample starts a fresh worker and asks one genuinely new whole query, with no preceding prime/query. OS caches remain warm. Only two samples per query; no robust tail percentile is inferred.

|query|first eligible, two samples ms|complete, two samples ms|
|---|---|---|
|lead|3.05 /4.09|316.98 /171.28|
|archiv lic|8.34 /6.06|137.47 /119.81|

All four final signatures match original79. The first-touch/provider cost explained by RESUME041 still exists. This correctness patch is not claimed to remove it.

### Targeted actual app PTY stream

One app run covers first whole-query pastes,60/90/120ms real typing, rapid paste/backspace/switch inputs with the edge strings above, three navigation checks, a stale-query Enter refusal and final settled calibration. It lasts about14.3seconds across207 recorded input visits, including calibration/clear visits. A separate retained navigation recipe exercises14 Down presses and page boundaries on nine queries.

Structured frames carry both the actual answered needle and actual answer/current generations. Old rows under a new filter do not count as an answer. Empty results count only when explicitly complete and current. Each input interval ends at the next key; a later visit cannot rescue a skipped key. Top-ID calibration runs after timed visits.

|actual app mode|meaningful first p95/max ms|complete p95/max ms|sample counts|
|---|---|---|---|
|first lead/archiv lic pastes|22.9 /23|425.45 /435|2 first,2 complete|
|60ms typing,3+chars|12.0 /15|233.8 /260|13 first,5 complete|
|90ms typing,3+chars|12.8 /14|152.6 /167|13 first,7 complete|
|120ms typing,3+chars|13.4 /14|182.2 /221|13 first,9 complete|

First lead is23ms meaningful and435ms complete. First archiv lic is21ms meaningful and244ms complete. These are app launches with real normal picker warming behavior, not disk-cold or native-worker timings.

All39 realistically spaced3+character keys have their own meaningful frame, zero skips. Many intermediate keys are superseded before complete; their absent complete frames remain absent and are not replaced by a later query's answer. At3ms rapid switching,20/20 pasted intermediates and12/20 backspace intermediates have no own meaningful frame. That intentional coalescing is reported separately, not counted as success for each key.

### Error notices, false empties and navigation

- Zero unexpected History search failed notices or provider-error events in the successful ordinary app stream and the page-navigation run.
- Zero current-generation false-complete-empty frames and zero current-generation incomplete-empty flashes in the stream, using settled truth for each query.
- All three short navigation checks preserve the intended selected ID through asynchronous refinement and fence Enter to exactly that ID.
- All nine retained page-boundary navigation checks pass stable-ID and intended-ID Enter. Every initial observed answer in that probe is still partial, so asynchronous refinement is exercised.
- Changing the query and pressing Enter immediately refuses the old-query action. No restore/open/unhide or ranking write occurs; the bench fence logs the intended target before side effects.
- Popup height is23 rows throughout373 stream observations and53 page-navigation observations.

**Stable ID is not zero visual movement.** For archiv lic in the short navigation probe, the selected ID survives but page_start moves from0 to1790 when final ranking arrives. Row replacements and selected-row changes during ordinary typing remain in the raw tables. This round does not claim zero jank.

The stream has a36.9ms UI busy interval during the initial lead answer/catalog ranking. The retained page-navigation probe has47.3ms during initial arch updates. Both exceed16ms. The draw call itself is cheap (stream p951.06ms/max2.62ms); the broader UI interval includes ranking/catalog work and benchmark observation. These are not falsely attributed entirely to SQLite, nor hidden by reporting draw time alone. Exact overhead was not isolated with an uninstrumented app control, so a16ms stretch gate is not established.

## Observer corrections retained as evidence

The first PTY attempt timed out because the bench port attached structured draw logging to an earlier draw site rather than the actual dashboard draw. Raw PTY screens showed the completed lead result and all three provider file descriptors; the worker/app was not declared hung. The failed observer JSON/logs are preserved as correctness6ff-pty-observerfail artifacts. Only the benchmark draw hook was corrected, and only the app was rebuilt. Native results/binary remained unchanged.

Unicode analysis also required Rust's ASCII-only case folding. Python Unicode lower would turn Σession into a different needle and lose its truth entry. The isolated measure6ff helper now preserves non-ASCII case, with two deterministic observer tests passing. No app rerun or semantic search change was needed for that analyzer correction.

## Identity, resources and remaining work

- Native test binary SHA256:f65328a1bc4aae313140fde94b361a8432b72e30256aea1f601d6963cc959377.
- Final app SHA256:c82645da78e81d8d1ea6105912d8247c0316effa58ed078a2212be2e1b1ac32a.
- The initial wrong-observer app hash and both build manifests are preserved separately. Test/app executables were copied from Cargo's actual JSON artifacts to distinct paths.
- All build/test/PTY jobs used heavy-job.py --wait and the existing13,500MB/1800second guard. Initial build peak sampled used memory2670MB, initial native/observer run1004MB, app-observer rebuild2133MB, successful stream952MB. Stream app peak RSS595.6MB; harness37.5MB.
- All owned app/test/watchdog processes ended. The real-data Space remains running. No other Space/image was touched.

This round confirms the6ff cancellation/provider-error correction and current measured behavior. It does not authorize merge/install or claim the picker latency fixed. Completion, initial UI stretches and visual replacement/page movement remain outside the unchanged acceptance bars. Migration/cold/warm performance matrices stay deferred until a performance candidate is plausible; the parent owns that next step.
