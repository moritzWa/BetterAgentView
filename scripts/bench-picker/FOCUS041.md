# FOCUS041: exact 79b170c versus 041df39

**041 improves completion but still fails the 100 ms bar. Do not run the full harness yet.** First-ever complete p95 falls from 277.02 to 182.07 ms, with a 314.06 ms maximum. First meaningful eligible answers remain fast. All 576 cross-head provider/schema/query comparisons preserve full IDs, ranks, recency, snippets and order. One legacy/v2 mismatch already exists in both heads; it is not a new regression.

No implementation was merged or installed. The parent owns PR #114 (picker latency), further changes, full-harness approval and shipping.

## Exact sources and method

- Baseline: 79b170cd43e97ed033612f5f1ba323bdb9500cec. Candidate: 041df3995ed89bbef5ec4d1f75558f0c7328112c. Runtime code is unchanged in each diagnostic source tree. Only cfg(test) includes were added. Patches, probe hashes and source hashes are in results/focus041-sources.json and focus041-{old,new}.patch.
- Candidate includes v2-only 256 MiB mmap, snapshot-validated partial/full-prefix resume, SQL last-row cursors and per-predicate counts, safe within-AND predicate simplification, and the input-anchored 35 ms deep deadline. This comparison measures their combined effect, not each change alone.
- Full existing Claude, Codex and OpenCode indices in local:bench-picker2. Exact source-derived provider paths appear in the raw worker logs. Legacy and v2 files remain unmodified. No copied index, Space restart, refresh, migration, model call or app/PTY run.
- Actual eligible inventory: 15,315 IDs from the existing hidden registry and provider file catalogs. Eligibility is not replaced by all indexed roots. Provider final fold order remains Claude, Codex, OpenCode.
- Eight fresh workers per source. Each retains provider connections/caches across its schedule. Four first-time whole queries rotate order, then two repeat cycles, then isolated backspaces. Every query waits for an explicit complete receipt. No warm-on-open priming call. OS caches remain warm; this is not disk-cold testing.
- First meaningful means a current-query answer with at least one eligible ID, not input echo or a stale/nonempty-but-ineligible map. Poll interval is 200 microseconds. Complete means explicit complete Done. Signatures and independent 3000-row truth checks run outside timed intervals.
- Worker phase runs old then new; projected and typing run new then old; recall runs old then new. This is not a randomized crossover. Preserve first-worker tails. Small differences cannot establish causation.

## Worker receipt latency

Milliseconds, p50 / p95 / max.

| phase | old first eligible | new first eligible | old complete | new complete |
|---|---|---|---|---|
| first-ever whole query, n=32 |3.08 /12.57 /16.99|2.70 /11.73 /15.86|127.22 /277.02 /366.32|93.32 /182.07 /314.06|
| repeat, n=64 |1.88 /12.17 /12.66|1.99 /12.01 /12.45|123.97 /226.81 /309.47|95.97 /157.29 /251.77|
| isolated backspace, n=112 |2.26 /11.60 /17.56|1.97 /11.65 /19.20|100.63 /184.54 /195.89|77.60 /133.64 /201.81|

First-ever means first request of each whole query in that fresh worker. Only the first needle per worker also pays connection initialization. It does not mean a cached prefix or a repeated final map.

| first-ever query, n=8 each | old complete p50 /p95 /max | new complete p50 /p95 /max |
|---|---|---|
|lead|143.09 /296.66 /366.32|114.18 /251.82 /314.06|
|archiv lic|146.03 /279.33 /283.36|107.34 /201.23 /234.76|
|error|81.57 /126.97 /139.99|69.46 /117.97 /138.75|
|the|78.98 /108.96 /120.75|57.30 /94.54 /104.69|

Lead and archiv lic still exceed 100 ms even at their first-ever medians. No final-map memo was added; these first-ever results would not be rescued by repeat-only memoization. Detailed per-query first/complete distributions are in FOCUS041_TABLES.md.

### Exact 80-request projected-empty chain

Eight fresh workers per source each run archiv, archivl, archivli, archivlic, archivlich, archivlicht, archiv li, archiv lic, archiv lich, archiv licht. This seeded-prefix sequence is separate from first-ever whole-query evidence.

- New first eligible p50 /p95 /max: 3.67 /7.92 /9.81 ms. Old: 3.39 /9.15 /11.75 ms.
- New complete: 55.10 /128.30 /202.20 ms. Old: 58.95 /142.89 /260.46 ms.
- Zero nonempty-map/zero-eligible receipts, zero missing meaningful answers, and all 80 full final signatures match original79 truth including snippets.
- This is worker evidence only. No rendered Searching state, selection, stable popup height or empty-frame behavior was tested here.

## Matched typing, generation cancellation and CPU

Three fresh workers per spacing/source. Each issues 18 queries: lea, lead, arch, archi, archiv, archiv-space, archiv l, archiv li, archiv lic, backspaces to archiv, err, erro, error, the, lead, archiv lic. Spacing is anchored to each sequence's input schedule, not delayed until a reply. Separate zero-spacing bursts issue all 18 requests without waiting.

Raw Done receipts are drained directly, before poll filtering. Every receipt records its actual generation, needle, current request, latest generation, acceptance, eligible count and latency. The real accepts guard decides acceptance.

| spacing | old first eligible p95 | new first eligible p95 | old/new skipped | old final-after-last-key p95 | new final-after-last-key p95 |
|---|---|---|---|---|---|
|60 ms|8.87|8.11|0/54,0/54|273.91|194.14|
|90 ms|9.99|10.06|0/54,0/54|242.81|190.09|
|120 ms|11.97|12.47|0/54,0/54|139.17|134.63|
|0 ms burst|13.25|13.04|51/54,51/54|143.17|139.55|

All 162 realistically spaced inputs per head produced a current meaningful answer. The burst intentionally coalesces 17 intermediate requests per sequence. All 12 final maps per head match direct deep truth including snippets, and that truth is identical across heads.

The candidate produced one stale raw receipt during a 120 ms sequence. The real acceptance guard rejected it. Zero stale receipts were accepted. Zero accepted nonempty-but-ineligible maps occurred. Candidate request-call p95 stays below 0.07 ms at realistic spacing, with a 0.123 ms maximum. No observed final key waited for 18 full scans to finish: the burst's final complete p95 is 139.55 ms. **Internal SQL-dispatch counts were not instrumented**, so this is observed coalescing/final-response evidence, not proof that no superseded message was ever visited internally.

Process CPU comes from getrusage(RUSAGE_SELF). It includes worker threads and the diagnostic collector/receipt JSON work during the sequence. It excludes final signatures, truth and teardown. It is not a pure worker-only profile and is not GUI CPU.

|spacing|old user CPU median|new user CPU median|old system CPU median|new system CPU median|
|---|---|---|---|---|
|60 ms|1050|1240|120|150|
|90 ms|1690|1880|130|110|
|120 ms|2140|2230|140|170|
|0 ms burst|190|160|10|20|

**No CPU reduction is established for realistic typing.** The candidate uses more user CPU in these small matched samples. Earlier deep work from the input-anchored deadline is a possible cause, not a measured attribution. Do not infer lower CPU from lower isolated completion latency. CPU and wall p50/p95/max for every spacing are retained in the detailed tables.

## Full recall, metadata, snippets and ordering

The unchanged manifest contains 96 patterns, seed 790633, with 10 required queries plus prefix, compound joined/split, multiword, literal percent/underscore and mixed ASCII case families. Query-list SHA256: 0ea658d562e7b478fdc6d47edaefe35121a250041a975b6f97e72acff2da710c.

Each head searches all 96 patterns on three providers and both schemas, at the original 3000-row depth. Read-only connections and a 12-second per-query cancellation deadline bound work. Every query finished with status done. Failures/timeouts were not dropped.

- **576/576 cross-head comparisons pass**: ID sets, counts, full distance/partial/recency/snippet signatures, full order and top10. Legacy79 equals legacy041; v279 equals v2041.
- **288/288 worker final maps pass**: 208 whole/repeat/backspace plus 80 projected requests, not merely the last result for each query. Full metadata/snippet signatures match original79 and each head's independent deep truth. Eligible top10 matches truth.
- **30/30 required provider/query legacy/v2 cases pass per head.** The required queries are archiv lic, archivlicht, archiv licht, lead, error, the, kepler, opencode agentview, err, arch.
- **287/288 legacy/v2 comparisons pass per head. One preexisting mismatch remains visible.** Codex eNvIrOnMeNt returns 2466 sessions on legacy and 2469 on v2 in both79 and041. Full order and top10 differ. Do not label all migration recall comparisons green.

### Preexisting Codex environment difference

A bounded read-only SQL diagnostic records the existing candidate-query shapes. Legacy runs one OR MATCH over environment plus its four split phrases, capped at 3000 total rows. V2 runs five independent LIKE predicates, each capped at 3000 rows. Their union has 3033 rows, contains all 3000 legacy rows, and adds 33 candidate rows. Those extra candidates can change ranked sessions. The row IDs, roots, text hashes and predicate counts are in results/focus041-legacy-diagnosis.json.

The two schemas' split semantics and row budgets differ before this candidate. This SQL comparison does not reproduce Rust ranking independently, so it does not assign each of the three extra sessions to a particular candidate row. The native full-answer signatures prove that the divergence is identical on original79 and041. No production fix or reduced row budget was introduced to hide it.

## Artifacts, bounds and remaining gates

Diagnostic executable SHA256:

-79: b90ec40ff64eb146a965f4a57d912de4b57b24bb08e2dec402730a17cf524e40
-041: a07c088f0c18676767833a8a5dd26fc4a7afa881ff188067fa545c27ebc4a680

Builds force the relevant crate to rebuild, parse the exact test executable from Cargo JSON, and copy it to a distinct immutable path. Shared target cache does not decide which binary runs. Host/Space source and probe SHA256 values were checked before builds.

Raw files: focus041-{old,new}.json, projected/typing/recall JSON, all logs, provider perf traces, build041.json, source manifests, memory CSVs and focus041-analysis.json. Test-only probes, patches, build/run/analyze scripts and detailed tables are committed alongside this report.

All phases used heavy-job.py --wait, the existing guard, a 13,500 MB memory limit and 1800-second outer deadline. Worker/typing/recall subprocesses have 650-second limits. Peak sampled used memory: build2674 MB, run1368 MB. No watchdog/OOM failure. All diagnostic processes and watchdogs ended. The prepared data Space remains running. No other Space/image was stopped/deleted, no index was reset and no data copy was made.

**Acceptance is still outstanding.** Meaningful worker answers plausibly clear first-answer bars, but complete bursts and first-ever tails do not clear 100 ms. App catalog readiness, title-priority ordering, migration behavior, UI stretch, selection stability, intended-ID Enter and geometry were not exercised in this focused run. A full PTY harness requires the parent's approval after a candidate plausibly clears the unchanged focused bars. Nothing here authorizes merging, installing or claiming the picker fixed.
