# Prepared for the next implementation HEAD only

Do not build/run the old app again. No new benchmark has been run for this preparation.
Worktree: ~/Code/agentview-bench-fix3, bench/picker-latency-fix3. Space local:bench-picker2 stays running with the FULL real OpenCode/Codex/Claude indices.

## Once the new HEAD arrives
Create a fresh bench branch from that exact HEAD. Port only bench-only instrumentation and these scripts. Resolve against the new implementation, preserving its search logic.
The app hooks prepared here are an adaptation template, NOT a new implementation:
- structured picker frame: full IDs (no suffix collisions), displayed query, answered query, selected ID, explicitly applied complete flag;
- pre-dispatch fence in terminal.rs after handle_key_with_reveal and BEFORE every Open/Restore side effect, including unhide;
- log action target + state; replace actual action with None. AGENTVIEW_BENCH_FENCE_ACTIONS=1 is set by launch().
Audit the new HEAD for other open/restore paths before testing. Refuse navigation if any route bypasses the fence.

Use PTY+pyte exclusively; --tmux now fails closed. Keep existing real-data/provider paths and stub CLIs. No fresh staging, builds, migration, or expensive runs before HEAD.
After build, hash-match source/binary/scripts in the Space. Run main comparator with identical new instrumentation/harness/data, fixed 160x50, cold + 2 warm.
Post-migration AND actual migration-typing are required (preserve old index; reset only derived v2 when all apps stopped).
watch-mem.sh LABEL LIMIT_MB MAX_SECONDS is bounded (default 1800 s), exits 70 at memory limit, 124 on deadline, kills only the isolated Space agentview process.
Parent runner must retain/stop its PID in a finally/trap; monitor failure aborts the run. Never delete another Space/image or restart the data-holding Space.

## Corrected metrics
measure_next.py replaces analyze3.py for the next report. analyze3.py is historical only.
Collect a separate settled-calibration perf log with explicit complete frames for EVERY prefix/backspace/query tested.
Use completed_truth(); missing truth is an error. Validate final full session sets/ranks separately with the deep-equivalence probe (all 9 queries).
For each input record t_ms and state, timestamp it BEFORE sending. Bound its frames by the NEXT input (including query changes/navigation) so a later revisit cannot answer it.
- echo_ms: first frame displaying typed filter, no search claim;
- meaningful_ms: matching answered query AND nonempty rows when final truth is nonempty; empty partials and stale rows never count;
- final_ms: explicit applied complete flag plus ground-truth order;
- unserved keys remain null/skipped, never silently removed from statistics.
Count ALL list replacements and same-set reorders between consecutive frames within that query visit, even before first meaningful answer. Record selected-ID replacements separately.
Report post-pause changes separately from while-typing changes using actual input intervals. Do not count a previous visit to a prefix as the preceding frame.

## Navigation safety
navigation_next.py sends real Down/Enter while answers land and changed-query/immediate-Enter. It checks intended full ID remains selected across answer arrival,
Enter receipt targets exactly that ID, and changed-query Enter cannot emit a stale action. All actions are fenced, no real restoration/open/unhide.
Refusal/pending is acceptable when query changed; it must be visible in the trace, not an accepted old-query target. Expand cases to Up/Down, sparse/empty answers and backspaces on the new HEAD.
No live navigation check has run yet: run with new HEAD only. Scripts and metric edge cases are fixture-tested; Rust hook integration will be compile-checked then.
