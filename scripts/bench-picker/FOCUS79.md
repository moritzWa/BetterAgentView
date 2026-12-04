# Focus79: a2519de vs 79b170c, real-data Rust worker only

**First eligible streaming improves; complete-answer tails still miss 100 ms. No full harness or install.** The parent keeps f633a7080a2741f8751b3f9c65514fd932ea1a9a as the app candidate. f633 adds catalog/UI diff loading and incremental merge behavior, which these **79 worker/query probes do not measure**. Retrieval and worker query code are unchanged between those heads, so this profile remains useful, but is not exact-f633 app, catalog-readiness, migration or UI evidence.

## Method

- Full existing v2 Claude/Codex/OpenCode indices in local:bench-picker2, all three providers. No index mutation, copy, source refresh, migration, model call, app run or full PTY harness. All builds/runs queued and bounded by a memory watchdog.
- Matched cfg(test)-only ignored Rust probes. Old runtime a2519de, new runtime79b170cd43e97ed033612f5f1ba323bdb9500cec. Baseline provider reads stay serial; candidate uses its real scoped concurrency and streaming implementation. Original final fold order is Claude/Codex/OpenCode.
- Exact eligible inventory: 15,315 IDs from the existing hidden registry plus the real provider file catalogs. It matches the full picker inventory used in FIX4. A nonempty hit map is **not** meaningful unless it contains an eligible ID.
- Eight new worker instances per binary. Every worker retains its provider connections/caches across requests. Each of lead, archiv lic, error, the is first requested once per worker; initial query order rotates between trials. These first-time samples are not previous-needle cache hits. They have warm OS caches and fresh worker/SQLite state; the first needle additionally pays provider connection initialization. They are not disk-cold results.
- Two repeated cycles of the same four whole queries, then a separate isolated backspace schedule. Every query waits for explicit completion before the next. No realistic-typing/coalescing or UI frame-latency claim follows from these worker receipts. No picker warm-on-open priming call is made.
- First means receipt of a current-generation answer containing an actual eligible ID. Poll interval200 microseconds. Complete means explicit complete Done, not input echo or a partial. Timing ends before signature/truth work. All208 complete maps per binary were signed over full IDs, distance/partial/recency metadata and checked against independent3,000-row deep truth after timed work. Eligible text-result top10 is checked separately; this is not a rendered title-priority UI top10 test.

## Aggregate worker receipt milliseconds (p50 / p95 / max)

| phase | old first eligible | new first eligible | old complete | new complete |
|---|---|---|---|---|
| first_time | 8.42 / 18.05 / 28.28 (n=32) | 3.02 / 11.26 / 18.71 (n=32) | 156.90 / 411.57 / 675.65 (n=32) | 127.58 / 230.30 / 428.27 (n=32) |
| repeat | 10.43 / 39.53 / 40.80 (n=64) | 1.72 / 11.93 / 12.59 (n=64) | 126.91 / 193.39 / 330.92 (n=64) | 130.87 / 217.59 / 314.29 (n=64) |
| backspace | 8.59 / 37.88 / 39.87 (n=112) | 2.13 / 11.39 / 13.78 (n=112) | 119.70 / 215.31 / 251.71 (n=112) | 103.96 / 187.68 / 225.53 (n=112) |

## Whole-query measurements

| phase / query | old first eligible | new first eligible | old complete | new complete |
|---|---|---|---|---|
| first_time / lead | 9.85 / 24.71 / 28.28 (n=8) | 2.53 / 6.83 / 7.78 (n=8) | 165.38 / 507.71 / 675.65 (n=8) | 150.31 / 336.67 / 428.27 (n=8) |
| first_time / archiv lic | 8.07 / 17.42 / 18.04 (n=8) | 8.98 / 16.48 / 18.71 (n=8) | 161.14 / 427.09 / 558.26 (n=8) | 131.81 / 258.24 / 307.13 (n=8) |
| first_time / error | 7.69 / 14.76 / 15.00 (n=8) | 1.94 / 7.68 / 8.11 (n=8) | 98.04 / 228.29 / 291.56 (n=8) | 78.31 / 131.57 / 145.49 (n=8) |
| first_time / the | 3.92 / 14.34 / 14.63 (n=8) | 1.89 / 7.56 / 7.81 (n=8) | 87.15 / 180.34 / 220.92 (n=8) | 75.35 / 112.67 / 127.41 (n=8) |
| repeat / lead | 15.47 / 19.40 / 27.37 (n=16) | 1.78 / 2.62 / 2.85 (n=16) | 156.80 / 207.32 / 330.92 (n=16) | 139.28 / 260.32 / 314.29 (n=16) |
| repeat / archiv lic | 38.77 / 40.58 / 40.80 (n=16) | 11.58 / 12.43 / 12.59 (n=16) | 189.15 / 195.48 / 200.33 (n=16) | 150.64 / 219.64 / 270.55 (n=16) |
| repeat / error | 4.93 / 6.33 / 6.35 (n=16) | 1.03 / 1.82 / 1.96 (n=16) | 88.83 / 96.65 / 100.84 (n=16) | 52.20 / 75.35 / 134.85 (n=16) |
| repeat / the | 3.27 / 5.41 / 5.62 (n=16) | 1.21 / 2.02 / 2.48 (n=16) | 77.20 / 82.00 / 82.31 (n=16) | 69.31 / 104.09 / 138.33 (n=16) |

First-time aggregate completion improves but still has p95230.30 ms and max428.27 ms. New lead median150.31 ms and archiv lic131.81 ms already exceed100 ms before any UI apply/draw cost. Repeats also miss; memoizing final maps could help those repeats but cannot solve a first-ever query. The parent chose not to add a final-map memo at this stage.

## Exact projected-empty regression cases

Eight fresh candidate workers each run archiv -> archivl -> archivli -> archivlic -> archivlich -> archivlicht, then archiv li -> archiv lic -> archiv lich -> archiv licht. This is a **seeded prefix transition**, not first-ever whole-query coverage. Every Done receipt records full/eligible hit counts and provider composition in focus79-projected.json. No nonempty-map/zero-eligible receipt occurred in any of the80 requests. No such receipt is counted as meaningful.

| query | first eligible p50/p95/max ms | complete p50/p95/max ms |
|---|---|---|
| archiv | 2.92 / 3.78 / 3.87 | 101.72 / 216.43 / 275.59 |
| archivl | 3.25 / 4.42 / 4.66 | 50.97 / 64.26 / 70.53 |
| archivli | 1.11 / 3.09 / 3.51 | 47.56 / 68.52 / 72.69 |
| archivlic | 1.32 / 1.94 / 2.07 | 51.28 / 63.95 / 65.15 |
| archivlich | 2.21 / 4.61 / 5.24 | 63.55 / 74.23 / 78.22 |
| archivlicht | 1.53 / 2.36 / 2.51 | 67.11 / 75.77 / 79.26 |
| archiv li | 8.70 / 10.55 / 10.89 | 8.71 / 10.55 / 10.89 |
| archiv lic | 7.80 / 10.25 / 10.39 | 128.70 / 198.94 / 231.94 |
| archiv lich | 6.51 / 7.44 / 7.45 | 114.57 / 160.96 / 162.91 |
| archiv licht | 4.03 / 4.77 / 4.84 | 5.23 / 6.08 / 6.18 |

All80 projected-case complete signatures and eligible top10s match independent truth. This verifies worker eligibility/streaming for the real sparse cases. It does **not** verify the app holding old rows, rendering Searching, preserving selection or catalog readiness; exact-f633 UI testing remains outstanding.

## Exact tail profile already available

- Candidate trial0 lead: Claude deep0.025 ms, OpenCode170.82 ms, Codex370.91 ms; merged deep372.21 ms. The worker also waits35 ms after the fast stage. Full completion is bounded by the slowest provider, not the sum, but concurrent I/O/CPU does not make the slow provider cheap.
- Trial0 archiv lic: OpenCode deep209.12 ms, Codex257.87 ms; merged258.91 ms. Provider timings for all requests are preserved in perf-focus79-new.log.
- Independent Rust diagnostic, v2 archiv lic total fetch_rows / rank_row: old OpenCode164.94/14.98 ms, new163.88/13.61; old Codex133.48/28.88, new125.41/28.55. These are separate diagnostic connections and one sample per provider, not the worker's warmed distributions. SQL step/text construction costs are not yet separated; the next requested profile handles that rather than guessing from the residual.
- First-time sample counts are only8 per query; first worker/query tails remain visible rather than excluded as warm-up. Binary order is old then new, so do not interpret small differences as a randomized crossover experiment. The median and p95 full-completion misses are large enough that no acceptance success can be inferred.

## Correctness and identity

The original27 provider/query legacy-v2 comparisons all pass for both binaries. Added archiv lic yields30/30 per binary. Exact full sets, ranks, order and top10 match. Old/new worker final maps also match the same independent deep semantics for every recorded receipt, not only the last repeat. Raw signatures, counts and top10s are in focus79-{old,new}.json and focus79-analysis.json. No recall was reduced.

| diagnostic artifact | SHA-256 |
|---|---|
| a2519de main focused binary | 56d0878319b1f44e01b0b93919521be135c50504c155a3e82b65b084d4c0c305 |
| 79b170c main focused binary | 3621e3f815ef29c5aba1b24ddca3cad990dc9e6198203a1cbc9accc024b646f4 |
| 79b170c additional projected-receipt trace binary | 62fc168d7c89deeb7faa54b37402cfa136ddaed08796bb58d2799cc9228495b6 |

The additional projected binary changes only cfg(test) diagnostics/schedule/receipt recording. No production query code changed. Native background build/run completion woke this session automatically; original focus79-status.json is finalized atomically. The subsequent authorized phase-split diagnostic has a separate profile79-status.json and is not a full worker sweep.
