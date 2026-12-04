# Picker fix benchmark (branch fix/picker-async-stable b5abff5 + bench hooks), 2026-12-04

Space `local:bench-picker2` (gVisor, 4 vCPU, 16 GB; the first Space was OOM-stopped twice and its filesystem, with
the 7.7 GB index, was lost: gVisor keeps files it reads or writes in sandbox memory, so build output and caches count).
Same harness as BASELINE.md plus: selection-marker (`›`) ignored when comparing popups (the fix keeps the selected
row across async updates, which moved the marker and made equal lists look different), per-frame `picker-draw`,
`bench-busy` (every UI-loop stretch >= 8 ms), `bench-set-index`, which index file answered, RSS/file-size sampler.
Baseline numbers are the ones in BASELINE.md (main 9ae9528, other Space, same hardware class); NOT re-run on this Space.
Machine was shared with other agents (agent-bouncer RAM waits during every run), so absolute numbers are pessimistic.

## Real vs stubbed
Real: OpenCode index (8.2 GB, taken 2026-12-03/04), Codex (600 MB), Claude (1 MB), hidden-sessions.json, root-session list rows.
Stubbed: OpenCode DB (empty file), claude/codex/opencode CLIs, no live sessions, source refresh disabled
(`AGENTVIEW_BENCH_NO_REFRESH`; the old->v2 migration still runs; the worker's 30 s re-send of each index is kept),
Linux build (needs `AGENTVIEW_BENCH_FORCE_OPENCODE_INDEX` to search the OpenCode index at all).

## Migration (real 8.2 GB old index, in the app, picker open, nothing else running)
| run | OpenCode index | Codex | Claude | total wall | v2 size | peak extra disk | app RSS max |
|---|---|---|---|---|---|---|---|
| idle (machine busy) | 299 s (copy 11 s, FTS build 224 s, optimize 64 s) | 30 s | 0.1 s | 329 s | 1421 MB (old 8.2 GB) | 1.67 GB | 356 MB |
| typing during it (machine quieter) | 93 s | 17 s | 0.02 s | 110 s | 1420 MB | 1.67 GB | 424 MB |
Old index kept answering during the build (73 searches on the legacy index, then v2). Picker open at +1.2 s. Popup always 23 rows.
Equivalence (`fix-equivalence.log`, old index vs the v2 file built from it): archivlicht 156/156, "archiv licht" 158/158, lead 37/37,
error 36/36, the 18/18, kepler 91/91, "opencode agentview" 152/152 sessions; same ranks, same snippets, same top-10 and full order. No differences.

## Before / after (ms, p50 / p95 / max)
| metric | baseline | fix |
|---|---|---|
| isolated keystroke to final frame, all 3 passes (420 keys) | 42 / 307 / 862 | 70 / 551 / 2116 |
| isolated, warm passes | 43 / 336 / 862 | 74 / 551 / 2116 |
| slow typing 60-120 ms, all passes | 97 / 1394 / 4280 | 201 / 1137 / 1726 |
| slow typing, coalesced | 49% | 42% |
| burst (whole string) | 330 / 1965 / 2202 | 387 / 4667 / 5548 |
| popup rows | 5, 7, 13, 21, 23 (144 changes) | 23 only (0 changes) |
| agentview picker frame (picker-draw) p50 / p95 / max | 7.5 / 15-19 / 230 | 1.6 / 5 / 413 |
| first keys after opening, cold (open +3 s, caches dropped) | n/a | a 3, r 2, c 108, h 96, i 26, v 322 |
| first keys after opening, 40 s later | n/a | a 3, r 3, c 175, h 101, i 32, v 33 |
| typing while migrating (isolated) | n/a | p50 107 / p95 479 / max 714 (n=70, before and after: 392 / 909) |
| typing while migrating (slow) | n/a | p50 182 / p95 906 / max 1006 (n=48; first run, marker bug inflated timeouts) |

## Acceptance bar: FAIL (popup height only passes)
| bar | result |
|---|---|
| isolated p95 <= 30 ms, max <= 100 ms | 551 / 2116 ms. FAIL |
| slow typing coalesced ~0%, p95 <= 50 ms | 42%, p95 1137 ms. FAIL |
| popup height constant | 23 rows in every frame of every pass. PASS |
| no UI stall > 16 ms from search | search itself no longer blocks (picker-draw p50 1.6 ms), but UI stalls 100 ms to 5 s remain (see below). FAIL |

## Why it misses (numbers from the perf logs)
1. **`set_history_index` runs on the UI thread every time the Worker re-sends an index, and with the picker open it calls
   `add_restorable_sessions` over all 15,016 candidates.** Measured per call: p50 114-393 ms, max 1.9-3.0 s (57-63 calls
   per pass); 17-19 of the 19-63 UI stalls >= 100 ms per pass sit right after it. The Worker re-sends the index after every
   refresh round (about every 30 s per index, 3 indexes), so this fires with the picker open even when nothing changed.
   Fix: in `App::set_history_index` (src/app.rs) return early when the index is already in `history_indices` and its
   readiness did not change (no cache reset, no `forget`, no `add_restorable_sessions`); only rebuild when v1->v2 switches
   (`uses_v2()` changed) or readiness flips. Also don't re-derive `is_ready` (a SQLite open, 1-40 ms) per message.
2. **Final answer for 3-6 character needles is slow with the v2 LIKE index**: final-answer p50 330-470 ms, max 1.2-2.3 s for
   3-4 chars, per-index search max 1.8-2.2 s (it scans 3000 candidates and ranks them; old FTS5 gave 85-300 ms for the same).
   First stage answers in p50 30-40 ms, so the first rows are fast, but the isolated metric waits for the final frame.
   Candidates to tune in `candidate_queries`/`SEARCH_CANDIDATES` (history_index.rs): lower the candidate cap for needles
   under 5 characters (3000 -> ~800) and let the second stage fill in; or only rank, not scan, past the first partial.
3. **`picker-choices` (compute_choice_order) is on the UI thread**: p50 13-18 ms, p95 40-47 ms, and it runs 2-3 times per
   keystroke (first answer, final answer, re-sort). Over the 16 ms budget by itself. Memoize by (needle, answers generation)
   across stages or move the re-sort to the worker.
4. Burst typing (paste-fast) got worse (p95 4.7 s) for the same reason as 2: every intermediate query still runs to completion
   unless a newer one cancels it (the worker checks `latest` only between rows, not inside the first SQLite step).
5. Migration CPU: the app stays usable (typing during it: isolated p95 479 ms vs 392-552 ms after), so migration itself is
   not what blocks typing; the stalls in 1 are.

## Not done / caveats
- Baseline not re-run on this Space (numbers from BASELINE.md; harness comparison changed only by ignoring the selection marker).
- The first Space (bench-picker) is stopped (OOM) and empty; it was NOT deleted.
- Real-use difference: the real app also refreshes from a live 34 GB OpenCode DB, which this stub does not reproduce.

## Files
bench.py (modes full / migration / firstkey), run-passes.sh, bootstrap-space.sh (rebuild a Space from nothing), reset-state.sh,
analyze-migration.py, summarize-fix.py, debug-slow.py, results/fix-*.json and perf logs.
