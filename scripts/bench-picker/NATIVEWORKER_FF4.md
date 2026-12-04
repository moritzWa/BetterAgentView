# Native MATCH/LIKE path in the actual concurrent picker worker

## Result and corrected gate

The actual worker reads providers concurrently. The previous arithmetic provider sum was NOT worker wall time and was not a valid rejection gate; MATCHVERIFY_FF4.md/status are corrected.

| Native mode | Query | Request to first eligible ms | Request to complete full map ms |
|---|---|---:|---:|
| Existing 35 ms input deadline | lead | 3.63 | 226.59 |
| Existing 35 ms input deadline | archiv lic | 6.32 | 159.89 |
| Queue-empty immediate deep, bench-only | lead | 3.87 | 103.30 |
| Queue-empty immediate deep, bench-only | archiv lic | 6.40 | 85.11 |

All four maps match the immutable baseline full metadata/snippet signatures. Immediate lead is borderline but does NOT pass <=100 ms. Existing-deadline samples still fail. No full matrix, deployment or integrated PTY test ran. Parent/runtime owner received these actual request-wall findings before any next work.

One new worker/retained-reader set per cell, no host/page-cache flush. Immediate samples ran AFTER existing-deadline samples and have warmer shared caches. The 123/75 ms differences are not the causal effect of removing 35 ms. One observation per cell; no p95 or production latency claim.

## Real path, not standalone provider sums

The build combines exact fa8 bounded-UI app/terminal sources with exact ff4 search sources and the isolated diagnostic native path inside actual fetch_rows_mode. The test invokes PickerSearch::start/request/poll with ALL three full provider indices and the real 15,315-ID eligible inventory. index_answers spawns actual scoped per-provider threads. No provider excluded and no row-depth reduction.

Fast phase retains Codex 75 and OpenCode 300 rows under real eligible filtering. Deep resumes the actual snapshot/continuation into 3000 total visits per provider. Claude's nine-row complete lead prefix is replayed; archiv lic is empty there. Actual deep totals:

- Existing deadline lead: Codex 189.67 ms and OpenCode 177.77 ms concurrently, not summed.
- Existing deadline archiv lic: Codex 122.91 ms, OpenCode 115.75 ms.
- Immediate lead: Codex 95.06 ms, OpenCode 60.09 ms.
- Immediate archiv lic: Codex 78.00 ms, OpenCode 38.19 ms.

Request-to-first eligible is a worker history answer, not a label-only UI answer. No UI echo, render or inventory-EOF latency is measured here. The fa8 source is compiled but the PTY is not driven. Earlier fa8 label .464 ms, generation-current worker 1215 ms and EOF+SQL1593 ms remain separate evidence.

Native MATCH uses the single documents payload read, borrowed exact sqlite3_strlike verification before the original per-predicate cap/global dedup, and SQLite-exact prefix ranking from MATCHVERIFY_FF4. Raw scanned rowid is tracked during rejected rows; qualified counts/continuations remain distinct. Safe ASCII-alphanumeric terms only; original Scan/unsafe terms fall back. Added guards fall back for NUL in original needle/pattern, SQL LIKE pattern-length limit, and absent/non-default trigram/detail-none schema. The focused fixture still passes. These guards are diagnostic implementations, not a reviewed production integration.

The only idle change is cfg(test): recv_timeout sees zero duration once its queue is empty, so queued input is still handled first. Production constant remains 35 ms.

## Cancellation and correctness

An independent, untimed cancellation scenario arms a channel/condition-variable barrier AFTER a real SQLite row enters. The real worker requests lead, waits for that deterministic entered signal, then requests archiv lic and releases blocked provider rows. This proves cancellation during actual work, not merely cancelling a request before it starts. Only current archiv lic generation was accepted; the complete map matches immutable truth. Zero stale receipts happened to be emitted in this sample, so zero rejected receipts is not falsely called proof that the discard path received a stale answer.

No synthetic timing threshold is embedded in this correctness test. Existing prefix/limit fixture covers NUL, Unicode/invalid tails and an after-20k qualifier consuming the cap; all focused cases pass. No full Rust suite rerun.

Signatures and structured receipts are computed/stored after the request-completion timer. There is no full-row SHA observer in timed ranking. Provider phase records may include post-answer one-row priming (limit=1); these must not be added to the completed request latency. Raw phase/CPU counters retain the same sandbox limitations as STEPCPU_FF4.md.

## Covering payload preparation only

No scratch schema or codec dependency was built. Frozen full v2 files total 1,726,263,296 bytes. Guest statvfs/df reports a bogus approximately 9-exabyte capacity. The real shared Linux VM filesystem was checked read-only with packaged colima/Lima SSH: 63,088,406,528 total bytes, 3,716,808,704 bytes available on /var/lib/containerd.

A deliberately conservative full-corpus compressed-layout envelope is 2x logical index bytes plus 96 bytes per maximum rowid: 5,289,704,800 bytes, plus a separate 1 GiB reserve. Maximum rowid is an upper bound, NOT an actual row count (OpenCode has gaps); no compression ratio or actual compressed size is claimed. The requested 6,363,446,624-byte headroom exceeds observed free space by 2,646,637,920 bytes. Therefore a full cache build is not admitted by this guard. No other Space/image/user data was deleted. A smaller honest bound could be established later from measured corpus bytes/row counts, but has not been measured here.

Proposed design stays full-corpus/on-disk FULL text plus root/time, LZ4 block payload, reusable decompression buffer plus NUL, exact full-text native verification before 3000 qualified rows, no documents cursor on payload hits. Prefix-only storage would be incorrect. lz4 codec/MSRV choice remains preparation; no dependency change was made.

## Artifacts

Binary SHA256 11e2c920fd63d55e62c90f5980d382cbb0be93ff29da259fccbb67f7d0474301. Hash-matched sources/patch/helpers, build/runner, raw nativeworker-ff4.json and phase log, fixture/test logs and memory watchdog CSVs are saved. The native worker query-support file records additional guards separately from the earlier immutable MATCHVERIFY helper. All data remain read-only and full indices/older binaries are preserved. Build/run were queued and bounded. Own test and watchdog processes have ended; no install/merge/restart occurred. Final matrix remains deferred, including pre-EOF selection stability and actual history-only late-hit timing.
