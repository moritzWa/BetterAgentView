# One lead pair: SQLite-step wall versus provider thread CPU

## Finding

The slow fresh reads in this bounded pair were largely CPU-accounted, not a large wall-only scheduling gap. The earlier 500 ms individual SQLite-step tail was **not reproduced**. This does not prove the cause of that historical sample, or establish a stable old/new speed difference.

| Head, fresh reader | Provider | Deep wall ms | SQLite-step wall ms | Whole-provider thread CPU ms |
|---|---|---:|---:|---:|
| exact 6ff54a7 | Codex | 228.21 | 139.48 | 220 |
| exact 6ff54a7 | OpenCode | 220.25 | 166.31 | 210 |
| exact ff4d908 | Codex | 87.81 | 69.30 | 90 |
| exact ff4d908 | OpenCode | 252.69 | 232.44 | 230 |

CPU is measured at provider-fetch boundaries, including copy, lowercasing, ranking and small counter-reading overhead. It is NOT exact CPU inside sqlite3_step. The CPU clock visibly advances in 10 ms increments despite advertised 1 ns resolution; short CPU deltas can exceed wall time. analysis.json includes only conservative CPU envelopes with a +/-20 ms allowance, not precise SQLite CPU claims. On fresh ff4 OpenCode the non-step wall budget is only 20.25 ms against 230 ms provider CPU, consistent with CPU-heavy work during the 232.44 ms SQLite steps.

## Actual statement work and first-touch effects

Both heads execute the same measured deep statement work: Codex 54,709 VM steps; OpenCode 55,084. FULLSCAN_STEP=0 and SORT=0 for both, one resumed statement each, 3000 visited rows per provider. This rules out a measured fullscan or SQLite sorter in these statements, not content-materialization amplification. The work counters do not measure cost per opcode or text bytes decoded.

OpenCode fresh: 3682 SQLite cache misses, 20,117 hits, about 15.28 MB thread rchar across 3736 read syscalls. Same-reader repeat: zero misses, 23,799 hits, about 198 KB rchar across 54 read syscalls. ff4 step wall drops 232.44 to 13.54 ms; old 166.31 to 13.20 ms. These are real connection-cache changes, not proof of physical-disk latency.

Codex uses the existing 256 MiB mmap. Fresh/repeat SQLite cache misses are zero and read_bytes zero, but first step wall remains 139.48/69.30 ms old/new versus 31.33/29.18 ms repeated. Mapped page access is not described by SQLite cache misses or read_bytes. A first-touch CPU/memory/content-fetch effect remains plausible; this job cannot isolate mmap faults from decoding or gVisor mapped-memory work.

Claude deep replays its nine-row complete prefix, with no deep statement and zero step wall. No provider was removed.

## Repeat and instrumentation-off control

One serialized interleaved order: old fresh, new fresh, old same-reader repeat, new same-reader repeat, old same-reader off, new same-reader off. Prefix caches are cleared between passes; SQLite readers are retained. Each pass executes actual fast_answer then deep_answer for lead, without the worker's idle timer or APP/UI collection.

| Head | Fresh traced total ms | Repeat traced ms | Repeat off ms |
|---|---:|---:|---:|
| 6ff | 467.33 | 76.69 | 61.19 |
| ff4 | 373.69 | 66.98 | 58.57 |

Off runs disable phase/counter capture but use the same diagnostic binary. They are later warmed passes, so the 15.50/8.41 ms trace-off differences are not isolated overhead estimates. There were no thousands of per-row CPU/rusage calls: only cheap existing Instant row-phase clocks and provider-boundary counter reads.

All six final full metadata/snippet signatures match, with 2510 history matches. Fast counts are [1,67,4]. This helper calls fast_answer without an eligible inventory filter; its retained fast prefix is 75 rows in ff4 for both Codex and OpenCode, versus the earlier inventory-aware worker's 300-row OpenCode prefix. Thus this is actual-method CPU attribution on exact heads, **not** a matched APP/worker completion acceptance sample. No artificial row cap or reduced database was introduced; all 3000 deep visits remain.

## Counter limitations

- CLOCK_THREAD_CPUTIME_ID succeeds but is empirically coarse here.
- RUSAGE_THREAD succeeds; all minor/major fault and voluntary/involuntary context-switch deltas are zero. These provide no usable attribution in this sandbox. A capability read also shows zero fault/switch totals.
- Per-thread schedstat is absent. Scheduler/runqueue time is unavailable.
- Thread io exists. read_bytes/write_bytes are zero, including when rchar/syscr rise. Zero does not establish zero underlying physical I/O or mmap paging. Small rchar/syscr include observer proc reads.
- No VFS wrapper is present. Actual SQLite page-read timings and mmap fault service times are unavailable.

## Next runtime target and acceptance

Recommend the runtime owner inspect FTS/external-content text fetch, substr/materialization and bytes touched per candidate, preserving all current results and ranking. CPU-heavy first-touch work plus unchanged VM counts is stronger evidence for that target than a scheduler-only explanation. This is a recommendation, not permission to change SQL or launch a sweep. No SQL variant ran.

Full matrix remains gated by the prior fresh-completion failures. The UI fa8 run proves bounded UI work only. Early-loading pinning and meaningful history-only late-ID timing remain explicitly deferred in FINAL_MATRIX_TODO.md. No merge/install/restart/live DB writes, index copies, resets or Space lifecycle changes occurred.

## Reproduction and artifacts

Exact baseline 6ff54a7e14534e10472e6e9978827b7a828c50f7 and candidate ff4d9082365476dcf3f1ed3d0f8983ecc15afee5, plus saved diagnostic patches. Full frozen real indices retained in local:bench-picker2; no cache flush attempted, so fresh means new retained reader, not host/page-cache cold. Builds and one job queued through heavy-job.py and guarded4 memory/deadline watchdogs.

Old binary SHA256 ec291e804dd70b05228c1e1c8a112412d95b21958f8df2e7b996e6b8a3bc3b91. New f24d530111441100ed606e442d470a8d5aa5bd78ecd0b0598fa71d6e254406fb. Previous binaries preserved. Source hashes matched after transfer. See results/stepcpu-{old,new}.json, stepcpu-analysis.json, build/source manifests, capabilities, run order, logs and memory CSVs. One pair only; no percentiles or causal old/new regression inference.
