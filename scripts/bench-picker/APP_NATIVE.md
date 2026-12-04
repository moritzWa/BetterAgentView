# Actual APP comparison: fa8, native35, native0

## Outcome

All twelve actual APP cases completed without crashes. Full result/map/order parity, history-only late-ID actions and stale Enter safety pass. **Latency acceptance fails.** Archiv lic has no choices while the inventory loads in every arm; its first meaningful history result appears only at/after inventory EOF, 1.14 to 1.25 seconds after input. Zero-idle improves warm typed refinement but does not fix that loading starvation. No full migration matrix or install/merge ran.

The job exits nonzero because the six archiv lic pre-EOF selection checks fail, not because any APP case crashed. Those failures are retained, not silently retimed after EOF.

## Exact sources, builds, harness and data

| Arm | Exact runtime commit | APP binary SHA256 |
|---|---|---|
| fa8, original SQL, 35 ms | fa8d3ae1834d530f566d274ad064da246a98acac | 4c68f9d9443bac1f8d3cc57cf8f9af308f4ce28b4dffaa3ba481ca4e70636a85 |
| Native MATCH/exact LIKE, 35 ms | d156897a86b22bf7ad34d14b8fb7307277a622d0 | 8993958cac7be23c3c6c44e8fd454eb06bd900f2608a209eb99dda0087ed6960 |
| Native MATCH/exact LIKE, zero idle | c1d5f9468d46d999d0dc043174921953a8c921b1 | 686d95e7ee4d319bc88726965b294e9781101667a2786967c386cbb4493d9705 |

Actual runtime commits, not a diagnostic native helper substitute. Same fa8 app/terminal source in all three, plus IDENTICAL structured draw/provenance/busy/action-fence/untimed-export observers. No production runtime source edited. New own worktrees per exact arm. Source/harness hashes, patches and all build logs are saved. Runtime owner reports full Rust1.75 suites/strict Clippy green for the two commits; this benchmark built only release APP binaries, not another full suite.

Full frozen real indices in local:bench-picker2, all three Claude/Codex/OpenCode provider searches verified from picker-provider log receipts in EVERY run. Real 15,315-ID final inventory, no candidate cap or data subset. Unrelated provider CLIs and live-session loading are stubbed as in the prior APP harness; refresh disabled. Raw PTY/pyte, 160x50, no tmux or host GUI. No migration, index rewrite/copy/reset, Space restart or sound.

Two repeats: fa8/native35/native0, then native0/native35/fa8; reverse query order in repeat2. A NEW APP and picker worker per query/arm/repeat, twelve launches. This counterbalances order but is not a three-period Latin square. Fresh means reader/worker, not flushed host/gVisor caches. Build and target selection warm shared caches. Popup-open is the common input gate, not an artificially fixed number of already-merged rows. Initial inventory progress and input timestamps are preserved per case.

## Loading: labels, history, worker currency and EOF are different

Each cell below contains both repeat samples in milliseconds. Full = inventory EOF plus current-generation complete search actually applied by APP, NOT a summed provider duration.

| Arm / query | First current-query label | First visible history-only top rows | Inventory EOF | Full visible answer |
|---|---:|---:|---:|---:|
| fa8 / lead | 1.30, 6.27 | not in label-filled top ten | 1231.30, 1351.27 | 1509.30, 1532.27 |
| native35 / lead | 32.95, 4.11 | not in label-filled top ten | 1924.95, 1299.11 | 2099.95, 1473.11 |
| native0 / lead | 3.63, .76 | not in label-filled top ten | 1367.63, 1226.76 | 1524.63, 1402.76 |
| fa8 / archiv lic | none | 1203.51, 1159.98 | 1190.51, 1147.98 | 1390.51, 1340.98 |
| native35 / archiv lic | none | 1154.73, 1249.88 | 1143.73, 1237.88 | 1326.73, 1399.88 |
| native0 / archiv lic | none | 1139.85, 1175.34 | 1139.85, 1162.34 | 1313.85, 1316.34 |

Structured provenance tests the CURRENT typed query and display needle, actual label haystack, and membership in the matching worker map. Same-query matches with an older inventory generation can count as relevant history when genuinely displayed; generation-current readiness is exported separately. Input echo/stale rows alone never count. The earlier .464 ms label result and 1215 ms worker currency are not substituted for history latency.

For archiv lic, all loading frames have zero choices and the actual popup says Loading saved sessions. No claim that this is a literal false No matches status; it is a real lack of a meaningful answer despite results existing. No unexpected search-error notice. The actual APP evidence supports the owners' inventory-generation cancellation/non-visible-map-drop diagnosis; this report changes no runtime behavior.

## History-only late ID and pre-EOF selection

Chosen frozen real Codex record: codex:host:01a23fd5-0b34-7690-9318-f75303ff66d2, absent from initial hidden registry. Name/cwd/ID/provider haystack contains neither typed query. lead appears in its real history prefix; archiv lic matches separate archive/licensing-style word starts, supported by the existing ranking semantics. Crucially APP independently reports indexed history membership, label_match=false and a real choice position for both. No label-based late target is misreported as history-only.

| Arm | lead first late-history availability ms | archiv lic first late-history availability ms |
|---|---:|---:|
| fa8 | 1247.30, 1363.27 | 1203.51, 1159.98 |
| native35 | 1937.95, 1310.11 | 1154.73, 1249.88 |
| native0 | 1379.63, 1239.76 | 1139.85, 1175.34 |

Availability is not physical page rendering. After full answer and untimed parity export, bounded real Down batches bring the target onto the rendered page and fenced Enter opens exactly that ID. Physical rendering: lead 1415.76 to 2115.95 ms, archiv lic 1805.85 to 1900.88 ms. archiv lic's target is at choice position2082, so those physical times include intentional navigation; they are not pure search latency. All twelve target render/Enter checks pass. Off-page availability is reported separately, never relabeled rendered.

For lead, actual Down/Up/Down is observed BEFORE inventory EOF in all six cases. Final pins occur 18.11 to124.95 ms after input at2467 or2907 candidates, while loading=true. Exact selected ID survives many subsequent64-row batches, EOF and refinement in all six. This finally proves the early-loading pin check, unlike the old1215 ms pin. For archiv lic, no current-query choices exist before EOF, so early navigation cannot be exercised and remains explicitly FAILED/unproven (six cases). It is not rescued by moving the keys after EOF. Stale-query Enter refuses every attempted old-row action in all twelve cases.

## Realistic typing after inventory completion

Exactly60/90/120 ms per character, one pass per spacing per launch. Four lead characters and ten archiv lic characters: 84 keystrokes per arm, 252 total. Every key has a meaningful current-query answer within its own before-next-key window; zero coalesced/no-meaningful keys. A key's first answer is distinct from complete refinement; many intermediate fast queries intentionally do not finish before the next key. No later revisit rescues a skipped key.

| Arm | Meaningful typing keys | First-answer p95 / max ms | Full final-key samples | Final-key p50 / p95 / max ms |
|---|---:|---:|---:|---:|
| fa8 | 84 | 10.66 / 16.53 | 12 | 97.06 / 137.39 / 137.39 |
| native35 | 84 | 10.38 / 16.00 | 12 | 87.48 / 127.36 / 127.36 |
| native0 | 84 | 13.03 / 14.96 | 12 | 64.71 / 114.21 / 114.21 |

Nearest-rank percentiles, small n12 for final keys. native0 is mostly63 to66 ms for settled full query, but one lead120ms/key pass reaches114.21 ms, so p95<=100 is NOT established. Unchanged latency bars. No broad claim that zero idle alone solves the symptom.

## Full recall/order parity, geometry and UI busy intervals

Each launch exports full sorted metadata/snippet signature plus complete choice-order signature after initial settled paste and each of the three typing passes. Hashing/export happens OUTSIDE the timed query window, triggered by a diagnostic file request and existing Down action. No new app shortcut. Export intervals are retained and attributed separately; no whole-map hash in timed ranking.

48 of48 expected exports exist. All24 per-query full map and choice-order hashes match across every arm/repeat/typing pass. lead2510 indexed matches, archiv lic2204, identical to the immutable reference; visible APP choice counts2506/2169 follow the same eligibility policy in every arm. No provider omitted. All3239 observed popup states remain23 rows.

Eleven of twelve runs have maximum observed busy intervals9.7 to12.1 ms. native35 repeat0 lead has FOUR non-export-overlap draw-phase intervals:

- 49.0 ms, end1796389838005
- 34.2 ms, end1796389838047
- 29.7 ms, end1796389838113
- 17.1 ms, end1796389838133

These are real observed >=16ms stretches and fail the UI bar for that run. They are not hidden as observer export work or dismissed because repeat1 is clean. n1 does not prove the native SQL change caused them; no root-cause attribution experiment was run. Every raw interval remains in analysis/logs.

## Memory and coverage limits

Direct APP PID RSS sampled every20ms, not the old unmatched executable heuristic. Maximum sampled APP RSS: fa8 293.99 MiB, native35 290.73 MiB, native0 288.87 MiB. The sandbox omits VmHWM, so true process peak/HWM is unavailable and is NOT fabricated. Runner process status and independent aggregate Space watchdog samples are preserved. Sampling/structured observers impose common overhead across arms.

Two target-preflight attempts rejected an overly strict literal/compound selector for archiv lic before any APP case launched; allowing its existing separate-word-prefix semantics fixed target selection. All twelve APP cases then ran once. The raw preflight failure receipt and exact correction are preserved. No APP measurement was silently rerun.

No migration/live-server/native-macOS/install coverage, no deployment claim. The failed run does not authorize a full migration matrix. All APP/PTY reader/sampler/watchdog processes ended, full original indices and current binaries retained. The previously rejected689078272-byte covering cache alone was removed under explicit user instruction (receipt24b63e7); no other cleanup.

## Next authorized work

User selected TWO new integrated arms only: c1d5f94 native0 baseline versus future append-only-inventory/time-budgeted-UI commits. Runtime and UI owners own those fixes. Prepare the same per-arm workload and observers, but do not edit their runtime sources or reuse old fa8 app bodies over changed UI. Exact integrated commits and their tests must be supplied before staging. No more SQL sweep and no full migration matrix unless short APP proof becomes plausible.

## Artifacts

APP_NATIVE_PLAN.md, app_native.py, prepare_app_native_hooks.py, stage/unpack/build/host/target/setup/collector/analyzer scripts; per-arm diagnostic patches; source/harness/build/manifests; app-native-analysis.json; all twelve APP JSON/perf logs and direct-PID samples;48 exports; raw memory/build logs and target-preflight receipt. nativeapp-status.json becomes terminal only after this report/evidence is pushed. Current proof outcome: correctness/recall/actions PASS, loading/history latency FAIL, pre-EOF archiv lic navigation unavailable, one UI stretch failure, final-key p95 still >100. No goalpost changes.
