# Initial inventory UI attribution on exact6ff

**The unbounded Initial merge and full label-haystack rebuild are the UI cost. The64-row Catalog batch is not the culprit.** A single diagnostic lead launch spends54.882ms inside add_restorable_sessions. Of that,27.579ms is selection reconciliation, including22.555ms rebuilding labels for15,315 candidates. Inventory cloning/insertion, position indexing and a second full metadata scan account for almost all the rest.

The original36.9ms sample has no internal phase spans. Its exact historical split cannot be recovered. This new sample confirms the same code path and measures its components; it does not pretend54.882ms is a decomposition of that earlier36.9ms.

## Existing evidence and why one build was necessary

Prior correctness evidence is published in845ed72 (bench/picker-latency-fix4). CORRECTNESS6FF.md and its tables/raw files remain unchanged. correctness6ff-status.json is terminal done.

In perf-correctness6ff-pty.log, the main thread draws lead at1796383936230 with2,473 candidates. At1796383936288 it has15,315 candidates, picker-choices takes9.794ms, the next answer rebuild takes0.325ms and drawing takes0.32ms. The recorded active UI stretch is36.9ms. That log has no add-restorable or label-build phase clocks, so assigning every unlogged millisecond to a suboperation would be invented.

Exact6ff source shows terminal's RestorableUpdate::Initial sends the whole sessions vector directly to add_restorable_sessions. Only RestorableUpdate::Catalog enters the pending queue and64-row limit. Initial's method loops the full inventory, inserts owned data, indexes new positions, scans all records for display metadata, then reconciles selection by recomputing choice order. The changed candidate epoch invalidates the entire label-haystack cache.

One coordinated APP-only diagnostic build was necessary to split those phases. It adds clocks only in the separate diagnostic6ff worktree, never the runtime owner's checkout. It runs one lead query, without any performance matrix, index reset or source refresh. The native6ff test/app binaries remain byte-identical and were hash-checked after the run.

## Measured main-thread split

The diagnostic Initial carries12,856 sessions. It adds12,848 candidates, taking the visible inventory from2,467 to15,315. All values below are milliseconds from Instant clocks.

### Non-overlapping top-level phases

| phase | elapsed ms |
|---|---|
|build listed-session set|0.0002|
|input session loop|13.6590|
|build catalog positions and extend candidate vector|5.8680|
|full metadata lookup/name/provider clone scan|7.7737|
|reconcile selection and compute choice order|27.5786|
|unassigned bookkeeping/timer remainder|0.0027|
|**method total**|**54.8821**|

The input loop's nested clocks split13.659ms into record/key clones5.915ms, restorable BTreeMap insertion5.879ms, other checks/iteration1.865ms and transcript lower/insertion0ms. The clone counter covers construction of the new display record and the map key; it is not a claim to count every allocator or cloned byte. Position-map key cloning remains in its own5.868ms top-level bucket. Metadata cloning remains in its7.774ms bucket.

### Nested label/rank/sort cost during reconciliation

| region | elapsed ms |
|---|---|
|build15,315 label strings,4,791,861 bytes|22.5548|
|label/text scan including that label build|23.6947|
|sort256 text matches|0.0101|
|whole picker-choices computation|23.9566|
|whole reconciliation call|27.5786|

These rows overlap and must not be added together. The label build dominates; text-result sorting does not. The remaining reconciliation time includes returning through choice-cache bookkeeping and observation/logging. No UI-side canonical inventory sort occurs in this method.

Terminal's wrapper around Initial lasts55.074ms. The matching busy interval is59.1ms. The next six-row Catalog merge takes0.005ms. Subsequent64-row Catalog batches take roughly0.006–0.027ms. They do not explain the large unbounded Initial interval.

## Canonical ordering happens off the UI thread

RestorableWorker prepares Initial with a BTreeMap keyed by session ID. In this sample:

| worker-side phase | ms |
|---|---|
|control.restorable_sessions source acquisition|732.242|
|construct canonical ID-ordered BTreeMap|3.858|
|catalog read/clone/insert|0.0002|
|collect sorted map values into Initial vector|0.265|

This is background preparation, not synchronous main-thread inventory sorting. The UI still pays its own owned-record/map operations after receiving that vector. Preserve this canonical ID order and the existing provider/source priority if Initial becomes incremental.

## Limits and observer cost

This is one diagnostic launch, not a before/after performance claim. The intermediate inventory is2,467 rather than the prior run's2,473 because notification/source readiness timing differs. The final inventory is the same15,315. No index contents were changed.

New clocks include per-record clone/insertion timers and a few phase logs. Their overhead was not subtracted, and no trace-off matrix was run. The new launch also records an earlier102.2ms UI busy interval, before Initial arrives, with a22.209ms label build for the initial2,467 records. Those observations are retained. The55ms Initial measurement does not explain every startup cost or establish a steady-state latency percentile.

The first36.9ms run's9.794ms picker-choices value and this run's23.957ms value differ. Cache, allocation, scheduling and diagnostic overhead can vary. The defensible attribution is the demonstrated synchronous Initial/metadata/label path, not an invented exact historical per-allocator split.

## Suggested fix, not applied

1. Route Initial through bounded pending work, rather than its current direct whole-vector call. Reuse the direct-position merge path where its semantics match, not a blind substitution of Catalog behavior.
2. Preserve the worker's canonical sorted ID order, existing rows' positions, source/provider precedence, hidden/open eligibility and duplicate handling. Initial currently skips already-restorable IDs; Catalog may update them. That difference needs explicit handling.
3. Keep initial loading active until the final chunk and finalize listing errors once. Do not clear loading before the first batch or flash a successful empty result while rows are still arriving.
4. Preserve the selected session ID across partial inventory/answer updates. Resolve its position at safe draw points. Test intended-ID Enter and stale-query refusal with inventory arriving mid-navigation.
5. Remove the repeated full metadata scan. Update the directly indexed records that actually change.
6. Bound label preparation too. Simply merging64 rows and invalidating all label haystacks each tick still rebuilds up to15,315 strings on the UI thread. Prepare changed labels incrementally/off-thread, or otherwise measure a bounded rebuild strategy before claiming the16ms UI bar.

No runtime implementation was changed by this task. The runtime owner received the measurements before any recommendation to implement bounded Initial handling. The reusable deep-buffer candidate is a separate workstream and is not credited with fixing this UI path.

## Artifacts and resource scope

- Diagnostic app SHA256:1c13de11e2e190c7ca0293c61f0340a528809403b9d1793fd56c98bbe93a17cc.
- Retained6ff app SHA256 remains c82645da78e81d8d1ea6105912d8247c0316effa58ed078a2212be2e1b1ac32a.
- Retained native6ff tests remain f65328a1bc4aae313140fde94b361a8432b72e30256aea1f601d6963cc959377.
- Raw perf-ui-initial6ff.log, ui-initial6ff.json, extracted ui-initial6ff-analysis.json, source hashes, diagnostic-only span patch, build manifest/log and memory CSVs accompany this report.
- One queued build and one bounded short PTY query. Full existing data, no index copy/write/reset, no Space restart/deletion, no full matrix, no merge/install. All owned processes/watchdogs ended and the Space stays running.
