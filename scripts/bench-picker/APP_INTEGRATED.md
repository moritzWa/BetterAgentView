# Two-arm actual APP: c1 native0 versus ab08 integrated inventory/UI

## Outcome

The combined candidate improves inventory EOF from roughly1.2–1.7 seconds to118–217 ms and has no observed >=16ms UI stretches. It preserves full maps/order/actions. **Short APP acceptance still FAILS:** meaningful archiv lic history first appears196–214 ms after input, and three of four candidate initial full answers take about1.7 seconds because real priming work runs ahead of deferred deep search. No full migration matrix, install or merge.

All eight APP cases completed without exceptions. The run exits nonzero because the two integrated archiv lic early-loading selection scenarios remain unexercised, not because the APP crashed. Both raw failures are preserved. No extra diagnostic or rerun was launched after seeing these results.

## Exact sources and matched instrumentation

| Arm | Runtime commit | APP SHA256 |
|---|---|---|
| Baseline native0 | c1d5f9468d46d999d0dc043174921953a8c921b1 | 909c56e56666e3fb00ff2fc6045fab443c5861171f4a4f46890cacd5c566d788 |
| Integrated append-only worker plus UI | ab08c27b9ee21506a5e1b834172c77483fad880f (atop f903e8b4dfc1b97434f97490639713923d20c01a) | 2462f94a38b697f693534f7bd45a8101892d43629976ce3279de03934bd387c9 |

New OWN exact-commit worktrees. Surgical identical observer insertion adds50 lines/two changed lines, not old fa8 App/terminal bodies. All new runtime batch-budget/reprojection/generation behavior is preserved. Both baseline and candidate were rebuilt with the same surgical observer set, omitting the older internal attribution logs in BOTH. Five source hashes matched after upload, including picker_search.rs. Runtime/UI owners report one combined full Rust1.75 suite (1242lib+23main+integration/doc), strict Clippy and fmt green; this task did only release APP builds.

Counterbalanced baseline/candidate then candidate/baseline, two repeats, reversed query order in repeat2. Fresh APP/worker for each query/arm/repeat, eight launches. Same per-arm workload as prior proof:84 typing keys per arm,168 total because there are now TWO arms rather than three. Exactly60/90/120ms/key passes. Old252-key/twelve-case proof is untouched.

Raw PTY/pyte160x50, full frozen real Claude/Codex/OpenCode indices, all three providers verified in every log, real15315-ID final inventory. Same documented disabled refresh/unrelated provider CLI stubs, no corpus subset/row cap. Fresh means reader/worker, not cold OS/gVisor cache. Frozen proven history-only targets reused; no new target scan before this pair. Both arms use the existing popup-visible input gate (50ms wait_for polling), not an artificial delay or early-input hold. Input-to-answer timing starts before actual query writes. Initial rows already loaded at input vary and are recorded.

## First meaningful history, inventory EOF and complete answer

Two repeat values in every cell, milliseconds from actual query write. Labels are not history answers; input echo alone never counts. Same current-query provenance as APP_NATIVE.md.

| Arm / query | First label | First visible history-only top rows | Inventory EOF | Full visible complete map |
|---|---:|---:|---:|---:|
| c1 baseline / lead |78.25,2.78 | label-filled top ten |1671.25,1288.78 |1914.25,1467.78 |
| ab08 integrated / lead |3.53,2.96 | label-filled top ten |117.53,211.96 |217.53,1701.96 |
| c1 baseline / archiv lic |none |1261.32,1232.88 |1250.32,1225.88 |1421.32,1345.88 |
| ab08 integrated / archiv lic |none |214.31,195.84 |217.31,197.84 |1714.31,1710.84 |

The integrated archiv lic first meaningful history precedes EOF by only3/2 ms, rather than requiring EOF as baseline does. That is progress, NOT a <100ms pass. The first source fast map is ready much earlier than any visible matching metadata. Distinguish these phases instead of changing the bar.

The chosen true history-only Codex target remains absent from initial hidden registry, false for current label haystack, true in actual indexed query results. First target availability is at EOF in the integrated arm: lead117.53/211.96 ms, archiv lic217.31/197.84 ms. Its controlled physical page rendering plus intended-ID fenced Enter occurs later, at233.53/1714.96 ms for lead and2214.31/2208.84 ms for archiv lic (position2082, intentional navigation). Physical navigation time is not backend search latency. All eight target render/Enter and stale Enter refusal checks pass.

## Proven priming delay, not an inferred UI timer

Representative exact trace: results/perf-app-integrated-integrated-r0-archiv_lic.log, input1796390764053.6912ms.

| Relative time ms | Actual receipt |
|---:|---|
|42.31 | worker fast answer ready,99 matches,33.25ms fast work |
|78.31 | first observed inventory candidate-count growth beyond initial2467 |
|210.31 | main applies that current-query first answer |
|214.31 | first actual history-only top rows, candidate count15259 |
|217.31 | inventory EOF |
|1591.31 | worker logs primed in1.5488974s |
|1593.31 | Claude deep starts/completes its tiny portion |
|1687.31 | Codex deep completes95.60ms |
|1710.31 | OpenCode deep completes118.48ms; full answer ready |
|1714.31 | APP draws complete answer |

The initial1.5s full tail here is REAL queued prime work ahead of deferred deep, not an assumed1500ms UI poll timeout. Other delayed candidate cases log primed in1.543081975s and1.540908736s. Native0's queue-empty behavior still handles a queued Prime message before deep. Runtime owner received this exact trace; no scheduler patch was made here.

UI attribution remains bounded by available evidence: raw draws provide candidate counts/order-of-visible-top IDs/single target inventory+history status; first count growth is only an upper bound on Initial reception. No exact Initial-received marker, per256 loaded-ID range, or unprojected-fast-map ID dump was instrumented. The99-hit worker-map count and readiness come from the real worker log. Do not invent a numerical decomposition of metadata arrival/reprojection work. UI owner is reading existing raw evidence and owns the next minimal fix; no additional Space probe was started.

## Navigation and full correctness

Integrated lead pins occur27.53ms (7579 candidates) and17.96ms (2467 candidates), loading=true. Real Down/Up/Down observed before EOF, exact selected ID stable across many subsequent inventory increments and full refinement,2/2 candidate cases. Baseline lead also passes2/2.

For archiv lic, the integrated first nonempty interval before EOF is only2–3ms and the harness reaches usable latest state at/after EOF, so it cannot exercise the complete pre-EOF Down/Up/Down scenario. It is FAILED/unproven, not an observed wrong-ID action. No retiming after EOF or synthetic inventory pause is used to turn it into a pass. Baseline archiv lic has no choices during loading and likewise cannot satisfy this scenario. The narrower two-arm failure does not erase earlier six lead early-pin passes.

All32 expected full metadata/snippet and complete choice-order exports exist and match across both arms, all repeats and initial/typing states (16 per query). lead2510 indexed results/2506 visible choices; archiv lic2204/2169, same frozen eligibility policy and immutable signatures. All three providers confirmed in every run. No unexpected search-error notice or stale target action. Positive-query loading shows Loading saved sessions rather than a false literal No matching status; a pending zero-choice frame is still not a meaningful answer.

## Warm typing and UI

| Arm | Typing keys / coalesced | Meaningful first p95 / max ms | Full final-key n | Final p50 / p95 / max ms |
|---|---:|---:|---:|---:|
| c1 baseline |84 /0 |12.36 /16.88 |12 |67.82 /89.09 /89.09 |
| ab08 integrated |84 /0 |12.65 /14.00 |12 |65.59 /84.12 /84.12 |

Both arms pass the <=100ms warm final-key gate in this sample. This does NOT compensate for initial history-first196–214ms and initial full217–1714ms. Small-n nearest-rank percentiles; do not mix with prior three-arm intervals or call a stable production p95.

All1568 observed popup states remain23 rows. Candidate four runs maximum busy intervals9.5–10.6ms, ZERO >=16ms including draw. Baseline repeat0 lead has32.0ms and53.1ms draw-phase stretches, neither overlaps diagnostic exports. Other baseline runs are below16ms. Both raw baseline stretches are retained, not discarded as noise; n1 does not establish causation. Full-map SHA export stays outside timed query intervals in both arms, with explicit observer-overlap attribution.

Direct20ms APP PID sampling: maximum sampled RSS c1 baseline292.31MiB, candidate675.89MiB. VmHWM is unavailable in this sandbox, so true process peak is unknown. Candidate's observed larger memory accompanies uninterrupted priming; no causal memory attribution or RAM-improvement claim. Process and aggregate Space raw samples are retained.

## Scope and next constraint

No production runtime source edits, SQL variant, migration matrix, release/install/merge, original index mutation, reset/copy or Space lifecycle operation. All own APP/PTY/sampler/watchdog processes stopped. Current binaries, full real indices and both old/new raw reports preserved. Rejected covering cache was already removed ONLY under the explicit retention decision, with exact receipt24b63e7; no other cleanup.

User/runtime/UI owners own the next focused scheduling and projection change. Existing bars unchanged: meaningful history before EOF and<100ms, no false empty status, full final p95<=100ms, no UI>=16ms, full provider recall/order/snippets and intended-ID safety. This short proof does not yet justify the full migration matrix.

## Artifacts

APP_INTEGRATED_PLAN.md; surgical prepare_integrated_hooks.py; exact source patches/hash manifest; eight APP JSON/raw perf files;32 full-map/order exports; direct PID samples; release build logs/manifests; memory watchdog CSVs; app-integrated-analysis.json. inventoryapp-status.json is terminal only after publication. Outcome: full parity/actions/geometry/warm typing/UI pass for candidate; initial meaningful-history and complete-answer bars fail; archiv lic early-pin scenario remains unproven. No further experiment started.
