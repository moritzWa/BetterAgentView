# RESUME041: the same new-query tail, from input to collector

**The tail is inside the first deep provider read, not an extra worker/collector delay. The resumed row-ID constraint does not reverse the SQL join.** One genuinely new lead query takes 250.97 ms in the traced worker: deep dispatch at35.22 ms, Codex deep214.43 ms, final send250.64 ms and collector250.97 ms. All actual worker readers report the intended256MiB mmap setting.

The earlier roughly50ms Codex estimate came from repeated or already-used readers. It is not a safe estimate for a fresh worker's first full-depth read. A fresh direct full read also takes220–258ms without resume. Repeats fall to45–60ms. No production fix, CROSS JOIN change, full worker sweep or PTY harness was run.

## Exact sample and instrumentation

Runtime source:041df3995ed89bbef5ec4d1f75558f0c7328112c. This follow-up used one queued test-binary build. The exact actual fetch_rows_resuming method has cfg(test)-only conditional clocks; no timed SQL replica substitutes for it. The worker uses its real request channel, provider connections, scoped threads, eligibility, fast/deep logic, cache continuation, result channel and acceptance guard.

The primary test makes four fresh worker instances. Each receives one previously unrequested whole lead query. It runs trace OFF, ON, ON, OFF. No warm-on-open prime and no earlier query in that worker. Inventory remains the real15,315 eligible IDs. Full Claude/Codex/OpenCode indices are unchanged and read-only. OS caches were not flushed.

Events share one monotonic Instant origin. Input.request, worker receive/selection, reader-open readback, provider start/first-eligible/end, fast sends, deep wait/dispatch, prefix validation, actual fetch phase timers, joins, final send and collector receive are captured in memory. JSON/Markdown files are written after the query. The detailed tables retain every event, including post-final priming. No UI-applied timestamp exists in this worker-only test.

Source/probe hashes and the full test-only patch are saved. Executable identity is in results/resume041-build.json. All four final full metadata/snippet signatures equal original79 truth.

## One failing query, fully accounted

Trial1, genuinely new lead query, milliseconds after Input.request:

| milestone | timestamp |
|---|---|
|worker receives request|0.103|
|worker selects request after queue drain|0.104|
|all three real readers opened/configured|1.120|
|first eligible collector receipt|2.30|
|fast providers joined|9.613|
|deep idle wait requested|9.639, for25.361ms|
|deep dispatched|35.224|
|OpenCode deep provider starts|about35.46|
|Codex deep provider starts|about35.52|
|Claude deep finishes|35.552|
|OpenCode deep fetch finishes|202.415|
|Codex deep fetch finishes|249.957|
|all deep providers joined|250.060|
|final result sent|250.637|
|collector receives complete result|250.965|

The outer request timer records250.968ms. The few microseconds between its origin and Input.request do not explain the tail.

The arithmetic is35.22ms until dispatch, about214.43ms in the slowest provider, about0.98ms in provider cleanup/join/final merge, and0.33ms from final send to collector. No large interval remains unaccounted after result generation.

### Actual deep phases inside that same sample

| provider | fetch total | SQLite step | String get/copy | ASCII lowercase | rank/replay | prepare | snapshot begin/token | SQLite hits/misses |
|---|---|---|---|---|---|---|---|---|
|Claude|0.058|0|0|0|0.019|0|0.0018/0.0148|1/0|
|OpenCode|166.950|133.127|14.476|14.908|2.959|0.026|0.0032/0.0396|18870/3525|
|Codex|214.431|163.115|19.917|16.014|13.723|0.055|0.0013/0.0130|1/0|

Fast prefixes are actually used:300 OpenCode rows,75 Codex rows and9 already-complete Claude rows. Snapshot generation is1. There is no failed generation validation or fallback restart in this sample. It is not cached-narrowing work from a previous needle.

The second traced fresh-worker query takes169.58ms. Its Codex deep fetch takes131.89ms: step89.99, String copy15.06, ASCII lowercase14.39 and rank11.47ms. OpenCode deep takes38.49ms: step34.45, copy0.72, lowercase0.46 and rank2.21ms. The entire second timeline is retained too.

Clocks record elapsed wall time within each region. SQLite step can include internal work, page handling and scheduling. Copy/lower phases can include allocation, memory first-touch and scheduling. This run does not identify each OS fault or system call. SQLite CACHE_HIT/MISS counters are actual db_status deltas, not VFS counts. Codex0misses under mmap is not evidence of no paging or zero copy cost.

## Ruled out in the measured sample

- **Missing mmap configuration:** every actual worker reader reports268435456 bytes and cache_size-131072, including OpenCode. Direct readers report the same values. SQLite may still serve data beyond the bounded map through its pager.
- **Unexpected35ms after fast:** fast finishes around9.61ms; the requested wait is only25.36ms. Deep begins near35.22ms from input, not44.6ms.
- **Scoped provider serialization:** all deep providers start near35.5ms. The worker waits for the slowest, not the sum. Claude finishes in0.06ms and is not a hidden long provider.
- **Connection opening:** all reader-open events finish by1.12ms. A cheap open does not warm every page the later deep read will touch.
- **Explicit snapshot overhead:** begin/token work totals about0.014ms on Codex and0.043ms on OpenCode. Prepare is below0.06ms. These measured setup phases do not explain hundreds of milliseconds.
- **Collector or UI:** final-send-to-collector is0.33ms. The test has no UI apply/draw stage and makes no UI claim.
- **Priming before this request or final send:** this fresh worker has no prior query or explicit prime. Rolling trigram priming starts only after the final answer is sent. The test cancels and joins its worker after receiving the final answer. It cannot prove priming never delays a later request in a multi-query app session.

## Small trace-off control

| fresh-worker trial | trace | first eligible | complete |
|---|---|---|---|
|0|off|3.549|290.669|
|1|on|2.303|250.968|
|2|on|1.967|169.585|
|3|off|1.998|135.215|

The trace-off path skips per-row clocks, trace JSON and reader-configuration logging. Test-only conditional branches remain compiled. Two samples per condition do not measure a precise observer penalty. The control does show that large first-read tails exist without tracing. Do not average away the monotonic cache/order effect or claim the clocks are free.

## Recorded SQL plans reject join reversal

The small direct diagnostic captures the exact full and resumed SQL, bound values and EXPLAIN QUERY PLAN outside measured reads. Full-depth limits stay3000, with original per-predicate counts and the fast75/300 prefix. Exhausted Claude predicates execute no resumed SQL.

|query|full FTS idxStr|resumed FTS idxStr|join order|
|---|---|---|---|
|lead|192:L0|192:L0<|FTS f, then documents d primary-key lookup|
|archiv lic|192:L0L0|192:L0L0<|FTS f, then documents d primary-key lookup|

For lead the full plan is SCAN f VIRTUAL TABLE INDEX192:L0, then SEARCH d USING INTEGER PRIMARY KEY(rowid=?). Resume keeps that order and adds the rowid upper-bound marker to the FTS idxStr. Archiv lic behaves the same with two LIKE constraints.

**The conditional CROSS JOIN experiment did not run.** Its gate required a recorded resumed plan beginning with SEARCH d. No such plan occurred. Do not apply CROSS JOIN to fix a join reversal this run did not observe.

## Direct full versus fast+resume controls

Only lead and archiv lic were measured. Every provider/mode/style/query group opens one fresh reader and then repeats twice on that same reader. The resumed group's fast75/300 and deep3000 share the reader. Full groups have no fast read. No idle35ms delay appears in these direct calls. Plan/signature work runs after timed calls and provider barriers.

Deep elapsed milliseconds, first call /repeat1 /repeat2:

|query/provider/mode|full3000|fast-prefix then resumed3000|
|---|---|---|
|lead/Codex/solo|220.11 /52.92 /44.68|78.16 /45.20 /42.18|
|lead/OpenCode/solo|24.01 /13.19 /13.52|19.94 /11.43 /11.30|
|lead/Codex/concurrent3|258.08 /60.05 /54.52|236.74 /56.19 /54.06|
|lead/OpenCode/concurrent3|199.88 /24.55 /22.98|65.21 /20.02 /18.79|
|archiv lic/Codex/solo|78.91 /50.85 /49.58|74.29 /49.87 /47.06|
|archiv lic/OpenCode/solo|33.60 /25.73 /25.78|29.59 /23.05 /24.14|
|archiv lic/Codex/concurrent3|95.37 /65.88 /62.65|82.85 /61.60 /63.39|
|archiv lic/OpenCode/concurrent3|61.14 /40.84 /38.74|41.76 /35.59 /34.67|

These first calls are fresh SQLite connections with warm OS caches, not an OS-cold benchmark. Full and resumed groups have separate readers, and group order can warm shared caches. The table does not isolate a causal resume speedup from all cache/order effects. It does establish that the slow first read is not unique to the resumed SQL path. Concurrency also lengthens warm per-provider reads.

**All72 actual full/resumed direct results preserve exactly ordered rows, returned text payloads and full hit metadata/snippet signatures.** All three provider paths and all first/repeat results are included. Detailed phase timers, actual mmap/cache readbacks, raw SQL and full plans are in RESUME041_TABLES.md and results/resume041-direct.json.

## Outcome and bounds

The measured gap is explained at the right layer: the fresh concurrent deep read spends substantially more time in SQLite step and text copy/lower regions than the earlier warm-reader estimate. The row-ID plan is still FTS-driven. Warm repeated scans remain roughly50–65ms on Codex, but a new worker's first scan is much slower. Reducing that first-read cost needs a measured change, not a fabricated collector/UI attribution or an unproven join fix.

One queued build; one bounded run containing the four single-query workers and small two-query native controls. The existing13,500MB memory guard and1800s outer deadline remained active. Each test subprocess has a240s limit. No index mutation/copy, Space restart/deletion, app installation, merge or full harness. All processes/watchdogs ended; local:bench-picker2 stays running with the full indices.

No latency acceptance bar is relaxed. This diagnosis is not a shipped fix. The parent owns the next implementation choice and any targeted PTY/UI follow-up.
