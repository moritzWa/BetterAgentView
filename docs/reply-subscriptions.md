# Proactive session-reply updates for BetterAgentView MCP (research and prototype)

Question: after ChatGPT (especially Voice on mobile) sends messages to several
sessions, how does the owner learn about each new agent reply without asking?

Research date: 2026-12-18. Sources are listed at the end. Nothing here was
tested against a live ChatGPT host; see "Not verified".

## Verdict

| Channel | Can it wake or speak? | Where it works |
| --- | --- | --- |
| MCP `resources/subscribe`, `notifications/resources/updated`, `subscriptions/listen`, GET SSE stream, progress notifications | No. All need a connection the client holds open, and they deliver to the client library, not to the model. OpenAI documents none of them for ChatGPT. | Only while an MCP client process is connected (Claude Code, OpenCode, SDK clients) |
| **MCP Events** (`events/subscribe`, signed webhook) | Yes, starts a model turn in the chat that subscribed. Text reply only. | ChatGPT Work chats on web, Work chats in the desktop app with Cloud selected, and dots. Not iPhone Voice. |
| iPhone/Android Voice call | **No supported way.** OpenAI Support, 2026-10-27: no supported way for a background MCP task to make an active Voice call speak, whether the user is talking or silent. A user report (codex #50079) saw the event arrive in a Work Voice session and the call stay silent until asked. | Never proactively |
| Dot (always-on ChatGPT agent, Plus/Pro, global as of 2026-12-18) | It can message the owner through push notification, Apple Watch, iMessage/RCS, Slack, email. Calls started by the dot are "planned for after launch". MCP Events work with dots. | Out-of-band, not inside the Voice call |
| ChatGPT scheduled tasks | Clock-driven, one report says hourly minimum in a regular chat | Too slow for replies |
| Tool results the model asks for | Always works, but only when the model makes a call (a user turn, or a tool chain) | Voice, text, everything |

Consequence: nothing can make a live Voice call speak by itself. The best
mobile Voice behaviour is (1) make the next turn instantly informed, and (2) push
an alert outside the call. Work chats and dots can be truly proactive.

## What the protocol allows

- MCP 2025-11-25 and earlier: `resources/subscribe` per URI, `notifications/resources/updated` on the session stream or a standalone GET SSE stream.
- MCP 2026-07-28: stateless. `resources/subscribe`, session IDs and the standalone GET stream are removed. A client opens `subscriptions/listen` (a long POST whose SSE response carries notifications). Resumable streams via Last-Event-ID are not supported. Closing the stream ends the subscription.
- Either way a notification reaches the MCP client. Whether the host then runs a model turn is a host choice. ChatGPT's published mechanism for that is MCP Events, which is a different, webhook-based draft extension (working group status: charter and design sketch, no accepted SEP).
- ChatGPT MCP Events (developers.openai.com/plugins/build/mcp-events): server advertises `events` in `initialize` capabilities (or `server/discover` for 2026-07-28), implements `events/list`, `events/subscribe`, `events/unsubscribe` on the tool endpoint. Webhook only. No polling, streaming, `gap` or `terminated`. Standard Webhooks signing, callback verification challenge (error `-32015`), 256 KiB cap, `refreshBefore` expiry, deterministic idempotent subscription IDs, stable event IDs across retries, `cursor: null` when no replay.
- Event-triggered tasks run in "the same chat for every run" by default. A regular (non-Work) chat resumed from a GitHub event in one user's test, but OpenAI documents Work and dots only.

## Recommended architecture

One durable per-owner **reply log**, three consumers.

```text
Mac connector --sync batch--> Worker --apply--> Neon av_messages
Mac connector --runtime snapshot (status per session)--> WakeGate DO
                         |
          observe(): status=='done' AND newest assistant message_order > last logged
                         v
                 av_reply_events (append only, event_id unique)
        +----------------+------------------+
        v                v                  v
  webhook deliveries  cursor feed tool   phone push alert
  (MCP Events:        session_replies    (not built: needs
   Work chat, dots)   + new_replies on   a channel decision)
                      every tool result
```

Trigger: the same signal `completion_confirmed` already uses (runtime status
`done` correlated with a synced assistant message). Never fire while the turn
streams. One event per completed assistant turn.

### 1. Voice and mobile (works today, no host support needed)

- `send_session_message` and `start_session` return a `replies_cursor`.
- New read tool `session_replies({cursor?, session_ids?})` returns completed replies since the cursor, each exactly once, plus the next cursor.
- Every other BetterAgentView tool result carries a small `new_replies` count and the cursor, so the model learns about replies on any turn without being told to poll. Instructions: "if new_replies > 0, mention it briefly and offer to read it".
- A long-poll `wait_for_replies` tool was considered and not built: it is unmeasured in Voice.
- Out-of-band alert so the owner does not need to ask: on a new event for a watched session the Worker sends a phone push (ntfy, APNs or a Slack DM; one channel). Tapping opens ChatGPT, and the next call returns the reply. A dot can do the same if it can subscribe (below).

### 2. Work chats and dots (truly proactive)

Add the `events` capability and the three `events/*` methods to `/mcp`
(prototype: `bridge/private/reply-events.mjs`, `ReplyEvents.handle`). One event,
`session.reply`, filtered by `session_ids` (1 to 20 exact IDs). Subscribing
creates a baseline at the current newest reply, so history is never replayed.
The user flow is: "watch sessions A, B, C and tell me what each one says".

### 3. Subscription lifecycle and delivery

- Subscription ID = hash of (owner, callback URL, event, canonical arguments). Re-subscribe updates in place, key order and duplicates in `session_ids` do not matter.
- TTL 24 h, `refreshBefore` returned. No refresh means no delivery.
- Callback verified with a signed single-use challenge, cached 5 min per subscription.
- Delivery: at-least-once. Retries at 5 s, 30 s, 2 min, 10 min, 1 h with the same `eventId` and `webhook-id`. 410 cancels. Three dead events suspend the subscription. Retries run from a DO alarm so they survive Worker eviction.
- Dedup layers: log `event_id` is deterministic from (owner, session, assistant message id), so duplicate or overlapping runtime snapshots add nothing. `(subscription, event)` is unique in deliveries. Receivers dedupe on `webhook-id`.
- Cursor feed: monotonic per-owner sequence, HMAC-bound to the owner, an invalid or foreign cursor is an error and never silently resets.

### 4. Security

- A subscription is a credential: it lets the server push the owner's data to a URL after the OAuth access token has expired. Delete it (and its secret) when the OAuth grant or refresh family is revoked, and re-check the grant on each delivery. Owner-scoped everywhere.
- Callback URL: https only, no credentials or fragment, literal private/loopback/link-local/CGNAT/ULA addresses and local-looking names rejected, DNS answers rechecked, `redirect: 'error'`, 10 s timeout. Workers cannot pin a resolved IP, so also remember the callback host seen at first verification and alert on a change; do not hardcode OpenAI hostnames (not published in the docs I read).
- Signing secret stored encrypted, never logged, nulled on cancel.
- Reply text is untrusted agent output, and the event lands in a chat that holds write tools (send, start, hide). Default payload is metadata only (session ID, title, message ID, length). Excerpt (280 chars) is opt-in per subscription. The model reads the text through a read tool.
- Limits: 20 sessions per subscription, 10 active subscriptions per owner, 256 KiB cap (events are about 300 bytes), coalesce chatty sessions to one event per 10 s per session.

### 5. Data model (Neon)

```sql
CREATE TABLE av_reply_events (
  owner_id text NOT NULL, seq bigint GENERATED ALWAYS AS IDENTITY,
  event_id text NOT NULL, session_id text NOT NULL, message_id text NOT NULL,
  message_order bigint NOT NULL, chars integer NOT NULL, title text,
  excerpt text, at bigint NOT NULL,
  PRIMARY KEY (owner_id, event_id), UNIQUE (owner_id, seq));
CREATE TABLE av_event_subs (
  id text PRIMARY KEY, owner_id text NOT NULL, url text NOT NULL,
  secret_enc bytea, args jsonb NOT NULL, baseline jsonb NOT NULL,
  state text NOT NULL, failures int NOT NULL DEFAULT 0,
  verified_at bigint NOT NULL, expires_at bigint NOT NULL);
CREATE TABLE av_event_deliveries (
  sub_id text NOT NULL, event_id text NOT NULL, state text NOT NULL,
  attempts int NOT NULL DEFAULT 0, next_at bigint NOT NULL,
  PRIMARY KEY (sub_id, event_id));
```

Retention: events 7 days, deliveries 24 h after terminal state.

## Implementation (branch bav-reply-subscriptions, behind REPLY_EVENTS)

Off by default. With `REPLY_EVENTS` unset the Worker behaves exactly as before: no
new tool, no `events` capability, no extra queries.

| Piece | Where |
| --- | --- |
| Event logic: subscribe, verify, sign, retry, feed, announce | `bridge/private/reply-events.mjs` |
| Postgres store, AES-GCM sealed webhook secrets, grant check | `bridge/private/reply-store.mjs` |
| Tables `av_reply_events`, `av_event_subs`, `av_event_deliveries`, `av_reply_state` | `bridge/private/schema.sql` |
| Runtime watcher: which sessions to look at, pending window, live cadence, retry clock | `bridge/private/gate.mjs` (`/watch-add`, `/watch-resolve`, `/delivery-note`, `/delivery-due`, `/runtime-write`) |
| `events/*` methods, `events` capability, `session_replies` tool, `new_replies` piggyback, auto-watch on send | `bridge/private/mcp.mts` |
| Observe on runtime snapshots, start-ack watch, cron retries | `bridge/private/worker.mjs` |

How a reply is detected: the Mac already publishes a status per session. For a
watched session whose status is `done` with a new turn marker (`updated_at` and
last user message), the Worker looks up the newest synced assistant message. If it
is newer than the watch baseline and the last logged reply, it is appended to the
log (one row per assistant message ID). If the text has not synced yet the session
stays pending, and is offered again on each snapshot for 10 minutes. No Neon query
runs for sessions nobody watches.

Who is watched: sessions named in `events/subscribe` or `session_replies`, sessions
that just received `send_session_message`, and sessions created by `start_session`
once the Mac acknowledges them. Watches last 24 hours. A watch created by a send or
`session_replies` also keeps the Mac publishing at the active cadence (3 hours at
most, ended when the reply is logged), so a reply is seen within seconds, not at the
15 minute idle cadence.

Three ways the owner learns of it:
1. `new_replies` is added to the next tool result, once (up to 5 replies, with the total).
2. `session_replies({cursor?, session_ids?})` returns replies since a cursor, each once. Naming sessions watches them.
3. MCP Events webhook to a subscribed Work chat or dot.

Deliveries run right after the reply is logged, and retry at 5 s, 30 s, 2 min, 10 min
and 1 h from a one-minute cron. The gate stores the next retry time, so the cron
opens the database only when something is due. A subscription ends when its OAuth
grant (refresh family) is revoked, on 410, after three dead events, or after 24 hours
without a refresh.

## Enabling it (not done yet; needs an owner decision)

1. Apply the four tables in `private/schema.sql` to the production Neon database (additive, `IF NOT EXISTS`).
2. `wrangler secret put EVENTS_KEY --config wrangler.private.jsonc` (32+ random characters). Without it the feed, `new_replies` and the tool still work, but `events/subscribe` is not offered.
3. Set `REPLY_EVENTS=on` and deploy (`npm run deploy` also adds the cron trigger).
4. Live test in the dedicated ChatGPT test account: a typed or dictated message in a normal chat that sends to two sessions, then a later turn that shows `new_replies`; then a Work chat that subscribes and receives the webhook turn. Record whether the host offers `events/subscribe` for this server at all.

## Not verified

- No live ChatGPT host has subscribed to this server. The reports at openai/codex #49665 say some custom servers were never offered a subscribe action.
- Voice: only OpenAI Support's statement and one user report. A message the owner dictates or types into an ordinary chat is a normal turn, so the tool results above apply there.
- Whether a dot can subscribe to a custom plugin.
- The Rust connector's behaviour with a longer active window is read from `active_until` handling in `src/bridge/mod.rs`, not exercised.
- Phone push (ntfy, APNs or Slack) is not built: it needs a channel decision.

## Sources

- developers.openai.com/plugins/build/mcp-events (MCP Events guide)
- community.openai.com/t/can-mcp-completion-events-resume-an-existing-chatgpt-iphone-voice-conversation/1402957 (OpenAI Support answer, 2026-10-27)
- github.com/openai/codex issues 50079 (Work Voice silent after event) and 49665 (subscription not offered)
- community.openai.com/t/mcp-events-trusted-originating-chat-identity-on-event-triggered-tool-calls/1417811
- community.openai.com/t/can-a-dot-or-external-agent-resume-an-existing-regular-chatgpt-chat/1430474
- learn.chatgpt.com/docs/dots and dots/channels; macrumors.com 2026-12-18 (Dots availability)
- workos.com/blog/mcp-events-chatgpt-subscription-revocation (subscription as credential)
- MCP specification 2025-11-25 resources, 2026-07-28 Streamable HTTP transport
