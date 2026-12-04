# PROFILE79: native fetch stages, contention and mmap

**Measure a 256 MiB mmap reader in the next candidate. Do not declare latency success.** On an already-used reader, this cuts the dominant Codex new-needle lead median from98.15 to50.63 ms and archiv lic from78.95 to53.62 ms. Larger mappings bring no useful Codex gain and regress OpenCode archiv lic new-needle reads. A fresh connection's first mmap query can still be slower. Full worker completion, generation cancellation, CPU cost and exact final-app UI/catalog behavior must be measured on the next combined candidate.

Runtime sources: baseline a2519de, candidate79b170c. f633a70 has unchanged retrieval/worker query algorithms but different catalog/UI handling, which is **not measured here**. Later local partial-prefix resume, implication and idle-deadline changes are also **not** in these binaries. No full worker sweep or app/PTy harness was rerun in this phase.

## Direct fetch stage profile

- Real unmodified full v2 Claude/Codex/OpenCode files in local:bench-picker2. Cache128MiB, default mmap0. Same lead, archiv lic, error, the filters. No index copy/mutation, refresh, migration or model call.
- Four trials per source/query/fast-or-deep/solo-or-concurrent/instrumented-or-control. Each group opens fresh provider connections, then performs the first query and three warm calls on those same connections. OS caches are not flushed. Fast uses real75-row early-stop /300-row cap and the source's actual eligibility rule; deep uses3000 rows. Direct SQL bypasses worker row caches, streaming and the35ms idle timer.
- Instrumented test-only replica times candidate SQL construction, prepare_cached, bind/query setup, every SQLite step, metadata get, text String get/copy, actual Rust to_ascii_lowercase, and actual rank_row/stop callback. The existing production fetch_rows is the uninstrumented control. Exact row-ID and hit-metadata signatures agree for every paired replica/control call.
- Concurrent providers synchronize before each timed read and after all timed reads. Signature/JSON work cannot compete with another provider's SQL. Solo and concurrent both retain separate per-provider connections. Thread priority follows the real worker. Native control order alternates by trial.
- Per-row stopwatches have overhead. It is exposed through native controls, not silently subtracted. Fresh-connection controls also show scheduling/cache variance; four samples are not a precision tail estimate.

### Warm deep median breakdown,79b170c, milliseconds

| provider/filter/mode | total | SQLite step | text String get/copy | ASCII lowercase | rank/stop | metadata get |
|---|---|---|---|---|---|---|
| Codex lead solo |75.32|58.07|3.62|1.84|11.18|0.44|
| Codex lead concurrent |83.65|66.48|3.57|1.73|11.01|0.43|
| Codex archiv lic solo |74.81|44.54|2.08|1.14|26.11|0.38|
| Codex archiv lic concurrent |83.68|53.67|1.98|0.99|26.33|0.37|
| OpenCode lead solo |13.30|9.55|0.53|0.35|2.22|0.33|
| OpenCode lead concurrent |23.28|19.33|0.66|0.43|2.20|0.37|
| OpenCode archiv lic solo |25.18|13.47|0.73|0.48|9.91|0.28|
| OpenCode archiv lic concurrent |41.43|29.17|0.91|0.55|10.07|0.39|

Prepare/bind is below0.01ms in these warm cases. Residual/timer cost is roughly0.2–0.4ms. SQLite step dominates lead; archiv lic also spends26ms in Codex ranking. The earlier Python Unicode-lower cost is **not** the Rust ASCII-lower cost and must not drive a Rust optimization.

Native warm control medians closely support the split: Codex lead72.84ms vs replica75.32, archiv lic73.11 vs74.81; OpenCode12.60 vs13.30 and24.61 vs25.18. Concurrent controls are84.13/83.49ms on Codex and23.38/39.71ms on OpenCode. All detailed old/new, first/warm, fast/deep and group-wall distributions are in PROFILE79_TABLES.md and raw JSON.

Concurrency reduces serial aggregate wait but makes individual steps slower here. OpenCode lead step9.55 ->19.33ms and archiv lic13.47 ->29.17ms; Codex lead58.07 ->66.48ms. This is measured contention, not evidence that each provider becomes faster when run together.

## SQLite counters and attribution

Actual native sqlite3_db_status CACHE_HIT and CACHE_MISS deltas are recorded per call. Warm mmap0 deep reads already have zero SQLite cache misses: Codex lead19,046hits/0misses, archiv lic15,330/0; OpenCode lead29,723/0 and archiv lic21,670/0. Fresh connection/query calls have thousands of misses. These are SQLite pager counters, **not VFS reads or system calls**.

SQLite step includes FTS/LIKE work, UTF-8 substring work, page handling, decompression/copy paths and any underlying I/O. This profile cannot assign that whole duration to pread or gVisor. No VFS wrapper/strace count was collected. Zero SQLite misses does not imply zero paging, copies or CPU cost; mmap bypasses ordinary pager accounting and can change these paths even when the old reader reports0 misses.

## Native uninstrumented mmap sweep

Same native actual fetch_rows, metadata join, ranking and text projection for each source. Four requested mmap sizes:0,256MiB,1GiB,2GiB; actual PRAGMA readbacks are0,268435456,1073741824,2147418112. The2GiB request is clamped by SQLite. cache_size stays-131072.

First sweep: three trials/config/provider/query, a new connection for each group, first query plus three same-query repeats. Exact IDs, hit metadata and returned text payload are identical across all configurations and repeats. Cold OS cache is not claimed.

Repeated79 Codex medians,0 ->256MiB: lead73.60 ->47.63ms; archiv lic71.29 ->51.37; error28.22 ->18.06; the16.61 ->11.00. Higher mmap sizes add no useful Codex gain. OpenCode256MiB is nearly neutral. The fresh-connection first query does not reliably improve: Codex lead87.70 ->88.99 and archiv lic76.29 ->81.37; OpenCode1GiB lead22.09 ->33.88 and archiv lic32.67 ->46.09. Mapping setup/first-touch cost remains visible.

### Production-relevant distinction: new needle on a persistent reader

The extra candidate-only check opens one configured reader/provider/trial, seeds it with an unrelated session query, then requests each of four previously unrequested needles before three repeat cycles. No worker result/row memo exists in this probe. Query/config order rotates. Three new-needle samples and nine repeats per table cell; the full small-sample p95/max remain in the raw data.

|79 provider/filter|new needle0 mmap median|new needle256MiB median|repeat0 median|repeat256MiB median|
|---|---|---|---|---|
|Codex lead|98.15|50.63|80.45|46.44|
|Codex archiv lic|78.95|53.62|73.58|50.90|
|Codex error|28.48|18.75|30.62|17.63|
|Codex the|18.10|10.50|18.28|10.73|
|OpenCode lead|20.45|20.34|14.07|14.14|
|OpenCode archiv lic|33.90|35.20|25.78|26.93|
|OpenCode error|15.94|15.44|11.39|11.84|
|OpenCode the|11.78|11.62|9.14|9.57|

Codex lead new-needle p95 is191.18 ->50.81ms, but n=3 and the unmapped sample includes a201.52ms maximum. Do not sell that as a stable app p95. Codex archiv lic new-needle p95 is80.82 ->55.49ms. OpenCode1GiB/2GiB archiv lic regresses to46.10/45.73ms median from33.90, despite modest gains on its other terms. A bounded256MiB setting is the justified next experiment, not an unbounded/larger map.

Every returned ID, hit map and text payload agrees across configurations and persistent-reader rounds. Persistent new-needle mmap0 actual misses are603/1094/77/685 on Codex lead/archiv lic/error/the;256MiB bypasses ordinary pager reads (0miss/1hit). Repeats at mmap0 already report0miss, so the repeat improvement is not proof of eliminated disk reads.

The implementation agent reports local scratch-WAL snapshot/next-transaction visibility/read-only rejection and inside-running-statement cancellation tests passing with256MiB mmap. This session did not independently run those safety tests. They remain distinct from real-data performance and exact-head app testing.

## Next-candidate correctness preparation

Prepared a deterministic real-data manifest with seed790633:96 unique patterns, including10 required queries x3 providers (30 exact cases) and86 additional patterns to validate on all providers. Families: prefix3+, compounds joined/split, multiword, literal percent/underscore, mixed ASCII case. At most256 rows/table were sampled read-only; no validation was run before the next candidate is supplied. Manifest: results/recall-patterns-next79.json, query-list SHA2560ea658d562e7b478fdc6d47edaefe35121a250041a975b6f97e72acff2da710c. Generator enforces at most128 patterns and preserves source/seed/hash for replay. Full sets, ranks/recency, order and top10 must remain equivalent at depth3000; failures/timeouts cannot be dropped.

The next focused run also needs an actual matched key sequence with current-generation cancellation/no-queue receipts and process rusage CPU, plus separate first-ever full completion. No such next-candidate measurement is claimed here. No final-map memo or production mmap setting was changed by these diagnostics.

## Artifacts and resource bounds

|diagnostic binary|SHA256|
|---|---|
|a2519de stage/mmap|619c3b0d48723ab5f347034b3b61175756da8ce30f415328ff0832e0fc0d23a1|
|79b170c stage/mmap|cb4141713af442cde39e5a646efb51d97695ade0e52cb9be1f6b4560446d16c6|
|79b170c extra persistent-reader mmap|caf767289919ace9e82c373e2bf60cb697e87c51d1410fa2e00206ff5e92ec30|

Raw files: profile79-{old,new}.json; mmap79-{old,new}.json; mmap79-persistent-new.json; corresponding logs/build manifests and memory CSVs. Test-only helpers and runners are saved alongside this report. The timed replica was checked against the real function before interpretation. Source production query code was not altered for profiling.

Peak watchdog used-memory samples: initial mmap675MiB, phase profile928MiB, persistent-reader mmap2685MiB. The13,500MB guard and1800s deadline bound every phase. No OOM or memory-limit kill. All diagnostic processes/watchdogs ended; the real-data Space remains running. No other Space/image was stopped/deleted and no index copy was made. Full app/catalog/migration and end-to-end acceptance remain outstanding on the next exact candidate.
