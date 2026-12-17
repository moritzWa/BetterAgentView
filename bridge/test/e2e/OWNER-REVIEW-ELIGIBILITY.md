# Owner-review eligibility verification

## Voice-review correction, 2026-12-17

The old plan assigned priority zero to every dashboard Needs Input row. Its only
content override required a final line starting with Watching or Monitoring.
Consequently, “The comparison remains running and watched; no action needed.”
and fixes “under verification before the next push” were presented as decisions.
The client instructions also incorrectly equated Done with an ended turn and
required immediate presentation, preventing autonomous skips.

The latest visible assistant reply now supplies decision, completion or progress
evidence. Fresh native question/approval/failure blockers retain precedence.
Concrete asks rank first, Task Done then Project Done results follow, and
unconfirmed replies come last. Passive progress and unanswered owner turns are
deferred despite stale Needs Input labels. Explicit completed handoffs remain
reviewable even with a stale Needs Input label or wider work still open. The
response adds `review_reason` without rewriting the dashboard status. Inventory
counts, visibility and the explicit expanded queue are unchanged. No migration.
Required approvals survive unrelated no-action wording. Negated requests,
self-answered questions and automatic CI blockers do not become decisions.
Explicit progress overrides stale Done labels unless a delivered result is also
present. New native blocker kinds reopen review without heartbeat-based keys.
Scheduled remains an owner hold even with fresh native blockers, until the
backend wakes/reclassifies it. Explicit inventory/expanded review can inspect
scheduled rows without waking them. Paused retains its native-blocker exception.

The classifier prompt separately requires a concrete human intervention. Its
policy bytes already participate in the saved-verdict hash, so replacing the
running binary invalidates old labels without editing stored sessions. Live JEV
replay: 37/39 before, 38/39 after; all six added cases passed. The remaining
automatic-CI completion disagreement still maps to Working while held. Rust:
28 passed, one live probe ignored.

Linux Space `getapp-dec15-lonf`, headless isolated files: 221 bridge tests passed,
two macOS-only preflight tests skipped. Host generated-contract and TypeScript
checks passed. Real-data replay used 36 captured dashboard rows plus the two
reported sessions with their reported stale Needs Input labels reconstructed;
all 76 latest real user/assistant texts came from read-only native history.
Both false positives appeared before and neither appeared afterward. The default
walk visited 18 unique turns and exhausted; explicit expansion retained all 38
rows. Cumulative turn keys alone suppressed repeat review across both next/list.

Matched warm replay, baseline `969167ada91817e0972d2a35f6038f1958cdb706`,
1,000 alternating samples per path after 16 warmups:

| Path | Before p50 / p95 / max (ms) | After p50 / p95 / max (ms) |
| --- | --- | --- |
| Next | 3.57 / 6.64 / 27.05 | 3.57 / 6.69 / 25.81 |
| List | 3.74 / 6.33 / 30.06 | 3.73 / 6.39 / 26.17 |

Explicit expansion: 4.78 / 8.62 / 21.76 ms. The final harness hash is
`8c1e33421b15a148255aa61e785966281e2d022c7d5c5c557697d41d4f485e0b`;
review module `b93328bf74e7213637849237a8e5e9180c9674bd148a0180bbc10b5c61d96292`.
Uploaded hashes matched. A bounded 256-excerpt evidence memo avoids repeating
classification on unchanged text; it never caches eligibility or review state.
Medians/p95 were neutral (next p95 +0.05 ms, list p95 +0.06 ms); maxima fell.
Earlier 200-sample runs varied in both directions, including a 2.02 ms list-p95
increase; the larger matched run is reported rather than claiming every sample
improved. These are local PGlite/MCP timings, not network or speech latency.

`owner-review-priority.mjs` exercises the deployed connector upload, Worker and
Neon queue using a disposable source, both verbatim false positives, actual
decisions, both completion states, snapshot refresh deduplication, exhaustion and
reopening a revised turn. `OPENCODE_SMOKE=1` also runs a private archived OpenCode
client against that read-only source and deletes its isolated profile afterward.
Set `OPENCODE_SMOKE_BIN` to the native executable, not a profile launcher that
overwrites XDG paths. The runner strips inherited profile variables.
`OPENCODE_SMOKE_CODEX_AUTH` can point to a current Codex auth file when the legacy
OpenCode auth file is stale; only the isolated profile receives that credential.
No owner-source switch or production-session mutation is used.

Limits: lexical review evidence reads the final 600 characters, not arbitrary
middle-of-message reasoning. Ambiguous returned replies carry
`unconfirmed_reply`, allowing the client to skip routine progress autonomously.
Deduplication is conversation-local: the client must preserve cumulative keys;
a new voice conversation that drops them can review the same result again.
Changed replies and changed native blocker kinds intentionally reopen. The
runtime supplies no native prompt identity, so a second same-kind prompt with
unchanged text cannot be distinguished from an already reviewed prompt.
Spoken ChatGPT Voice behavior is not
proved by model-free MCP replay or the OpenCode client.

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
