# Exact fa8 APP-only Initial, EOF and navigation diagnostic

One run on exact fa8d3ae1834d530f566d274ad064da246a98acac plus the saved diagnostic-only patch. Binary SHA256: 037bc748b81217a7cbdb4f5434dbfa785da911388056de45f64825505abf8b42. Full frozen real indices in local:bench-picker2, raw PTY/pyte, refresh disabled, provider CLIs stubbed as in the previous APP harness. No full Rust suite, full matrix, index reset, install or merge.

## Observations

- Initial merge maximum 1.348 ms, at most 64 rows per batch. Incremental label updates: 201, maximum 0.01946 ms for 64 labels. Single initial 2467-row label build: 0.3677 ms.
- Maximum observed UI busy interval 14.2 ms; zero intervals >=16 ms. Maximum draw 1.63 ms. Popup remained 23 rows across 176 observations. No unexpected search errors.
- First current-query **label-visible** frame: 0.464 ms after lead input, ten rows. Independent saved hidden metadata confirms all ten contain lead in the same name/ID/cwd components used by label_haystack. compute_choice_order always evaluates current needle against labels, independently of worker generations. This is meaningful label visibility, NOT a current-generation worker result or complete text search.
- Stored worker answers for lead appeared by 24.464 ms, but each answer lagged the current inventory generation. No generation-current worker frame was observed while loading. The strict helper field named first_meaningful_frame first appears at 1215.464 ms, after loading; that field measures worker-generation currency, not the independently proven earlier label answer.
- Late catalog ID absent initially; first available and matching at 447.464 ms, with 7579 candidates. It was physically rendered, selected and accepted by fenced Enter after EOF.
- Inventory reaches 15315 candidates by the 1215.464 ms frame. Combined inventory EOF plus final current SQL completion: 1593.464 ms. Thus roughly 1215 ms is inventory/current-worker settling; another 378 ms is final search refinement. These are not UI busy intervals.
- Pinned selection through the observed EOF interval, pinned Enter, late-ID rendering/Enter, and stale-query Enter refusal passed. Pinning begins at the first strict current-generation worker frame, already at full inventory; **this run does not prove pinned selection through the earlier loading batches**. Late-ID checks and full inventory EOF are independently observed. Do not overstate the helper's check name.

## Scope and gate

The bounded Initial implementation eliminates >=16 ms observed UI stretches in this one APP-only run. It does not establish the full latency/migration acceptance matrix. ff4 fresh SQL completion still fails the existing <=100 ms plausibility gate, so that matrix remains unrun. No production change or installation occurred.

Raw: results/ui-fa8.json, results/perf-ui-fa8.log, results/fa8-label-provenance.json, build/source manifests and memory watchdog CSVs. Early labels are proven from saved metadata and exact application code, not relabeled stale worker matches. One run only; no latency percentiles inferred.

Late-ID scope correction: the selected catalog target contains lead in its name/cwd. Its 447 ms availability is a late LABEL match, not a history-only hit. A history-only late-ID visibility time is unmeasured in this run. Deferred requirements are recorded in FINAL_MATRIX_TODO.md without changing acceptance bars.
