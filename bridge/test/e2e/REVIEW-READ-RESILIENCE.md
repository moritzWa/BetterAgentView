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
