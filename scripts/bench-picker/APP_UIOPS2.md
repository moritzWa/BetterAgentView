# Corrected operation-boundary diagnostic: original capture failure (preserved)

Recapture succeeded with the same binary. See APP_UIOPS2_RECAPTURE.md. The original failed launches below remain unchanged.

## Original terminal result

One corrected exact190 build and exactly TWO authorized fresh unheld archiv lic launches completed their two-second PTY measurement windows. Both then failed normal exit, so no in-memory operation records reached disk. Both were terminated at the bounded five-second exit deadline. No repeat was started.

The original64.6ms cause remains UNKNOWN. There is no recovered wall/threadCPU boundary evidence from these launches. Physical screens, native production logs, load/RSS samples and failures are preserved; they are not substituted for the missing CPU evidence or presented as acceptance results.

## Corrected hot path, reviewed before build

Native Terminal<CrosstermBackend<Stdout>> and constructor restored without any wrapper, primitive timer, primitive counter or getrusage. Only coarse busy-envelope, whole-frame, terminal.draw, ui::render, popup-open, seed-clone, adoption and projection boundaries collect timestamp/threadCPU. Frame state is fixed-size numeric flags/counts, O(1), without title/snippet iteration.

Records are Copy structs in a preallocated capped8192-record Vec. Overflow increments a numeric counter instead of growing memory. No diagnostic formatting, JSON, file opening/writing/flushing during measurement. The old per-draw JSON/perf observer and per-busy bench log are removed. Production perf logging remains unchanged. External read-only observer remains250ms. No per-row/per-write amplification.

A main-scope Drop guard serializes the vector once through a256KiB BufWriter after normal dashboard/terminal exit. This dump code was never reached in these two launches. CPU still carries the prior10ms native quantization caveat; the corrected runs did not recover stamps to verify it anew.

## Exact failure and code-confirmed repair

The harness sent only TWO Escapes after measurement, then waited for normal process exit. App::escape clears a nonempty picker filter on the first Escape. The second closes the picker and restores the new-session composer. Neither requests application exit. A further Escape dismisses that composer; another exits the dashboard.

The harness then killed the process at the five-second deadline, losing the intentionally in-memory-only records. This is a harness shutdown bug, not a production picker fault. Existing normal main-scope dump cannot recover memory from a dead process.

A host-only repaired runner app_uiops2_recover.py now checks waitpid and sends at most8separatedEscapes, stopping immediately when the app exits, all AFTER the measurement-end timestamp. It uses the already-built exact binary and fresh evidence labels, with no rebuild or code variant. It has NOT run: the authorized two corrected launches are consumed. Two further fresh launches require a scope extension.

## Preserved evidence and safety

Raw app-uiops2-unheld-archiv_lic-r0/r1.json, production perf logs, build provenance/source hashes, index receipt and analysis are committed. Both raw failures are graceful dump exit deadline. Both physical popup heights23rows with no literal No matching capture. Missing boundary files and dump receipts are explicitly retained as missing, not empty successful records.

All6 frozenindexsizes+mtimes unchanged. No SQL, backfill, matrix, suite, installation, merge, sourcefix or Space lifecycle changes. OwnAPP/job/watchdog processes ended; codexstubpid3295 predates this job by about9.9hours and is untouched. Intrusive previous diagnostic remains in APP_UIOPS_INVALID.md, invalid for cause or acceptance-regression claims.
