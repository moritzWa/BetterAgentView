# Owner-review read resilience, December 17, 2026

## Incident evidence

Read all 789 retained `/v1/timings` records covering December 16 17:16:52.546Z
through December 17 15:43:07.350Z, and the installed connector's relevant daemon
log interval. Times below are December 17, Eastern Standard Time.

| Time | Observation |
| --- | --- |
| 10:19:37 | Local runtime operation took 22.022 seconds. |
| 10:21:56 | Local runtime operation took 17.057 seconds. |
| 10:23:12.614 | Completed HTTP 400, unspecified method/tool, 97 ms. |
| 10:24:19 to 10:24:30 | Connector network timeout and recovery. |
| 10:24:27.295 | `search_history` completed in 600 ms, HTTP 200. |
| 10:25:43.186 and 10:25:46.797 | `next_visible_session` completed in 472 and 444 ms. |
| 10:25:58 to 10:33:16 | Further connector delivery network failures. |

No completed `next_visible_session` trace appears near 10:23. Historical
Cloudflare telemetry retrieval with the existing Wrangler identity returned 403.
The original request's arrival and stalled phase therefore remain unproven.
The nearby network failures are evidence of instability, not proof of causation.

History freshness describes the later history search. Review separately reads
owner-view runtime metadata, pending action holds, and latest user/assistant
turns, then rechecks the grant. A successful history search does not establish
health of those dependencies or of the earlier request.

## Confirmed failure mechanism

Before the fix, database connection/query/close and MCP transport teardown had no
total request deadline. The Worker waited for database close before returning an
already-computed response. Its timing log was written only after that wait, so
a hanging dependency could withhold both the result and its diagnostic trace.
Fault-injection regression tests reproduce this mechanism independently of the
unavailable original client trace. They do not identify which dependency failed
in the historical incident.

## Contract

Recognized `list_visible_sessions` and `next_visible_session` calls have one
12-second server-side budget across connection, authentication, gate reads,
selection, grant recheck, serialization and teardown. Dependency continuations
check expiration before starting another operation. Timeout is an MCP tool
error with the action, retry guidance, and no candidate or exhausted result.
Connection/query timeouts apply only to these reads; mutations are not retried.

Recognized transient connection or selection failures get at most one complete
retry with a new database connection, authentication and view reread. Validation,
authorization, query cancellation and arbitrary exceptions are not automatically
retried. Retries share the original deadline and never reuse partial selection.
Existing explicitly observed offline-first snapshots remain supported; this
change adds no historical/fabricated fallback after a failed dependency.

Each recognized review read emits privacy-safe arrival and outcome audit events,
paired by a server-generated request ID, also returned as `X-Request-Id` and
included in authenticated timing records. Logs omit arguments, session IDs,
titles, text, SQL and credentials. The outcome records the last dependency phase.

## Limits

Before envelope recognition, MCP POST bodies are capped at 1 MB and three
seconds; an incomplete body returns HTTP 408 and cancels its reader. Body-read
time is subtracted from the review's total budget. No action-specific reply can
name a tool from an incomplete envelope. The server cannot bound network
delivery after the Worker returns, a suspended Worker event loop, or ChatGPT's
own tool/voice handling. Expiration initiates connection cleanup immediately,
even if a gate call has not returned, and owns cleanup through `waitUntil`.
Cancellation prevents further dependency calls and late result publication; it
does not promise cancellation of an already-running Durable Object operation.
Direct MCP, isolated replay and installed-bridge gates do not verify what
ChatGPT Voice says. Never test against the owner's main ChatGPT account.

## Isolated validation

Cua Linux replay compared priority-policy baseline `55292c1` with candidate
`895f96c` using `bench-review-transport-real.mjs`. Both workers used identical
PGlite data and gate stubs. The timer covered `application.fetch`, authentication,
MCP SDK transport and complete JSON body consumption. Connection teardown and
audit sinks were no-ops in both versions; no network or Cloudflare timing is
included. The capture contained 36 real dashboard rows plus two reconstructed
reported labels, with 76 latest user/assistant texts.

| Path, 1,000 samples each | Before p50/p95/max, ms | After p50/p95/max, ms |
| --- | --- | --- |
| Next | 3.541 / 6.785 / 42.416 | 3.572 / 6.200 / 24.853 |
| List | 3.593 / 5.863 / 38.846 | 3.739 / 7.214 / 44.286 |

List added 0.146 ms at p50 and 1.351 ms at p95 in this matched run. This is not
a zero-overhead claim. Candidate IDs, review keys and ordered list IDs matched
exactly throughout. Default traversal/list both covered 18 eligible rows;
expanded traversal covered all 38. Expanded inventory contained 34 rows under
the unchanged baseline policy, which omits four worker/monitor rows.

Contracts and typecheck passed. The sequential Node suite had 267 tests:
265 passed, none failed, two existing platform-specific preflight tests skipped.
This includes 44 timeout, retry, authorization, cancellation and cleanup cases.

- Capture SHA256: `1e4ef6681dd173eea911d8732d9054d12b53e58f27bb435ed00b53532533039c`
- Harness SHA256: `a39f5f5f6963506a264632094a78b6e1b2ae5a29e4508e8e2a3a12172574c573`
- Worker SHA256: `b1ddf87d47f9feae1ac83486504cd83387e74a6b97cbd25f98ccd1af3b3be2e9`
- Generated MCP SHA256: `88d3e1a875dee0ad673401b06e2f35039883c84e0c2cea7d1c1c00eefeaebbed`

Before deployment, the deterministic primary-source read probe made ten calls
per tool through real HTTPS/Neon/installed-connector data. Next p50/p95/max was
431/696/696 ms; list was 402/423/423 ms. The probe removed its temporary read
credential. Post-deployment measurements and native MCP smoke are separate
from this isolated replay.
