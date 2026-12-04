# Picker fix v2 benchmark (fix/picker-async-stable 0ae89df + bench hooks), 2026-12-04

Space `local:bench-picker2` (4 vCPU, 16 GB), same harness and hooks as FIX.md (+ `compare.py`). Baseline = main 9ae9528 build,
re-run on the SAME Space right before the fix passes (3 passes x 2 repeats each, OpenCode index forced on, cold = Lima page cache dropped).
Machine load: Mac load average 4.6 at start, agent-bouncer "free RAM below the floor" waits on every run, other agents active. Absolute numbers pessimistic.
Index: the v2 schema is unchanged vs b5abff5, but I re-ran the migration from the real old index anyway (fresh state, typing the whole time):
v2 = 1421 MB, wall 123 s (OpenCode 105 s, Codex 17.5 s). The fix passes then used that fresh v2 file.

## Before / after
| metric (ms, p50 / p95 / max) | base2 | fix2 |
|---|---|---|
| isolated key to final frame, all passes | 60 / 347 / 1768 | 14 / 233 / 644 |
| isolated, warm passes | 63 / 406 / 1768 | 15 / 235 / 644 |
| slow typing 60-120 ms/key, all | 78 / 1083 / 3913 | 89 / 1423 / 1707 |
| slow typing, warm | 78 / 1090 / 3913 | 97 / 1421 / 1706 |
| slow typing coalesced % (timeouts) | 44% (0) | 51% (9) |
| burst final frame, all | 398 / 1381 / 3110 | 15 / 84 / 89 |
| burst final frame, warm | 398 / 1598 / 3110 | 21 / 77 / 82 |
| popup rows seen / changes in slow typing | [9, 11, 13, 21, 23] / 144 | [23] / 0 |

Per pass, isolated | slow | burst (p50/p95/max):

| pass | base isolated | fix isolated | base slow | fix slow | base burst | fix burst |
|---|---|---|---|---|---|---|
| cold | 56 / 181 / 391 | 14 / 206 / 344 | 74 / 991 / 1658 | 65 / 1407 / 1707 | 363 / 754 / 766 | 15 / 80 / 89 |
| warm1 | 62 / 292 / 1768 | 14 / 229 / 440 | 216 / 1332 / 3913 | 130 / 1421 / 1704 | 603 / 2394 / 3110 | 31 / 80 / 82 |
| warm2 | 66 / 445 / 1256 | 16 / 235 / 644 | 63 / 623 / 1157 | 88 / 1408 / 1706 | 214 / 983 / 1010 | 12 / 57 / 59 |

UI-thread costs from the perf log (all passes):

| cost | base2 | fix2 |
|---|---|---|
| picker frame draw | n=925 p50 5.6 p95 11.0 max 29.9 | n=2785 p50 0.6 p95 2.3 max 16.9 |
| compute_choice_order (picker-choices) | - | n=2143 p50 0.8 p95 2.3 max 91.9 |
| set_history_index total | - | n=9 p50 1.0 p95 9.7 max 10.6 |
| UI loop stretches >= 16 ms | 572 | 26 |
| UI loop stretches >= 50 ms | 465 | 10 |
| UI loop stretches >= 100 ms | 247 | 3 |
| UI loop stretches >= 500 ms | 39 | 0 |

Final-answer latency of the worker search by needle length (ms, p50 / max):

| len | base2 first | base2 final | fix2 first | fix2 final |
|---|---|---|---|---|
| 3 | - | - | 5 / 273 | 20 / 293 |
| 4 | - | - | 9 / 542 | 18 / 600 |
| 5 | - | - | 127 / 1053 | 185 / 1062 |
| 6 | - | - | 35 / 211 | 72 / 280 |
| 7 | - | - | 4 / 334 | 27 / 367 |
| 8 | - | - | 4 / 19 | 10 / 34 |

UI stretches >= 16 ms by preceding event (fix):
{'choices': 17, 'set-index': 2, 'other': 7}
worst 12: [(291, 'preview'), (187, 'preview'), (147, 'draw'), (94, 'draw'), (94, 'preview'), (80, 'draw'), (68, 'draw'), (55, 'draw'), (52, 'preview'), (51, 'draw'), (47, 'preview'), (44, 'draw')]


## Typing while the migration runs (real 8.2 GB old index, fresh start, picker open at +1.3 s)
isolated during migration (n=80): p50 76 / p95 602 / max 879; after (n=200): 18 / 298 / 1413. Slow typing during: p50 205 / p95 809 / max 1062; after: 56 / 568 / 1080.
Old index answered 85 searches, v2 831 after the swap. UI loop stretches >= 8 ms: 55, max 132 ms (before this fix: up to 2.2 s). Popup 23 rows throughout.

## First keys after opening the picker (isolated, final frame, ms)
cold, opened 3 s after start: a 38, r 6, c 175, h 32, **i 1843**, v 593, l 208, i 65.   warm, opened 40 s after start: a 357, r 6, c 159, h 29, **i 1927**, v 957, l 101, i 57.
The 5th character ("archi") is the cold outlier in both: its trigrams were not in the warm-up queries.

## Equivalence old vs v2 (fix2-equivalence.log): REGRESSION vs the previous build
5 of 7 queries still identical (archivlicht, "archiv licht", error, kepler, "opencode agentview": same sets, ranks, snippets, order).
"lead": v2 returns 28 of the old 37 sessions (9 older ones missing, top-10 equal). "the": 10 of 18 (8 missing, top-10 differs in positions 8-10).
Cause: SHORT_NEEDLE_CANDIDATES = 800 (needles whose longest word is < 5 chars stop at the newest 800 rows) drops older matches the old index returned.
That is the intended trade for latency but it is a visible result change for short words; decide if acceptable.

## Acceptance bar
| criterion | result | verdict |
|---|---|---|
| isolated p95 <= 30 ms, max <= 100 ms (warm) | p50 15 / p95 235 / max 644 | FAIL (p50 now 15 ms; baseline p50 63) |
| slow typing coalesced ~0%, p95 <= 50 ms | 51% coalesced, p95 1421 ms, 9 of 420 never matched (selection/target noise) | FAIL |
| burst final frame p95 <= 100 ms | warm p95 77 / max 82 (all passes p95 84 / max 89); baseline 1598 / 3110 | PASS |
| popup height constant | 23 rows in every frame, 0 changes (baseline 5 distinct heights, 144 changes) | PASS |
| no UI-thread stall > 16 ms from search | 26 stretches >= 16 ms in 3 passes (baseline 572), >= 100 ms: 3, >= 500 ms: 0; 17 follow a picker-choices call (max 92 ms, p95 2.3 ms), 2 follow set_history_index (max 10.6 ms), 7 other | FAIL, but close; set_history_index and draw are fixed |

## What is still slow (exact functions, numbers from the perf logs)
1. **`HistoryIndex::search_progressive` (src/history_index.rs) final answer for 4-6 character needles.** Worker-thread, not UI,
   but the isolated metric waits for it: "archi" final answer p50 185 ms / max 1062 ms (3000 candidates, 2386 sessions; one index call 344 ms),
   "erro" 360-600 ms (771 sessions), "error" up to 730 ms, "archiv lic" 360 ms. "archiv" (6 chars) is 57 ms, "arc" 20 ms.
   The 800-row cap (`candidate_limit`) applies only to needles with longest word < 5 chars, so 5-char words ("archi", "error") still read 3000 rows.
   Tiny change to test: `if longest < 5` -> `if longest < 6` in `candidate_limit` (5-char words are as common as 4-char ones here). Not tried.
2. **A search in flight is not interrupted by the next key.** Slow typing (keys every 60-120 ms) coalesces 51% and p95 stays 1.4 s because
   the worker finishes the "archi" / "erro" scan (0.3-1 s) before it can start the newer needle: `SQLITE` progress handler fires every 2000 VM steps,
   but the first rows of the LIKE scan take long before the first callback. Fix: poll `cancelled` more often (progress_handler(500, ...)) and
   interrupt with `sqlite3_interrupt` from `PickerSearch::request` when a newer generation arrives.
3. **First search of a 5th character is cold** (1.8-1.9 s, both cold and warm start): add "archi"-style probes (all 3-gram pages) to
   `PRIMING_QUERIES`, or read the whole v2 file ahead (1.4 GB; `read_ahead` already reads it: the cost is SQLite's page cache, not the OS cache).
4. **`compute_choice_order` / `picker-choices`**: p50 0.8 ms, p95 2.3 ms, but max 92 ms and 17 of the 26 stalls >= 16 ms follow it (cold first rank of a new needle over 15k rows).
5. Short-word recall changed (see Equivalence).

## Fixed since b5abff5
set_history_index: p50 1.0 / max 10.6 ms (was p50 114-393, max 3 s). picker draw p50 0.6 ms (was 1.6). UI stalls >= 500 ms: 0 (was 19-63 >= 100 ms per pass,
max 5.2 s). Burst: 4667 -> 84 ms p95. Isolated p50 70 -> 15 ms. Popup height still constant.

## Caveats
Baseline is main with the same bench hooks on the same Space but run once, 3 passes; gVisor/Lima on a loaded Mac. The first warm2 attempt of this run died when
the tmux control client exited mid-run (cause not found; stderr now captured to ~/bench/stderr-<label>.txt) and was re-run; cold pass kept from the first attempt.
Branches: bench/picker-latency-fix2 (fix 0ae89df + hooks), bench/picker-latency-baseline2 (main + hooks).
