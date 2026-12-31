# Private mobile bridge

This Worker is separate from the public synthetic probe. It uses Google owner
login, MCP OAuth with PKCE, a private Neon database and a revocable Mac connector.
The owner is pinned to `wallawitsch@gmail.com`.

## Deployment

Run from `bridge`. Read [deployment setup](../SETUP.md) first. Existing service
relocation requires neither of the following operator commands.

```console
npm ci
NEON_PROJECT_ID=<dedicated-project> node private/provision.mjs
npm run deploy
```

Provisioning applies both SQL schemas. It creates a runtime role without schema
ownership and saves its credential in 1Password. Worker secrets receive the
runtime database URL and the dedicated Google web client from 1Password.
The Google callback is `<issuer>/auth/google/callback`.

The deployed test setup uses the **AgentVoice Free** Neon organization
(`org-purple-unit-21830200`), project `frosty-pond-48075355`, fixed at 0.25 CU.
It is not in the paid Moritz organization. Cloudflare Worker:
`https://agentvoice-private.moritzw.workers.dev`.

## MCP

Add `<issuer>/mcp` to ChatGPT with OAuth. Discovery and dynamic registration are
supported. Registered redirects are limited to ChatGPT's documented callback
paths and this server's integration-test callback. Google login and browser-bound
consent precede every new grant. Scopes are `history:read` and `messages:send`.
Refresh tokens rotate. Replay revokes the token family.

Tools: `list_sessions`, `session_brief`, `search_history`, `read_session`, `read_message`,
`send_session_message`, `message_status`, `cancel_message`, `hide_session`,
`unhide_session`, `session_visibility_status`, `list_artifacts`,
`preview_artifact` and, when `REPLY_EVENTS=on`, `session_replies`. See [reply subscriptions](../../docs/reply-subscriptions.md).

Hide and unhide require the write grant and an explicit owner request. For hide,
pass the exact session ID and a new operation ID. "Close it, next one" suffices
when the owner is reviewing a clearly identified, fully finished session. Do not
ask for another Better Agent View confirmation. ChatGPT may still require its
own on-screen approval. Unhide still requires `confirmed:true`. Never hide
sessions with pending questions, follow-ups, or ongoing work. These tools change
only the Mac's hidden-session
registry, not provider history. Requests can queue while the Mac sleeps and
expire after 24 hours. Only `applied` means the Mac confirmed the change.

### Delivery contract

`send_session_message` and `start_session` return once the database commits the
request. A successful submission returns an action-specific acknowledgment in
both `say_to_owner` and `voice_handoff`. Report it without asking for approval or checking delivery. The connector handles pickup,
retries and receipts in the background, even if the Mac is offline at enqueue.
A write receipt names the tool in `write_action`. For a write error, use
`say_to_owner` and `failure_stage`. A missing send target is a lookup failure;
a failed save is not a delivery failure. If the outcome is unknown, reuse the
same operation ID and arguments on retry. A retry never creates a second
request and may surface a known failure that needs the owner's action.

The connector hands a message to OpenCode with steer delivery. Sent while the
session is idle, it starts a turn. Sent while a turn runs, it joins that turn at
the turn's next step, so a correction reaches an agent that has not yet acted.
An action the agent already started is not stopped.

Use `message_status` and `start_status` only for an explicit follow-up or when
the outcome is needed for the owner's next instruction. OpenCode acceptance
means it accepted the request for processing, not that it wrote a user turn.
In a message status result, `delivery_confirmed` requires the exact user turn
in synced history. The connector ACK keeps its legacy admission bit for
compatibility. Only `completion_confirmed` proves a completed native turn and
a correlated reply. A start receipt cannot supply a new session ID. Use
`start_status` if the owner needs that ID later.

Send, start, and hide need the write grant but no separate app confirmation.
Queue changes and unhide require `confirmed: true`. Stale context still stops
message delivery. Read-tool errors stay bare codes.

### Inspect, edit, or retract an outbound message

- `list_outbound_messages` lists the paired source's outstanding messages, newest
  first. Filter by `session_id` or set `include_history` to include terminal states.
  Pass `next_before_sequence` back as `before_sequence` for the next page.
- `message_status` reads one stable `message_id` or legacy `operation_id`. Set
  `include_text` for the full saved text instead of just a preview.
- `edit_queued_message` replaces the entire text in place. Use the exact ID and
  `expected_revision` from the list or status. The message keeps its ID, target,
  queue position, expiry, and original history guard. Retrying the original send
  never restores the original text or creates another message.
- `cancel_message` retracts one message. Supply `expected_revision` if you picked
  it by its text, so a concurrent edit does not cancel a different version.
  Cancellation keeps a receipt and prevents pickup. It is not a data purge or
  a way to delete an OpenCode turn. Retrying cannot resurrect the message.

The Worker locks the same queue row for pickup, edit, and cancellation. Once a
connector leases a message, it can keep a durable local copy. Neither a lease
timeout nor a subsequent stale-context report makes that copy safe to retract.
A stale message held before its first lease can be cancelled, but editing does
not lift a hold. `already_accepted`, `delivery_started`, and `delivery_unknown`
all mean the requested change did not happen. Report `say_to_owner`. Never send
a second message as a substitute for cancellation.

Run `npm run test:outbound-queue` with `OUTBOUND_QUEUE_TEST_DATABASE_URL` pointing
to a disposable loopback PostgreSQL database named `outbound_queue_e2e`. It uses
the MCP SDK over HTTP and controls both lock orderings through the connector API.

### November 25–26 voice incident

Some voice turns stopped before ChatGPT called BetterAgentView (then named AgentVoice). On November 25,
ChatGPT fetched session context again instead of submitting the write. The
November 26 transcript showed reads but no send or start call when ChatGPT said
it was waiting for approval. Those turns never reached Neon. Two later sends did
reach the Worker and queue. The Mac lost network access and delivered both on
reconnect. The first receipts accurately said queued, but ChatGPT did not check
again. The Worker deduplicates retries by operation ID, the Mac checks the
session context and hands off to OpenCode, and its durable acknowledgment marks
native admission, not task completion.

### Artifact previews

`preview_artifact` always returns an original MCP file attachment and asks
ChatGPT to present an **Open preview** link. There are no alternative widget,
embedded-view or legacy-renderer tools to choose from. The tool does not claim
that a file is visible before the user opens it. UTF-8 HTML uses the ordinary
embedded text resource that worked in the native iPhone file viewer; binary
files use base64 resource contents. It never returns an MCP Apps template.

History sync does **not** discover files or upload paths mentioned in chats.
Publish an exact file only after the owner approves its transfer to the private
bridge and ChatGPT:

```console
agentview bridge publish-artifact --session-id ses_example --file ./output/index.html --confirmed
```

This uploads that one file unchanged, associated with the exact session. It
does not collect sibling assets, resolve imports or publish a public website.
This file transport does not yet implement the planned multi-file artifact
registry. Do not call a relative-asset HTML page fully previewable merely
because its entrypoint was uploaded. Folder registration and asset delivery
remain separate work; authors are not required to flatten their source files.
An explicit ZIP can carry a bundle for download, but is not a live HTML preview.

Only files up to 512,000 bytes are accepted. Text must be UTF-8. HTML, text,
PNG, JPEG, PDF and ZIP are accepted attachment types; only HTML has been
visually verified on iPhone so far. There are at most 128 immutable published
files per paired source. Repeating an identical command returns the same ID;
changed bytes create a different revision. `list_artifacts(session_id)` returns
metadata, and `preview_artifact(artifact_id)` returns bytes only after a live
owner/source grant check. Deleted sessions hide their attachments. Revoking
the bridge grant stops new retrievals, not copies already delivered to ChatGPT.

Deployment needs the additive `av_artifacts` table from `private/schema.sql`
and runtime SELECT/INSERT permission on that table. Do not re-provision or
replace existing credentials. Apply this migration only with operator approval,
then deploy the existing Worker and refresh its tools in ChatGPT. Nothing
uploads automatically after installing this change.

The instruction queue is separate from mirrored messages. Stable operation IDs
deduplicate cloud writes. Stable OpenCode message IDs reconcile local admission
after a lost response. Rewritten context requires a fresh read and confirmation;
appended turns and streaming suffixes do not invalidate a queued instruction.
Native permissions are not bypassed. Queued does not mean executed.

### Voice behavior: overview, deep dive, send

Behavior is steered by three layers, in order of reliability. Server-side logic
and result shape decide what the model sees; tool descriptions and server
instructions only advise how to use it. OpenAI documents that ChatGPT uses MCP
server `instructions` and recommends keeping the first 512 characters
self-contained, so the mode rules sit at the start. Whether Live voice follows
them has not been observed here; do not rely on text alone.

- **Overview.** `list_sessions` returns a `digest` first: a headline, at most 3
  `top` items (session, concrete decision, urgency, whether it is confirmed),
  names-only `more`, and `data_age`. Native `needs_you` rows are confirmed. A
  recently finished session whose last assistant message looks like a question
  or blocker (a `?` or a phrase such as "please label") appears as a less certain
  `possible_decision`, or `unconfirmed_ask` if the desktop never classified it.
  The native `counts.needs_you` is unchanged; the digest total can be larger.
- **Why "done" can still need the owner.** The classifier labels only the last
  ~2,000 characters once per turn with a small model, only for sessions under
  24 hours old, and a held (background-job) session reads as working unless its
  message contains `?`. Misses, failed requests and missing keys all leave a turn
  as done. The digest check is a backstop, not a replacement for the classifier.
- **Deep dive.** `session_brief(session_id | query)` returns the original task,
  the latest eight text messages with the final reply up to 8,000 characters,
  decision candidates, `data_age`, and `send_params`. A spoken name such as
  "diagram bench" matches "diagram-bench", and "sales tools" can match a
  title containing "sales tool". Several matches return candidates
  without conversation text. It is read-only.
- **Send.** Call `send_session_message` as soon as the owner gives the instruction.
  Pass `session_brief.send_params` if already available. A hidden session can be
  resolved by its title, raw ID, or dashboard ID. The connector removes its
  hidden flag only after native admission. An offline save leaves it hidden
  until delivery, and a later manual hide wins over delivery retries.
- **Freshness.** Reads use the latest available data without waiting for a
  refresh or asking the owner to retry. Age and sync state stay in metadata
  for diagnostics. Missing data is reported separately.
- **Call log.** Every authenticated MCP call appends `{time, method, tool, duration,
  phase durations, result size, error code}` to a per-hour bucket in the Durable
  Object, kept 14 days (at most 1,500 calls per hour). No arguments or results are
  stored. `GET /v1/timings?hours=24` returns it with a read token;
  `node test/e2e/latency-log.mjs --since-hours 24` summarises it.

- `read_session` defaults to recent messages. Forward and backward pages preserve
  source order under the response budget. No newer messages means an empty page,
  never a substituted older reply. Messages that do not fit the remaining page
  budget appear on the next page instead of being cut to fit.
- The visible overview keeps messages up to 600 Unicode characters whole. If
  the preview budget runs out, select a directory or use `session_brief`.
  A cut overview excerpt has `user_truncation` or `agent_truncation`. Cut brief
  and history messages carry `truncated: true` on the message itself. Call
  `read_message` with the session ID, `message_id` and `offset` (zero for the
  full synced message). Pass `next_offset` back as `offset` until it is null.
- `search_history` returns a short passage around the first matching term (400
  characters by default, `excerpt_chars` up to 2,000) and its Unicode character
  offset for `read_message`, newest first. It returns 8 matches by default, at
  most 30 per call. `next_offset` (null on the last page) continues the search:
  pass it back as `offset`. Order is deterministic, so pages never repeat a match
  unless new matching text arrives between calls. To read more of one match, call
  `read_message(session_id, message_id, offset=excerpt_offset)` rather than
  widening every excerpt.
- Pass `list_sessions.next_after` verbatim. A changed list rejects its old cursor
  rather than silently skipping sessions. Start again without `after`.
- `list_sessions` rows are compact by default: id, title, folder, status, health,
  attention and next action, without message text. `detail=true` adds the recent
  messages described below. `session_brief` is the way to read one session.
  The compact default exists because three copies of every row's messages cost
  about 12,000 model tokens for 14 sessions.
- `list_sessions` gives a Cmd+K-style recent overview by default. For active
  or needing-attention questions, `status="active"` selects working/waiting rows
  and a small recent set whose final replies still need assessment. Whole-set
  counts remove the need to page through completed rows looking for a blocker.
  `view="all"` retains exhaustive inventory access.
- Each listed row includes its exact working `directory` and a `project_name`
  folder label, so ChatGPT can group sessions without guessing their project from
  titles. The folder label is not a canonical Git repository identifier.
- `recent_messages` contains the last two nonempty visible messages per role
  (two user messages and two assistant text replies), in original source order.
  Tool calls, results and reasoning are excluded. Each message appears once,
  with its ID for deeper reads.
- Short messages remain complete. Long messages preserve their first 20% and
  last 20%, capped by the shared 24K-character overview budget.
  An explicit middle-omitted marker and character counts describe what was cut.
  This preserves opening TLDRs and closing questions without copying huge replies.
  No extra summary-model call or copy of tool output is made. `done` means the
  latest turn ended; it is not proof that the task is finished or needs no reply.
- The connector applies the desktop control/status overlay and reuses the exact
  saved desktop turn classifications without additional model requests. If no
  classification exists for that turn, its reply is marked for review rather
  than presented as proof that nothing needs attention. Context freshness and
  runtime freshness are reported separately. New sessions without mirrored
  history still appear in active counts; their context is explicitly unavailable.
- Authenticated MCP reads renew mobile activity at the router. Sends and starts
  skip that round trip and schedule a connector wake after commit.
- Revocation is rechecked after tool waits and inside queue mutations. Expired,
  never-admitted confirmation requests no longer block later operations forever.

## Free-tier behavior

Idle connector polls use a SQLite Durable Object, not Postgres. Polls wait up to
20 seconds, about 4,320 requests per day for one Mac. The daemon syncs history
on demand: a phone read starts it and keeps it going for five minutes. While
idle it publishes status every 15 minutes, which never touches Postgres, and
backfills history once a day. A failed pass retries after 15 seconds in use and
after an hour while idle, and does not mark history fresh. `mac_presence`
reports the connector heartbeat separately from history freshness. Accepting a
queued message does not mean the Mac is online.

Reads wake the connector at once, but available content returns immediately.
The dashboard may wait up to eight seconds for its first usable snapshot.
Sync age is diagnostic metadata, not a warning or a retry instruction.
Each session fails alone: a bad session is retried with backoff (5, 15, 30, 60,
120, then 300 seconds) while the rest keep syncing. A batch the cloud refused
inside its transaction (HTTP 400, 409, 413, 422) is dropped. A batch with an
unknown outcome (HTTP 5xx, unreadable receipt) is held and retried byte for
byte, because the cloud may have committed it and a rebuilt batch would fail
`cursor_gap`. A restored journal, or a baseline the cloud already has, is healed by a
`replace` upload: the new copy is written beside the old one, and reads keep
returning the old copy until the last chunk is confirmed. Then the pointers swap.
`agentview bridge verify` compares each local projection with the cloud copy and
prints mismatches only, never message text. Each check-in reports `behind` and
`behind_since`, so `mac_presence` can say how many sessions have not reached the
cloud and for how long. `list_sessions(status=active)` returns blocked sessions and done sessions that still
have a next step. `status=done` still returns every finished turn. `status=needs_you`
is only the explicit blockers. A follow-up is a done session whose last synced reply
still states unfinished work, such as 58/60 or an explicit next step.
A closed reply ("nothing else needed") is not a follow-up. Follow-ups look at the
last week only, and only the end of the last reply.
`session_health` reports running, idle, potentially_stalled, or failed from the Mac's
OpenCode database. A long tool or shell call stays running. A failed read, a bridge
restart, or a stale snapshot is unknown, not a stall. Overview rows carry only the
word. `start_session` queues a new OpenCode session with the same write grant
as a send. Neither needs per-action approval. The session ID is returned only
after OpenCode creates
it. A queued start is not a started session. Deployment needs the additive
`av_starts` table and `GRANT USAGE, SELECT ON SEQUENCE av_starts_sequence_seq`.
`agentview bridge status` shows `stuck_sessions`,
`held_batches_for` and the last pass duration.

At 0.25 CU, 100 CU-hours covers 400 active hours per month. The daily
backfill is a few of those; the rest is phone use. Free also allows 5 GB of
egress per month, and going over suspends the database until the next month.
Check both with `npm run usage`. Continuous active use can exceed Free compute. The 1 GB database limit includes indexes and
receipts, not just text. No always-free claim is made without measuring usage.

Expired OAuth rows, receipts and abandoned staging rows are not automatically
purged yet. Monitor storage before sustained use. Do not delete unacknowledged
receipts or staging while a connector can retry them.

## Tests

```console
npm test
node test/e2e/cloud-vm.mjs
node test/e2e/tool-contracts.mjs
```

The second command is an operator harness for the prepared Cua macOS VM. It
requires the disposable `vm_environment.py` service, the test BetterAgentView binary
and the signed-in browser forwarded on port 19949. It uses synthetic sessions
and a deterministic local model. No paid model credential is needed.
The third command tests the deployed cloud tool contracts with a disposable,
source-bound synthetic projection and simulated status metadata. It does not
execute an agent or change the personal primary source. Fixture grants and rows
are removed on exit.

Verified against the deployed Worker and Neon: owner Google login, code/PKCE
exchange, actual OpenCode history projection, tool-output canary exclusion,
remote admission and reply sync, retry deduplication, revert/unrevert, forks,
dashboard-independent login-item delivery, offline queueing, refresh rotation and
revocation. Actual authenticated ChatGPT text search and approved send/reply have
also passed. The owner confirmed private iPhone Live, and its synthetic phone
test reached the outbox. Personal-history sync is now enabled: the initial
snapshot committed 2,608 sessions and 72,252 messages. An authenticated MCP read
matched source-visible text exactly without logging it. The login daemon runs
independently of the dashboard and retains shared V2 service discovery.

Backend queries can read copied text. OpenAI sees retrieved content. Logs exclude
request bodies, SQL, credentials and URLs with codes. The source database and
provider credentials remain local. Full encrypted backups and remote wake are
not part of this implementation.
