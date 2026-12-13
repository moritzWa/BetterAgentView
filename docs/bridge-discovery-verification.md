# Bridge discovery rollout verification, December 13, 2026

## Discovery

The installed bridge stopped publishing runtime snapshots because discovery
exceeded the existing eight-second SQLite deadline. The latest-user metadata
subquery filtered a reconstructed JSON role through the V1 compatibility view.
That walks intervening assistant/tool payloads instead of using V2's typed
message index. The fix rewrites only that exact V2 metadata subquery. It keeps
synthetic filtering, sequence order, all other metadata and the deadline intact.
Legacy and mixed-projection queries keep their existing paths.

Verification used the complete 32 GB paired database, not a session subset:
6,666 V2 sessions, 726,408 messages and 2,605 root records. An APFS main-first,
WAL-second clone was taken while a read transaction pinned a nonempty WAL epoch.
The WAL salts were checked and the isolated copy passed SQLite quick_check.
The source was opened read-only. Subsequent test writes targeted the clone.

The Linux container storage was full and the Linux VM's disk could not hold this
database, so this used the full-data headless Mac fallback. No owner GUI or
shared OpenCode restart was involved.

The opt-in profile is reproducible with an isolated snapshot:

~~~sh
AGENTVIEW_DISCOVERY_SNAPSHOT=/path/to/isolated-full.db \
  cargo test --lib profile_discovery_snapshot_queries -- --ignored --nocapture
~~~

Both paths used bundled SQLite 3.45.0, fresh read-only connections, identical
views, the same complete record query and alternating before/after order.
There were 20 measured warm pairs after a warm-up. Every returned metadata
record was byte-identical on every pair; all 2,605 roots were retained.

| Path | p50 | p95 | Maximum |
|---|---:|---:|---:|
| Compatibility-role lookup | 1,196.489 ms | 2,559.876 ms | 2,559.876 ms |
| Native typed-user lookup | 182.808 ms | 1,396.967 ms | 1,396.967 ms |

These are client-side SQL timings, not OpenCode server-stall or network timings.
They do not claim cold-cache performance. Unit coverage also checks indexed
query plans and SQLite VM-step reduction without a wall-clock assertion, exact
metadata for every supported message kind, synthetic exclusion, sequence order
and unmigrated V1 retention.

The candidate then completed the actual paired runtime's read-only audit in
9.747 seconds; the SQL phase took 3.945 seconds. Before the fix that audit had
failed at the unchanged query deadline.

An independent OpenCode v2.4.1-local.1df685a13b process ran against the complete
clone, with its own HOME, XDG directories, authenticated loopback port and
authority record. Real shell creation/deletion drove the actual runtime audit
through idle, working and idle again. Audits took 9.643, 5.547 and 2.463 seconds.
Its fixture appeared with the correct state each time. The existing runtime
snapshot cap remained 1,000; the underlying complete SQL result was verified
separately. No cap or history window was reduced for these numbers.

The isolated server had no owner credentials, plugins, paid model calls or
external MCP connections. No model was needed: it ran a bounded sleep shell.
The shell, fixture session and server were removed after the check. Harness
SHA-256: 81fd3274b844e1c6c462662a7528f1084f8b1bffa3de35de72d59553373b4a18.

## Terminal CI

The exit failure was reproduced by pausing the consumer for 300 ms before its
final Enter. The old predicate accepted text echoed inside the filter composer;
the next Escape cancelled that editor instead of exiting the dashboard. The
replacement waits for the actual result row and a closed composer. The delayed
consumer is retained as a deterministic regression.

An owned Linux Space passed all 41 runnable PTY tests, including the actual
two-shard CI runner, plus ten repetitions of the affected test pair. Four
real-host probes were intentionally ignored.

The original history-budget failure was not causally reproduced. Its two-second
assertion is unchanged. Failures now include elapsed time and provider/render
timings rather than a generic assertion, so a future failure can distinguish
provider subprocess startup, query time and rendering. No timeout was loosened.

## launchd resource-limit reproduction

SQL improvements alone did not fix repeated fresh-daemon gate failures. A
same-binary, same-full-snapshot isolated launchd comparison identified the
remaining cause. Interactive jobs completed in 5.582 and 4.339 seconds, returning
all rows (1,588,825 JSON bytes). Standard jobs hit the unchanged query deadlines
in 18.426 and 22.131 seconds, returning no session rows (171 JSON bytes).
Child CPU time was respectively 0.864/0.664 and 0.392/0.313 seconds. Order was
Interactive, Standard, Interactive, Standard. These are two observations per
policy, not percentile estimates or cold-cache claims.

The test jobs used their own HOME/state and a consistent full APFS snapshot in
the harness temporary directory. All jobs were booted out after completion.
The first attempt put its Python harness under Documents; launchd could not
read it, so those runs were excluded, not counted as performance failures.

The bridge now installs ProcessType=Interactive. Voice reads/replies depend on
this job responding; Adaptive cannot identify those HTTPS requests as XPC
transactions. No Nice, CPU limit, query timeout, history window or alert was
changed. Existing installations need their bridge login item reinstalled.
Changing only the existing daemon policy and restarting it passed the actual
installed-to-deployed idle/working/idle/removed gate in 46 seconds. The source
change and the final installer still require their normal checks.

## Other checks

- 1,375 library tests passed; 22 opt-in tests were ignored in the normal suite.
- Rust 1.75.0 Clippy passed for all targets with warnings denied.
- The installed bridge release gate and deployed MCP checks remain required
  after merging and installation. The isolated evidence does not replace those
  rollout checks or claim ChatGPT Voice speech coverage.
