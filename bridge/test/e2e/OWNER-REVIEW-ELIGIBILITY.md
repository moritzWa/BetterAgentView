# Owner-review eligibility verification

## Why filtering belongs on the server

Tool guidance alone cannot prevent an ineligible candidate from reaching a voice
client. The shared review plan now filters both the default list and next-item
tools. Guidance tells the client to present one returned item, preserve cumulative
turn keys and whole-session skip IDs, use the exact candidate ID, and stop on
exhaustion. Explicit `include_other_sessions=true` widens only the next-item queue.
Outbox holds and provider boundaries still apply. No visibility is changed.

## Regression tests

The MCP tests cover decision-first ordering despite newer completed work, duplicate
titles, cumulative exact-ID skips across refreshed captures, revised reply keys,
exhaustion without Working/Idle fallback, explicit inclusion of every supported
status, passive waiter replies mislabeled Needs Input, fresh blocker exceptions,
stale blockers, generic reply reasons, possible stalls, worker/monitor deferrals,
and unchanged inventory counts. Connector-to-MCP coverage proves an answered Idle
row remains excluded until explicitly requested or published as Done. Existing
offline/outbox-hold tests remain in the suite.

Linux Cua VM `owner-review-qa`: 215 passed, zero failed, two macOS preflight
tests skipped. Typecheck passed. No owner desktop was used.

## Matched real-data replay, 2026-12-15

Baseline: `15f368f9eaca68a3bdb013e04227d4c6ee639ed5`.
Harness: `test/bench-owner-review-real.mjs`, SHA-256
`9ab64f4a1341f582b2a474ccb63763d3c0b7b45616346dc0d4a4106d0bef9542`.
Guest and host hashes matched for the harness and all three changed review modules.

The replay used all 50 rows from a captured owner dashboard and 49 latest visible
user/assistant texts available in native history. Private content stayed in
temporary replay files, not source control. Each version used the same PGlite
database, snapshot, Node 24 runtime and MCP HTTP serialization. Baseline and
candidate calls alternated after 16 warmup rounds. Each path has 200 samples.

| Path | Before p50 / p95 / max (ms) | After p50 / p95 / max (ms) |
| --- | --- | --- |
| Next item | 3.15 / 5.43 / 11.03 | 3.27 / 5.42 / 10.36 |
| Default list | 3.21 / 5.49 / 11.22 | 3.49 / 5.62 / 7.49 |

The new explicit-expanded path measured 3.06 / 5.92 / 10.44 ms. It ran after
the matched comparison, so its warmed timings are not a baseline comparison.
Default review visited 18 eligible exact IDs and then exhausted. Explicit review
visited all 50 supported IDs and then exhausted. Default list membership matched
the complete default walk. Neither walk repeated a reviewed ID.

These are model-free local MCP timings, not spoken-response or network latency.
Native health and production outbox holds were absent from this replay; their
exceptions and suppression are covered by the regression suite. This change has
no database migration or desktop rendering path.
