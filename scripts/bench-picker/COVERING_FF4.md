# Full-corpus LZ4 covering payload: built, correct, slower

## Decision

Reject production adoption of this diagnostic layout. The matched actual worker regresses for both queries. There is no optional immediate-deep rerun, new build, integrated PTY or further microvariant sweep. The existing 35 ms input deadline is identical in BOTH arms; removing it would not isolate or erase the measured storage-layout gap.

| Query | Native first eligible ms | Covering first eligible ms | Native full map ms | Covering full map ms |
|---|---:|---:|---:|---:|
| lead | 2.92 | 4.17 | 178.74 | 252.91 |
| archiv lic | 5.92 | 7.60 | 121.70 | 170.42 |

Actual request-to-answer wall, all three provider workers concurrent, real 15,315 eligible IDs, real fast prefix and snapshot resume, no row reduction. Four full worker maps and the actual-row cancellation/recovery scenario match immutable metadata/snippet signatures. This is one pair per query, not a stable percentile or architecture-wide impossibility claim.

## Actual capacity admission, not maximum-rowid guessing

One queued read-only aggregate per provider ran AFTER the native worker proof, streaming in SQLite and retaining only scalar counts:

| Provider | Actual rows | Full text bytes | Root bytes | Maximum full text bytes |
|---|---:|---:|---:|---:|
| Claude | 280 | 162,914 | 13,440 | 27,885 |
| Codex | 42,805 | 154,994,499 | 2,011,835 | 120,547 |
| OpenCode | 630,233 | 675,546,446 | 18,906,990 | 729,332 |
| Total | 673,318 | 830,703,859 | 20,932,265 | 729,332 |

Conservative LZ4 bound N + floor(N/255) + 17 bytes per actual row = 845,407,927 bytes. Requested budget 2*(codec bound + root bytes + 96*actual count) + 1 GiB reserve = 2,935,699,264 bytes. This fits actual shared Linux free space, initially observed 3,716,808,704 bytes (3,733,532,672 immediately before queued construction). The earlier max-id/whole-FTS estimate was replaced; max(id) is NOT row count.

Guest df/statvfs returns bogus approximately 9 exabytes. The host guard used packaged Colima/Lima SSH to df /var/lib/containerd every two seconds, throughout the queued build/run. Observed free-space floor 2,998,509,568 bytes, safely above the 1 GiB reserve. No abort or cleanup needed. No resource blocker remains.

## Complete scratch payload, no corpus subset or RAM cache

One build with dev-only lz4 crate 1.28.1, lz4-sys 1.11.1+lz4-1.10.0 (C LZ4). Exact resolved lockfile is saved. The dependency is confined to this isolated diagnostic checkout, not production. Documented Rust 1.75 MSRV was NOT validated for the dependency closure.

Schema: payload(id INTEGER PRIMARY KEY, root TEXT, created_ms INTEGER, raw_len INTEGER, fulltext_lz4 BLOB), plus manifest. Each original document row appears exactly once, all providers, not only benchmark-query hits. Full raw bytes are compressed, not the 20k prefix. This retains literal hits after 20k and embedded NUL/invalid-tail bytes. No duplicated full/prefix plaintext column.

Build plus complete decode oracle: 7000.96 ms, excluded from query timings. Streaming source hash over id/root/time/full raw bytes matches streaming decoded-cover hash for ALL 673,318 rows. Memory is bounded to per-row compression/decompression buffers, never a whole-corpus collection.

| Provider cache | Compressed block bytes | SQLite file bytes |
|---|---:|---:|
| claude-history-search-v2-88ccc742ba945d29.db.lz4.db | 126,731 | 180,224 |
| codex-history-search-v2-e40aabef3a78e99e.db.lz4.db | 93,613,529 | 111,796,224 |
| history-search-v2-49ae3dbe0efe6393.db.lz4.db | 464,557,884 | 577,101,824 |
| Total | 558,298,144 | 689,078,272 |

All caches reside under /home/cua/covering-payload. Each file was built as a new private partial file, committed/closed, then renamed. Manifest pins original source path, source schema, content_generation=1, full row count/raw bytes and full roundtrip SHA256. Sources remain read-only; originals were never altered. Scratch uses journal/synchronous OFF because it is disposable and fully verified, not a production durability design.

## Query path and where the time went

Covering source SQL returns ONLY descending FTS rowids. A separate retained read-only connection and cached lookup statement fetch root/time/raw_len/compressed payload by original docid. There is no original documents cursor on a covering hit. Decode uses a reusable raw_len+1 buffer, LZ4 safe decode with exact output-length check, and appended NUL. Native SQLite strlike verifies all original patterns on the complete decoded bytes before the original 3000-qualified-row cap; rejects do not consume it, duplicates consume it before global dedup. Exact SQLite-character/NUL prefix and ASCII ranking follow. Existing snapshots, raw-scanned cursor and continuation prefixes remain active; cancellation is checked during reject loops and around payload reads.

| Deep covering phase | Whole provider wall ms | Thread CPU ms | Payload lookup + decode ms | Decode subset ms | FTS rowid step ms |
|---|---:|---:|---:|---:|---:|
| lead / Codex | 216.01 | 210 | 182.72 | 9.16 | 1.35 |
| lead / OpenCode | 158.54 | 150 | 149.61 | 1.71 | 1.47 |
| archiv lic / Codex | 133.27 | 130 | 91.26 | 3.95 | 1.69 |
| archiv lic / OpenCode | 90.42 | 90 | 71.48 | 1.38 | 2.61 |

SQLite stepping only the FTS rowid is cheap, but the additional per-posting covering lookup dominates. Decode alone is a small subset. Work was moved out of one statement, not removed. Therefore the low source SQL-step number must not be called a latency win.

Codex retains the real 75-row fast prefix; OpenCode retains 300. Deep reaches 3000 total visits per provider, with post-prefix native verification counts 2925/2700. Posting supersets and all final immutable maps match the native arm. Claude replays its complete prefix as before.

Configuration caveat: covering connection cache_size=-8192 (8 MiB), no explicit covering mmap, versus the existing source reader's 128 MiB cache and bounded v2 mmap (notably 256 MiB on Codex). This measures the implemented bounded covering configuration, not equal pager settings or an intrinsic impossibility for every compressed layout. No unrequested tuning loop was run after the regression.

## Measurement limits

- All worker samples run AFTER full cache construction/roundtrip, which warms shared OS/gVisor caches. Fresh means new retained connections, NOT cold storage. Native is first for lead, covering first for archiv lic. The build is excluded from request timers, but its warming cannot be undone or ignored.
- Both arms retain the exact 35 ms deadline. No native35-vs-cover0 comparison. Actual worker providers overlap; no provider-time sums are used as wall latency.
- Timed work includes verification, prefix, copy/lower and actual ranking. Map signatures are computed after completion. Full-corpus SHA is only in construction/verification, not query ranking.
- Provider thread CPU remains visibly 10 ms quantized and includes observer overhead. Full per-phase raw records are preserved; zero sandbox fault/switch/physical-read counters cannot prove absent I/O.
- Watchdog sampled aggregate Space memory peaks: binary build 2755 MiB, payload build plus worker run 615 MiB. **Per-process app RSS/peak RSS was not captured** (app_rss_mb=0 in the watchdog schema). These are sampled Space observations, not an invented process peak. No extra run was launched to fill this coverage gap.
- Worker history answers are measured, not UI render/EOF, typing/coalescing, migration or installed/live behavior. No full acceptance claim.

## Retention, cleanup and production feasibility

The user genuinely authorized narrow cleanup of this session's owned redundant artifacts. Owned diagnostic bin/source-overlay/archive directories were inspected; aggregate admission already passed, so removed path list is EMPTY and bytes freed are 0. Full frozen real indices, current baseline/candidate binaries, scripts and every raw report are preserved. No other agent, Space, image or corpus touched. Scratch cache (689,078,272 bytes) remains intact pending the parent's evidence-retention decision; do not delete it yet.

No install/merge/restart/production dependency or schema change. A promoted design would need an atomic generation-bound sidecar build while old search keeps serving, explicit fallback/rebuild on generation mismatch, and no mixed snapshots. This diagnostic fails explicitly on fingerprint mismatch, rather than implementing a full production fallback/migration path. Broad migration, query-pattern and fault recovery coverage would still be required.

## Artifacts

Binary SHA256 32522a629e29b441b0dec607e7909bdb8ea206cb2eec6421909d49bc9ef50d9a. Source hashes matched after transfer. COVERING_FF4.md, isolated dependency/source patch, covering_support.rs/covering_worker.rs, phase support, aggregate/disk-guard/build/runner scripts, resolved covering-Cargo.lock, raw build/worker/phase JSON/logs and memory/disk CSVs preserve the evidence. covering-analysis.json separates aggregate admission, full corpus proof and actual request measurements. All own test/watchdog jobs ended. Final matrix remains deferred, including pre-EOF selected-ID stability and actual history-only late-hit visibility.

## Retention decision after publication

The user then explicitly approved removing only the rejected three scratch payload files. Removed exactly /home/cua/covering-payload/claude-history-search-v2-88ccc742ba945d29.db.lz4.db (180,224 bytes), codex-history-search-v2-e40aabef3a78e99e.db.lz4.db (111,796,224), and history-search-v2-49ae3dbe0efe6393.db.lz4.db (577,101,824). Total logical file bytes freed: 689,078,272. Each exact path/size was checked before unlinking and absence verified after. No other cleanup. Original full indices, binaries, scripts, raw evidence and the running Space remain intact. The exact receipt is results/covering-retention-cleanup.json.
