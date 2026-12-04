# BUFFERSFF4: reusable deep buffers, exact real-data focused check

**The buffer change preserves correctness and cuts retained memory/copy work, but fresh completion still fails100ms. Do not run the full integrated migration/cold/warm matrix.** New lead completes in237.91/634.06ms; archiv lic in516.89/212.07ms. The slow traced lead spends527.77ms inside Codex SQLite step, not copying or lowercasing Strings.

This is not a claim that ff4 caused a stable SQLite regression. Two ordered samples per query are too few, and source/cache/scheduling variability is large. The gate is simply not plausibly passed by the measured required fresh queries.

## Exact sources and bounds

- Baseline6ff54a7e14534e10472e6e9978827b7a828c50f7.
- Candidateff4d9082365476dcf3f1ed3d0f8983ecc15afee5.
- Combined UI candidatefa8d3ae is not measured by this native run. Its app/terminal changes remain a separate integration step.
- New separate diagnostic worktrees/binaries for both heads. Previously retained6ff app/tests remain byte-identical. Neither runtime owner's checkout nor the UI owner's files were edited.
- Conditional cfg(test)-only clocks sit in the actual old fetch_rows_resuming and new fetch_rows_mode methods. No SQL replica replaces production work. Tracing is off for the first sample and on for the second. All SQL, original3000-per-predicate depth and runtime ranking remain intact.
- Full existing Claude/Codex/OpenCode indices and actual15,315 eligible IDs in local:bench-picker2. No index mutation/copy/reset, source refresh, Space restart/deletion, app run, installation or merge.
- OS caches stay warm. Fresh means a new worker with newly opened provider readers and no preceding query or prime. It does not mean an OS-cold machine.

## First-ever whole query and seeded-reader new needle

Each sample uses the real worker and waits for a current-generation meaningful eligible answer, then explicit completion. Signatures run after the timed completion interval. Raw RSS is current process VmRSS at receipt, not an exclusive allocation counter for that one query.

### Fresh worker, one new whole query

Milliseconds; first sample clocks off, second clocks on.

|query|6ff first eligible|ff4 first eligible|6ff complete|ff4 complete|
|---|---|---|---|---|
|lead|4.63 /2.43|3.47 /24.31|378.95 /186.69|237.91 /634.06|
|archiv lic|7.21 /7.72|7.74 /12.80|171.87 /127.91|516.89 /212.07|

Both required fresh queries still exceed100ms on every candidate sample. Do not hide the large trace-off archiv lic result behind the lower trace-on sample.

### New whole needle on retained, seeded worker readers

Each worker first finishes an unrelated session query. It then asks lead and archiv lic once, rotating their order across the two workers. These are not repeated-result or cached-prefix answers. Actual post-answer priming/cancellation behavior is present; it is not a standalone SQL-only warmed estimate.

|query|6ff complete, two samples|ff4 complete, two samples|
|---|---|---|
|lead|156.16 /247.10|112.98 /110.77|
|archiv lic|210.83 /190.61|162.10 /96.32|

The seeded-reader results improve, but lead still misses100ms in both samples and archiv lic misses in one. Tiny sample p95 values in the tables are descriptive interpolation, not stable acceptance evidence.

## Same-call deep phases and retention

All recorded worker readers read back268435456-byte mmap. SQLite counters below are actual db_status deltas, not VFS reads or system calls. A0miss mmap path does not imply no paging, CPU work or copies.

### Fresh lead, trace-on samples

|source/provider|deep total|SQLite step|text copy|ASCII lower|rank|retained /visited rows|
|---|---|---|---|---|---|---|
|6ff Codex|149.573|104.704|16.174|14.517|12.655|3000 /3000|
|ff4 Codex|554.519|527.766|0.805|2.134|17.068|75 /3000|
|6ff OpenCode|34.700|30.845|0.599|0.298|2.279|3000 /3000|
|ff4 OpenCode|490.447|473.581|0.205|0.664|7.209|300 /3000|

The owned-row/string target is visibly changed: ff4 retains only the original75/300 fast prefix and still visits all3000 candidates. Large Codex copy+lower time falls from30.69ms to2.94ms in these samples. The remaining tail is overwhelmingly inside SQLite step wall time. The bounded prefix is not a hidden candidate cap.

For fresh archiv lic, ff4 Codex deep takes173.979ms: step134.993, copy0.347, lower1.081 and rank33.075ms. OpenCode takes107.108ms: step91.191, copy0.176, lower0.588 and rank13.033ms. Retained/visited is again75/3000 and300/3000.

The seeded-reader trace shows the intended benefit more clearly: candidate Codex archiv lic deep59.342ms versus old153.871ms, with copy0.226 versus21.117 and lower0.737 versus25.542ms. Candidate Codex lead deep73.247ms versus old210.688ms. These are measured samples, not proof that every component's difference is caused solely by buffer reuse.

The copy/ASCII buckets include their actual method-specific copying work. Old owned text/lower Strings and new scratch clear/push/lower operations are timed as implemented. New root-buffer work is in metadata. Query setup, snapshots and prepare remain separately recorded in raw phase JSON. Phase clocks finish before transaction/temporary cleanup returns to the provider; complete receipt timing includes the full path.

## Memory and small typed-input CPU

Fresh-query current process RSS:

-6ff:202.6–271.6MiB across four samples.
-ff4:140.2–191.8MiB.

Seeded new-needle RSS:

-6ff:363.8–502.4MiB.
-ff4:261.6–290.9MiB.

This supports lower retention. Process RSS also includes SQLite mappings, allocator state, inventories and previously freed memory. It is not the byte size of retained rows alone.

The same28-query stress sequence runs twice at each of0,1,60,90 and120ms. It includes ordinary prefixes/backspaces plus long identifiers, literal wildcard characters, quotes and Unicode. Process getrusage includes the collector and accepted-complete signature work, so this is not a pure-worker CPU profile.

Median user/system CPU milliseconds per sequence:

|spacing|6ff user /system|ff4 user /system|
|---|---|---|
|60ms|1705 /150|1715 /140|
|90ms|2520 /245|2410 /170|
|120ms|3340 /260|2990 /240|

The60ms user cost is effectively unchanged in this small sample.90/120ms improve. Do not claim a uniform CPU reduction or a statistical bound from two sequences per spacing. Stress RSS grows in both processes because full independent truth collection precedes stress and allocator/mapping state persists; first-query RSS is the cleaner retention observation. All raw RSS/CPU/wall distributions remain in the detailed tables.

## Full depth, signatures and cancellation

All correctness checks pass:

- **576/576 cross-head cases** at96 patterns ×3 providers ×2 schemas preserve full sets/counts, rank/partial/recency/snippets, full order, top10 and ordered candidate IDs.
- On each head, every owned full fetch is separately compared with the actual candidate-visiting path. **576/576 owned-versus-visit cases per head** preserve ordered candidate IDs and full hit metadata/snippets. New cases call actual scan_rows_resuming; old cases use the original owning method. Every full and scan status is done, with no dropped timeout.
- **30/30 required legacy/v2 provider/query cases** pass. The same preexisting Codex eNvIrOnMeNt schema difference remains: legacy2466 sessions, v22469. It is identical across heads and is not called a new buffer regression.
- Every current accepted complete map in the280-request rapid/typed stress schedule per head matches independent deep truth. No unexpected accepted provider error, false-empty complete or final-current timeout occurs.
- **Exact80-request projected chain** per head preserves all full final signatures, original-depth truth and eligible top10. Cross-head final signatures all agree. Nonempty/no-eligible receipts:zero.
- Real-index cancellation after the first SQLite row, held true through rollback, passes15 cases per head. Candidate cancellation exercises actual scan_rows_resuming. The same retained reader's next query matches fresh-reader row order and full metadata/snippets.
- All three real deliberately poisoned read-only readers reopen correctly. A mixed good/missing provider request yields an explicit non-complete error, never omitted-provider success, and the next valid current query recovers.
- Space fixture regressions pass for interrupted cleanup, the100-cycle bounded interrupt registry with cancel/discard/replacement, reusable buffer/full-row/snippet coverage and bounded-prefix/snapshot-generation safety.

The96-pattern manifest, original3000 depth and source paths are unchanged. Its seed is790633 and query SHA256 is0ea658d562e7b478fdc6d47edaefe35121a250041a975b6f97e72acff2da710c. The registry test is a deterministic bound, not an inferred memory improvement.

Projected first-answer p95 improves from8.33 to5.91ms, but projected complete p95 remains118.53 versus117.48ms. No empty/stale partial is counted as meaningful. Exact per-query and phase receipts are retained.

## Gate and next target

The parent's conditional authorization for exactfa8d3ae full integrated Cua/PTy/migration/cold/warm acceptance does not trigger. Required fresh completion is not plausibly within100ms. No expensive full matrix was launched.

The next runtime question is the large variable SQLite-step wall time on a fresh reader. SQL candidate construction is unchanged between6ff and ff4. These ordered small samples cannot distinguish a stable algorithm regression from CPU, paging, host/guest scheduling or other contention. The run records no VFS syscall counts or per-thread CPU/fault attribution.

A useful next narrow diagnostic is an interleaved exact-head fresh-reader pair with thread CPU versus wall time around SQLite step, plus actual fault/read counters where available. That would distinguish compute from time spent descheduled/paging before another speculative SQL/recall change. The runtime owner and parent received this recommendation; no extra probe is running from this task.

The parent separately authorized one short exactfa8 APP-only Initial/late-ID/EOF/navigation attribution check after this evidence is published. That is independent UI validation, not permission to call SQL completion the final visible answer or to run the full matrix.

## Identity and reproducibility

-6ff matched diagnostic binary:f82419cd392b86765d3420894f7fdb3ce0d42cac9526c6eacb3dee2e297df16e.
-ff4 matched diagnostic binary:754668e4aea3e7f18a75d6c494dec9298c42a2cc093ea363226f50ba4531022d.

Cargo JSON selects the actual executable after forcing the relevant crate rebuild, then copies distinct old/new binaries. Source/probe hashes match inside the Space. The prior6ff binaries were not overwritten. Inherited probe display names such as FOCUS041 and a legacy6ff candidate string in the root-case helper are not source identity; the explicit old/new labels, exact source heads, source hashes and build manifests are authoritative.

Raw worker/projected/recall/root JSON, provider perf traces, all test/build logs, memory CSVs, actual-method instrumentation patches, probes, runners, analyzer and BUFFERSFF4_TABLES.md accompany this report. No timed SQL replica, memoized final-map answer, reduced recall or index mutation was substituted.

All phases ran serially through heavy-job.py --wait under the existing13,500MB memory guard and1800-second outer deadline; individual subprocesses have600-second limits. All build/test/watchdog processes ended. The full-data Space remains running. No merge/install or full migration matrix.
