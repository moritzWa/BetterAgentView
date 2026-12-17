# Start conflict investigation, December 17, 2026

## Production evidence

Read the exact cloud start row, the 15 latest start receipts, the native session
metadata for the two avatar sessions and retained MCP timings around the report.
No owner task or native session was changed.

All times below are UTC:

| Time | Evidence |
| --- | --- |
| 20:02:12.564 | First `start_session` call succeeded in 4,709 ms. |
| 20:02:16.578 | Cloud row saved for `understand-mobile-avatar-20261217`. Directory input was `code/understand`. |
| 20:02:25.703 | `list_visible_sessions` began; it returned `review_read_timeout` after 7,312 ms. |
| 20:02:44.118 | A later `start_session` returned `operation_id_conflict` in 605 ms. |
| 20:05:10.853 | A new operation ID saved another avatar start successfully. |

The original row is `started`, with session
`ses_d7a66d20dffeY0mHnD0Kl1Z7t8`. The second avatar session is
`ses_d7a64216effen0MYK7tRxy3dkK`. Both native rows have canonical directory
`/Users/m/Code/understand`. Directory resolution worked for the reported input.

The conflict check compares the saved payload hash against the submitted
operation ID, directory and text. Reusing an ID with changed directory spelling
or changed task text must fail. Rejected arguments are not retained in logs, so
the evidence cannot identify which field changed. The implementation must not
guess that the two tasks are equivalent or launch a second session automatically.

The bug was recovery guidance: the error said `delivery_state=not_sent` and
"Not started", then suggested a new ID. That described the original request
incorrectly and could cause duplicate work after a successful first call.

The list timeout was separate. Trace
`b95ad5ed-da68-4f22-8e82-6a340560d8a9` records `failure_stage=handler`, one
attempt, 1,391 ms connecting, 1,364 ms authenticating and a 4,000 ms
`review_turns` database timeout. The outer 12-second budget did not expire.
Its snapshot was 261,077 ms old; that alone does not explain the SQL timeout.
This change does not alter read budgets, retries or candidate selection.

## Fix

- Preserve exact-payload idempotency and rejection of changed-payload reuse.
- Attach the original source-scoped public receipt to a start conflict.
  Never include the original task text.
- Report the original created session when known. Without a receipt, report an
  unknown original outcome rather than claiming nothing started.
- Tell clients to inspect the receipt or status before replacing an ID.
- Require fresh unique IDs for distinct new requests, including requests with
  the same project, date or text. Preserve directory spelling on exact retries.
- Keep all directory existence, ambiguity and canonical-home security checks.

## Regression coverage

`starts.test.mjs` covers conflicts before admission, during a lease and after
native acknowledgment; changed text and equivalent directory spellings; exact
retries; no task-text leakage; and four independent same-text requests across
home-relative, tilde and basename forms. Every distinct request receives its own
session ID. Conflicts and retries enqueue no duplicate start.
