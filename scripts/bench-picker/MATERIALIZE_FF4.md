# Exact ff4: original substr projection versus one raw-prefix variant

## Result

All prefix fixtures and all sixteen real-data ordered-row/full-metadata/snippet parity cases passed. Removing SQL substr alone is **not a clear general latency improvement** in this small diagnostic. Codex fresh SQLite-step time barely improves for lead and worsens for archiv lic; Rust prefix conversion consumes additional CPU. OpenCode samples improve, but one alternating-order pair cannot establish a reliable speedup or explain earlier 500 ms tails. No production patch, second variant or full matrix was run.

| Query / provider | Fresh SQL-step ms, current / raw | Repeat SQL-step ms, current / raw | Fresh whole-provider CPU ms, current / raw |
|---|---:|---:|---:|
| lead / Codex | 85.79 / 80.93 | 31.40 / 21.58 | 210 / 220 |
| lead / OpenCode | 106.74 / 73.12 | 10.44 / 10.79 | 150 / 110 |
| archiv lic / Codex | 61.39 / 67.77 | 23.56 / 17.32 | 150 / 170 |
| archiv lic / OpenCode | 37.80 / 29.60 | 15.50 / 11.41 | 80 / 70 |

Fresh Codex copy/prefix phase rises 3.05 to 14.97 ms for lead and 1.54 to 8.38 ms for archiv lic. OpenCode rises .83 to 2.00 ms and .57 to 3.01 ms. Those phases include raw prefix selection/validation plus the existing scratch copy. Thus less time in SQLite can shift work to Rust rather than remove it.

## Precisely what changed

One binary runs exact ff4d9082365476dcf3f1ed3d0f8983ecc15afee5 query construction, toggling only SELECT substr(f.text,1,20000) to SELECT f.text (and the corresponding d.text Scan projection if needed). Full SQL LIKE verification, metadata join, descending order and original per-predicate LIMIT 3000 remain unchanged. No MATCH superset or custom text matcher was used.

Raw ValueRef::Text bytes are borrowed. Prefix selection mirrors bundled SQLite substrFunc / SQLITE_SKIP_UTF8: stop at NUL, at most 20,000 character advances, consume a lead byte and, if >=0xC0, all following continuation bytes. ASCII first-20k fast path avoids inspecting or validating the rest of the text. Only the selected slice is UTF-8 validated; invalid bytes after the old prefix do not become a new error. Blob values are rejected as before.

Fixtures compare bytes to actual SQLite CAST(substr(CAST(blob AS TEXT),1,20000) AS BLOB), including empty/ascii, NUL, multibyte/emoji, a character crossing the byte boundary, 20k multibyte characters with invalid tail, invalid tail after 20k ASCII, invalid prefix, NUL before invalid bytes, and malformed continuation sequences. A SQL fixture confirms a LIKE hit after 20k still qualifies before LIMIT despite an unmatching displayed prefix.

## Rows, bytes and actual VM work

Each query/provider visits exactly 3000 SQL rows. All four current/raw fresh/repeat ordered full row-payload hashes and full metadata/snippet hashes match for every query/provider group. Rows are hashed before ranking, so parity includes candidates that do not match within the displayed prefix. This preserves recall, order, payload and snippets within the existing full-depth semantics.

| Query / provider | SQL raw bytes | Original prefix bytes | Original / raw VM steps |
|---|---:|---:|---:|
| lead / Codex | 28,986,018 | 28,869,558 | 50,376 / 47,374 |
| lead / OpenCode | 4,395,145 | 4,393,487 | 50,684 / 47,682 |
| archiv lic / Codex | 15,957,391 | 15,765,566 | 54,366 / 51,364 |
| archiv lic / OpenCode | 6,369,309 | 5,893,361 | 51,222 / 48,220 |

VM steps fall by 3002 in every group, consistent with removing the scalar projection. FULLSCAN_STEP=0 and SORT=0 throughout. Actual prefix bytes copied/ranked are identical. SQL-byte counts describe returned column bytes, not physical storage reads, decoded compressed bytes or total bytes touched inside FTS.

## Measurement scope and limitations

One bounded queued job, two queries, two providers, two SQL projections, fresh and same-reader repeat. Variant ordering alternates by query/provider. Separate connections are retained for each projection; fresh means a new reader, not flushed host/gVisor page cache. Sources are frozen full real Codex/OpenCode indices in local:bench-picker2. No DB copy/reset or Space lifecycle operation.

The helper calls actual scan_rows_resuming with no prefix and normal 3000 depth, retaining zero new rows as supported by exact ff4. There is no worker idle timer, eligible inventory, UI, priming, or migration in this diagnostic. Full row JSON/SHA hashing runs inside the visit/rank phase on both variants; Codex rank clocks around 99 to 134 ms include that deliberately expensive parity observer. Whole-helper times therefore are not APP latency or acceptance measurements. SQL-step clocks exclude that hash; provider CPU includes it. Do not compare whole-helper totals to prior APP/worker timings or relax the latency bars.

Provider-boundary CPU is coarse in observed 10 ms increments. It includes copy, lowercasing, ranking/hash and observer overhead, not exact CPU inside SQLite. schedstat remains unavailable; rusage fault/switch counters and read_bytes remain zero and cannot prove no paging or physical I/O. Cache/IO counters are preserved in raw evidence.

## Handoff

The isolated result does not justify shipping raw-prefix alone. Runtime owner has the actual timings, bytes and parity evidence to choose the next narrow target. A proposed MATCH plus exact native SQLite LIKE verification path is NOT implemented or tested here. No further variant/job started.

Existing full-matrix gate still fails. Early-loading selected-ID stability and meaningful history-only late-hit timing remain deferred in FINAL_MATRIX_TODO.md. Label .464 ms, generation-current worker 1215 ms and EOF+SQL1593 ms remain separate observations from the earlier fa8 run.

## Artifacts and identity

Binary SHA256 9880147071a3ba66312bf944703afaa5aa0c0e23549fd7a34f21b01d415c9b34. Exact diagnostic source hashes matched after upload; old binaries preserved. materialize-ff4.patch includes cumulative diagnostic-only clocks plus this projection variant; helper and phase-support files are saved beside it. results/materialize-ff4.json, analysis, source/build manifests, fixture/run logs and memory watchdog CSVs preserve raw evidence. Only the two focused tests ran, not the full Rust suite. No merge, install, restart or live DB write occurred.
