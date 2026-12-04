# Verified provider preview: short real-app comparison

**Hold the release.** The preview reached the screen and accepted exact Enter before its provider finished. In the unheld comparison it cut the first visible history result for archiv lic from 80.7 ms to 26.1 ms. The candidate still missed the UI and warm-final targets, so the full migration matrix did not run.

Both arms used the full frozen data on local:bench-picker2. Baseline was ef6abe8 (shared seed); candidate was 9d6d43f (verified intra-provider preview). The exact frozen Rust 1.75 receipt covers 1,276 library tests, 23 CLI tests, all nonignored integration and doc tests, strict Clippy, and fmt. The remote candidate and original source hashes matched before staging. The short job built optimized Linux arm64 scratch apps and ran eight cases (held and unheld, both queries, both arms) in the actual native terminal through the same read-only harness. No priority changes, production writes, installs, or migrations ran.

## Unheld results

| Measure | Baseline | Candidate | Short bar |
| --- | ---: | ---: | --- |
| archiv lic first current-query history row on the first page | 80.7 ms | 26.1 ms | ≤100 ms |
| lead first meaningful current-query row (label match) | 21.7 ms | 17.3 ms | Not history proof |
| archiv lic first complete frame, including inventory EOF | 300.0 ms | 421.6 ms | Reported separately |
| lead first complete frame, including inventory EOF | 353.1 ms | 361.8 ms | Reported separately |
| Warm final p95 across both queries (6 samples per arm) | 187.4 ms | 146.3 ms | ≤100 ms |
| Typing first meaningful p95 at 60/90/120 ms per key (42 samples per arm) | 13.7 ms | 16.0 ms | No coalescing observed |
| Peak UI busy, excluding diagnostics and exports | 15.0 ms | 33.6 ms | <16 ms |

The lead query's history row lay below the first page in both unheld runs. The table does not count the earlier label row as history. The candidate's 33.6 ms busy span occurred during the typing test, not during the first visible history answer. Its other unheld case also missed the UI bar (16.7 ms during opening). With one fresh sample per query and arm, the first-history improvement does not establish a repeatable tail improvement.

## Held causal proof, not latency acceptance

The Codex visitor sent one verified current-query preview and stopped before resuming its row scan or sending its normal FAST result. Global inventory was held separately. The actual 23-row PTY showed the selected Codex row, including its truncated title and history snippet. Two exact-ID checkpoints and one fenced Enter matched the preview ID and generation. The row stayed in all three observed current-query frames, including after OpenCode's FAST answer arrived and increased the visible match map from one to eleven. The harness then released Codex, and only afterward did Codex finish. The action fence recorded the app's chosen ID without opening a real session. The original held FAST and exact-selection proof passed in all four held cases.

## Correctness and limits

- All 32 final exports matched across arms: full match/snippet signatures and canonical choice order. There were 2,204 and 2,510 final history entries for the two queries. No selection drift was observed once a pin was established. The early pre-EOF pin coverage check remained incomplete in both unheld archiv lic cases: the candidate's navigation observation timed out, and the baseline did not observe enough distinct post-pin inventory batches. This is not proof of an action regression or full selection safety.
- Final exact Enter and stale Enter refusal passed in all eight cases. Inventory EOF followed fresh completion in all eight. All 609 popup screen observations stayed at 23 rows; no false-empty capture was recorded.
- All eight apps exited normally with zero lost observer records. The six index receipts and registry receipt matched before and after, and matched the previous short run. No owned benchmark process remains. The existing Space and binaries are preserved.
- Raw output remains in the Space and in a private, SHA-verified local archive. The public branch carries only the harness, exact build/source receipts, and aggregate results.
