# FIX4: full-index PTY picker benchmark, 2026-12-04

**FAIL. Do not use this report as a shipping approval.** Final candidate: **a2519de1aac06ef2b7b72d50e276422f38ddb507** with bench-only hooks. It contains the 63c2749 correctness changes and the type-alias-only Clippy fix. Earlier 1e2a7a5 results are retained separately, not substituted for the final candidate. Parent subsequently advanced to da9a9b0 with cfg(test)-only synchronization changes in history_index.rs. The measured runtime remains a2519de; no rerun was done solely for that test-only delta.

## Acceptance on the final candidate

| criterion | final measurement | verdict |
|---|---|---|
| Warm isolated meaningful p95 <=30 ms, max <=100 ms | 7 / 46.2 / 80 ms, n=140 | FAIL p95; max passes |
| Realistic typing meaningful p95 <=50 ms, approximately 0% skipped | 6 / 62.3 / 75 ms among 134 answered inputs; 6/140 (4.29%) have no meaningful answer before next input | FAIL both |
| Burst complete p95 <=100 ms | 96.5 / 149 / 149 ms, n=10 | FAIL |
| Cold third/fifth character meaningful answer <=100 ms | arc 15 ms; archi 14 ms | PASS this cold trial |
| Stable popup geometry | exactly 23 rows throughout final cold, warm and migration runs | PASS |
| No search-caused UI stretch >16 ms | migration index-application stretches 78.9, 54.2 and 43.0 ms | FAIL |
| No misleading empty result | zero observed “No sessions match” flashes, but 3 blank partial episodes per isolated pass despite eventual nonempty results | No false final-empty message; blank partial behavior still fails the hold-previous-rows goal |
| Full result/rank/order/top-10 equivalence | all 9 queries, separately on all 3 real provider indices | PASS 27/27 comparisons |
| Navigation/Enter intended-ID safety | all 9 queries retain chosen ID and fenced Enter target; changed-query Enter refused | PASS tested cases |

The typing distribution excludes missing answers, but the missing count remains explicit. Missing inputs cannot improve the verdict. Echo is not a search answer.

## Scope and reproducibility

- Space: local:bench-picker2, 4 vCPU, 16 GiB. It remains running. No other Space/image was stopped, deleted or restarted.
- Full real legacy data: OpenCode 8,817,995,776 bytes, 5,594 sessions / 630,233 documents; Codex 620,347,392 bytes, 12,850 sessions / 42,805 documents; Claude 1,040,384 bytes, 6 sessions / 280 documents. No dataset reduction. Final v2 counts match every legacy count.
- Running-app fd samples confirm use of all three provider paths. The original macOS source paths are preserved in the isolated Linux filesystem. See state4.json and opened_provider_indices in each analysis JSON.
- Model-free test: actual Rust TUI, SQLite indices, PTY and pyte are real. Provider CLIs/live-session discovery are stubbed. Source refresh is disabled because the real source histories are not present. No production history or installed application was changed.
- NO_REFRESH returns **after** the migration path. Both actual migration runs rebuilt all three v2 files. Only one legacy dataset copy exists in this Space; no additional full index copy was made for this iteration.
- Main comparator is the previously prepared bench descendant e72fa75 of **main 9ae9528**, rebuilt with structured full-ID frame hooks. It is NOT the newer production main 287cfca. Later production changes include adapter/server-load and supervisor/status work, so these are picker comparisons against that staged main source, not a claim about current production startup speed. main4-hooks.patch applies to e72fa75.
- The input runner, queries, 160x50 terminal, timestamp rules and analysis are matched. Full latency suite uses archivlicht, “archiv licht”, lead, error, the, with every typed prefix and backspace, 60–120 ms/key typing, and burst typing/backspaces. The recall and navigation probes additionally cover kepler, “opencode agentview”, err and arch.
- Each full pass has a complete calibration visit, one isolated revisit, one realistic-typing visit and bursts. Cold + two warm processes were measured for main, 1e2a7a5 and a2519de. Warm aggregate is 140 isolated inputs, 140 typing inputs and 10 typed bursts. Calibration does not silently substitute for isolated results.
- Cold means a successful host Linux VM page-cache drop, recorded in cache4.log. No data-holding Space restart. gVisor/application caches can survive that operation; this is not a power-on-cold claim. Warm passes do not drop caches.
- Independent memory watchdog: 13,500 MB limit, 1,800 s deadline per phase, killed/stopped by its parent on completion. App and harness RSS are also sampled. No tmux polling.
- Input timestamps precede PTY writes. App logs have 1 ms precision; analysis aligns inputs to that precision. A key's frames end at the next actual input, including transitions between modes. Later visits cannot rescue an unanswered key.
- Meaningful means displayed filter and answered query agree, with nonempty eligible picker rows whenever settled truth is nonempty. Empty fast maps, nonempty hit maps that produce no eligible rows, stale rows and echo do not qualify. Empty true results require explicit completion. Final refinement requires explicit applied completion plus calibrated full-ID top-10 order.
- PTY screen snapshots separately confirm echo, geometry and empty-state wording. Full IDs avoid suffix collisions. Replacements include different-ID row sets, not only permutations.

## Build identity

| binary | SHA-256 |
|---|---|
| a2519de + bench hooks | 425419c85985de7f58d43eeb91289019a9755ed96c374dabe3400968e4b416a5 |
| a2519de diagnostic lib tests | 79735b4d5af3c9077ae2144b6262413ea2380cde2edb5037fae0e512347162cf |
| 1e2a7a5 + bench hooks | 33a15ab2b89b82f2913fa5687d7f2e71e5dacd0d2ae439ce50e82aaabae6669a |
| staged main comparator + hooks | c527ff6183ddccc63803554885a34c38eae55e790eee829a36713ba4b3fbe219 |

Guest source hashes matched the host files used for compilation. See build-latest4.log, source-latest4.sha256 and harness-final4.sha256. A shared Cargo target initially exposed an overwritten executable artifact; that was detected by equal main/fix hashes **before measurements**. The final fix crate was explicitly rebuilt and its distinct hash verified. No results from the wrong executable are used.

## Per-pass measurements

| source/pass | isolated meaningful p50/p95/max ms | typing meaningful p50/p95/max ms | missing typing keys | burst complete p50/p95/max ms |
|---|---|---|---|---|
| main4-cold | 44.0 / 106.9 / 266.0 (n=70) | 36.0 / 93.2 / 703.0 (n=48) | 22/70 | 172.0 / 659.6 / 697.0 (n=5) |
| main4-warm1 | 43.5 / 103.0 / 252.0 (n=70) | 31.5 / 89.1 / 92.0 (n=50) | 20/70 | 171.0 / 666.2 / 702.0 (n=5) |
| main4-warm2 | 43.5 / 104.4 / 257.0 (n=70) | 32.0 / 85.5 / 94.0 (n=51) | 19/70 | 183.0 / 669.0 / 710.0 (n=5) |
| fix4-cold | 7.0 / 42.6 / 71.0 (n=70) | 7.0 / 48.5 / 73.0 (n=66) | 4/70 | 109.0 / 160.6 / 173.0 (n=5) |
| fix4-warm1 | 7.0 / 43.7 / 73.0 (n=70) | 6.0 / 23.2 / 71.0 (n=65) | 5/70 | 103.0 / 156.4 / 169.0 (n=5) |
| fix4-warm2 | 8.0 / 43.5 / 67.0 (n=70) | 6.0 / 21.4 / 67.0 (n=67) | 3/70 | 98.0 / 143.8 / 155.0 (n=5) |
| fix4-latest-cold | 7.5 / 43.1 / 73.0 (n=70) | 6.0 / 61.7 / 74.0 (n=67) | 3/70 | 99.0 / 139.6 / 148.0 (n=5) |
| fix4-latest-warm1 | 7.0 / 48.2 / 69.0 (n=70) | 6.0 / 61.7 / 72.0 (n=67) | 3/70 | 94.0 / 141.2 / 149.0 (n=5) |
| fix4-latest-warm2 | 7.0 / 45.0 / 80.0 (n=70) | 6.0 / 58.8 / 75.0 (n=67) | 3/70 | 99.0 / 141.2 / 149.0 (n=5) |

## Combined warm measurements

### main4

| mode | echo p50/p95/max ms | meaningful p50/p95/max ms | complete p50/p95/max ms | missing | replacements / reorders / selected-ID changes |
|---|---|---|---|---|---|
| isolated | 43.5 / 108.0 / 257.0 (n=140) | 43.5 / 108.0 / 257.0 (n=140) | 43.5 / 108.0 / 257.0 (n=140) | 0/140 | 0 / 0 / 0 |
| typing | 32.0 / 88.0 / 94.0 (n=101) | 32.0 / 88.0 / 94.0 (n=101) | 32.0 / 88.0 / 94.0 (n=101) | 39/140 | 0 / 0 / 0 |
| burst | 177.0 / 706.4 / 710.0 (n=10) | 177.0 / 706.4 / 710.0 (n=10) | 177.0 / 706.4 / 710.0 (n=10) | 0/10 | 0 / 0 / 0 |
| burst-backspace | 137.5 / 694.9 / 734.0 (n=10) | 137.5 / 694.9 / 734.0 (n=10) | 137.5 / 694.9 / 734.0 (n=10) | 0/10 | 0 / 0 / 0 |

### fix4

| mode | echo p50/p95/max ms | meaningful p50/p95/max ms | complete p50/p95/max ms | missing | replacements / reorders / selected-ID changes |
|---|---|---|---|---|---|
| isolated | 1.0 / 3.0 / 7.0 (n=140) | 7.0 / 44.1 / 73.0 (n=140) | 56.0 / 188.1 / 216.0 (n=140) | 0/140 | 102 / 2 / 32 |
| typing | 1.0 / 4.0 / 7.0 (n=140) | 6.0 / 22.9 / 71.0 (n=132) | 3.0 / 96.6 / 107.0 (n=85) | 8/140 | 86 / 0 / 32 |
| burst | 2.0 / 4.6 / 5.0 (n=10) | 14.0 / 28.1 / 29.0 (n=10) | 98.5 / 162.7 / 169.0 (n=10) | 0/10 | 14 / 0 / 8 |
| burst-backspace | 2.0 / 2.0 / 2.0 (n=10) | 2.0 / 2.0 / 2.0 (n=10) | 2.0 / 2.0 / 2.0 (n=10) | 0/10 | 0 / 0 / 0 |

### fix4-latest

| mode | echo p50/p95/max ms | meaningful p50/p95/max ms | complete p50/p95/max ms | missing | replacements / reorders / selected-ID changes |
|---|---|---|---|---|---|
| isolated | 1.0 / 2.1 / 5.0 (n=140) | 7.0 / 46.2 / 80.0 (n=140) | 59.5 / 192.0 / 250.0 (n=140) | 0/140 | 102 / 2 / 32 |
| typing | 1.0 / 4.1 / 7.0 (n=140) | 6.0 / 62.3 / 75.0 (n=134) | 3.0 / 100.2 / 118.0 (n=86) | 6/140 | 84 / 0 / 30 |
| burst | 2.0 / 5.6 / 6.0 (n=10) | 12.0 / 30.2 / 32.0 (n=10) | 96.5 / 149.0 / 149.0 (n=10) | 0/10 | 14 / 0 / 8 |
| burst-backspace | 2.0 / 3.0 / 3.0 (n=10) | 2.0 / 3.0 / 3.0 (n=10) | 2.0 / 3.0 / 3.0 (n=10) | 0/10 | 0 / 0 / 0 |

## Actual migration on a2519de

Actual rebuild began 60.048 s after launch. All three providers finished at +277.512 s.

| phase/mode | meaningful p50/p95/max ms | complete p50/p95/max ms | missing |
|---|---|---|---|
| pre:pre-or-mid-isolated | 6.5 / 36.2 / 52.0 (n=70) | 73.5 / 172.0 / 253.0 (n=68) | 0/70 |
| pre:pre-or-mid-typing | 7.0 / 31.5 / 56.0 (n=70) | 2.0 / 92.4 / 104.0 (n=43) | 0/70 |
| pre:migration-typing | 7.0 / 31.2 / 53.0 (n=218) | 3.0 / 98.1 / 116.0 (n=140) | 0/218 |
| mid:migration-typing | 7.0 / 32.0 / 59.0 (n=1182) | 2.0 / 96.0 / 120.0 (n=670) | 0/1182 |
| post:migration-typing | 6.0 / 58.4 / 73.0 (n=67) | 3.0 / 102.7 / 105.0 (n=44) | 3/70 |
| post:post-isolated | 8.0 / 43.0 / 69.0 (n=70) | 58.0 / 195.1 / 204.0 (n=70) | 0/70 |
| post:post-typing | 7.0 / 62.0 / 73.0 (n=42) | 6.5 / 97.0 / 102.0 (n=24) | 4/46 |

The original migration run timed out in its post-swap tail because the observer did not follow perf-log rotation. The rebuild itself finished. Both log segments are preserved and analyzed. No app timeout is claimed. Separate post-migration cold and warm runs used the repaired observer.

## Geometry, memory and empty partials

| pass | popup heights | app RSS MB | harness RSS MB | UI busy max ms | blank partial episodes / false No sessions match episodes |
|---|---|---|---|---|---|
| main4-cold | 23,13,21,11,9,16,17,18,22 | 59.7 | 31.6 | 1924.8 | 0 / 0 |
| main4-warm1 | 23,13,21,17,11,9,18 | 54.6 | 32.9 | 1113.2 | 0 / 0 |
| main4-warm2 | 23,13,21,17,11,9,10,22,18 | 58.4 | 33.6 | 1061.4 | 0 / 0 |
| fix4-cold | 23 | 404.6 | 35.9 | 38.7 | 10 / 0 |
| fix4-warm1 | 23 | 417.1 | 34.9 | 48.2 | 10 / 0 |
| fix4-warm2 | 23 | 407.5 | 33.9 | 43.3 | 12 / 0 |
| fix4-latest-cold | 23 | 416.9 | 36.8 | 45.6 | 10 / 0 |
| fix4-latest-warm1 | 23 | 409.5 | 37.9 | 40.6 | 8 / 0 |
| fix4-latest-warm2 | 23 | 415.4 | 37.3 | 43.9 | 10 / 0 |
| fix4-latest-migration | 23 | 654.1 | 56.2 | 78.9 | 9 / 0 |


## Exact remaining causes

1. **Fast hit count is not a meaningful visible answer.** In apply_picker_answer, the guard rejects only an empty Done.matches map. On the real data, some nonempty maps contain no eligible picker rows. For archivl / archivli / “archiv l”, the previous rows are replaced by a blank Searching state until the deep answer lands. Final warm isolated first meaningful times include 59–61, 69–80 and 58–60 ms. The fast worker's own elapsed time would falsely make these look fast. During typing, both final warm passes miss “archiv lich”, “archiv licht”, then “archiv lich” before the next key. The retained raw frames show answered=current-query with top=[] during those visits. Fixing the literal empty-map case did not fix the empty-visible-page case.
2. **The fast stage still has a slow tail.** fast_answer / fast in picker_search.rs take roughly 38–45 ms on “archiv lic”; the visible meaningful result appears 45–50 ms after the key. This is separate from echo, which is usually 1–4 ms. More priming does not meet the p95 bar on this dataset.
3. **Deep work, not just a timer, exceeds the burst budget.** On the final warm runs, lead completes at 149 ms. deep / deep_answer wait 35 ms after fast work, then fetch/rank the full 3,000-row coverage across the provider indices. The independently timed real-data fetch probe records Codex lead at 150.1 ms total, of which rank_row is 13.0 ms; fetch_rows row retrieval/construction accounts for the remaining 137.1 ms in that diagnostic connection. OpenCode lead is 173.5 ms total / 8.3 ms ranking there. These diagnostic connections are not the app's warmed cache and are not substituted for the app latency. They establish that reducing REFINEMENT_IDLE alone cannot remove the fetch cost. Sparse bursts reach 110 ms; the visible full answer remains above 100 ms even with the shorter timers.
4. **Applying a migrated index blocks the UI.** set_history_index calls add_restorable_sessions on the UI thread and rebuilds the 15,315-row candidate inventory. During final migration, bench-set-index total times are 78.4, 53.7 and 42.2 ms; add_restorable_sessions itself takes 72.0, 51.1 and 38.9 ms. Corresponding non-wait UI stretches are 78.9, 54.2 and 43.0 ms. This is search-index work, not dismissed as noise or exempted because it happens at a swap. Steady-state passes also show 40.6–45.6 ms initial-picker/startup stretches; later ordinary key handling has no logged >16 ms stretch in these passes.

## Rows, cursor and Enter

- Final warm typing: 84 within-query-visit replacements, zero same-set reorders, 30 selected-ID changes. This includes stale-to-current transitions, not natural transitions between different filters. After the first meaningful answer, there are 3 additional replacements and zero selected-ID changes while typing. Isolated visits have 102 replacements / 2 same-set reorders; 14 additional changes after the first meaningful answer.
- The navigation probe uses real Up/Down input, including 14 Down presses to leave the first page. All 9 selected IDs survive final answer arrival; all 9 Enter receipts target precisely that intended ID. Seven cases begin before completion. Two queries are already complete before navigation, so they do not prove an async transition themselves.
- Visible page contents still change after navigation for error, kepler and “opencode agentview”; kepler moves the selected page from start 10 to 50. The chosen ID remains stable, so there is no silent Enter retargeting in those cases. This is not a claim that every visible row stays still.
- A separate final-candidate changed-query/immediate-Enter probe records refusal and no action receipt. See latest-stale.json and perf-latest-stale.log. The equivalent 1e2a7a5 smoke remains separate.
- The app-level bench fence stops before search-open ranking writes, cancellation, filter clearing, unhide, restore or terminal open. The terminal fence also protects Open/Restore dispatch. No real session was opened or restored by these tests.

## Recall and committed-generation checks

All 27 provider/query comparisons have identical full session sets, ranks, order and top 10. Counts, old/v2 respectively:

| query | OpenCode | Codex | Claude |
|---|---|---|---|
| archivlicht | 162/162 | 0/0 | 0/0 |
| archiv licht | 164/164 | 11/11 | 0/0 |
| lead | 23/23 | 2486/2486 | 1/1 |
| error | 27/27 | 789/789 | 1/1 |
| the | 7/7 | 1277/1277 | 4/4 |
| kepler | 98/98 | 14/14 | 0/0 |
| opencode agentview | 159/159 | 0/0 | 0/0 |
| err | 22/22 | 2659/2659 | 1/1 |
| arch | 13/13 | 1602/1602 | 3/3 |

The probe uses the same 3,000-row full-depth semantics as the worker, independently on the legacy and newly migrated files. This is not a claim of unlimited-document recall beyond the implementation's defined depth. Runtime calibrated top-10 order also matches on all 140 isolated final warm inputs. In the mixed-schema pre-migration segment, 2/70 explicit-complete frames differ from the post-migration calibration top 10; these remain visible as missing final matches in the table rather than being hidden. All first meaningful pre-migration answers were served. Per-provider completed deep recall passes above; mixed partial/cache completion is a separate limitation.

The four new targeted regression tests passed on the final diagnostic binary: committed-only same-row-ID fingerprint changes, Unicode per-root lookup in both schemas, generation protocol upgrade/migration, and invalidation retained after cancellation. These tests use disposable test databases, not writes to the full frozen indices. Final real v2 files contain content_generation=1 and documents_generation_ai/ad/au triggers for all three providers. Real source refresh/write contention remains untested because NO_REFRESH is deliberate; this benchmark must not be described as a production source-write test.

## Harness incident and limits

Adding selected-page IDs made the migration log exceed its existing 4 MiB rotation limit. The observer kept the old offset and stopped seeing new frames. It waited 90 s after an already-rendered empty filter. The app did not hang; it continued drawing and all three migrations had finished. Both segments are preserved. The reader now follows inode changes and reads the unread old tail before the new file. A regression fixture covers the rotation. Main/normal pass logs never reached the limit, so the repair does not change their successful-path timing method and did not require another full baseline.

The failed observer tail is not included in the final warm pass numbers. The migration table retains the partial post-typing visit and marks its limitation. Mid-migration typing is complete: 1,182/1,182 meaningful answers, p95 32 ms, max 59 ms, no skipped keys. No mid-migration isolated or typed-burst distribution is claimed. Post-swap full runs and bursts are separate and complete.

The final migration starts at +60.048 s and completes all providers at +277.512 s. Process-local coordination is exercised by one real app; no multi-process refresh contention is claimed. Six-second idle gaps between typing rounds let the two-second activity lease expire, so batches can progress. Peak extra derived-index disk is 1,726,361,600 bytes. App peak RSS is 654.1 MB, harness peak 56.2 MB, and the watchdog's maximum used-memory sample is 1,241 MB. No OOM or memory-limit kill occurred.

Raw per-input, screen, fd/RSS, perf and memory records are under results/. Reproduce analysis with python3 scripts/bench-picker/report4.py. No implementation PR, install, release or production deployment was performed; the parent owns those decisions. The candidate does not meet the unchanged acceptance bars.

Final process scan found no app, harness or watchdog process left running. Prepared source worktrees and the real-data Space remain available for the parent.
