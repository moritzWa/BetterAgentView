# Mobile bridge deployment

## Existing deployment

The repository move needs **no deployment or provisioning**. Keep these identities:

| Resource | Existing value |
| --- | --- |
| Worker name | `agentvoice-private` |
| Issuer | `https://agentvoice-private.moritzw.workers.dev` |
| ChatGPT MCP URL | `https://agentvoice-private.moritzw.workers.dev/mcp` |
| Google callback | `https://agentvoice-private.moritzw.workers.dev/auth/google/callback` |
| Durable Object | `GATE`, class `WakeGate`, migration `v1` |
| Neon organization | AgentVoice Free, `org-purple-unit-21830200` |
| Neon project | `frosty-pond-48075355` |
| Owner | `wallawitsch@gmail.com` |

The Google web client remains the one saved as **AgentVoice Google OAuth** in
1Password's Main vault. The runtime role credential remains **AgentVoice Neon
database**. Do not register a replacement client or reset the database for this
move. Existing OAuth grants and connector credentials remain valid.

Worker secrets are `DATABASE_URL`, `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`.
They stay in Cloudflare. Neither GitHub Actions nor a source checkout needs them
for local checks. Do not commit credentials, local Wrangler state or journals.

## Later Worker updates

### Reminder and snooze controls

MCP uses the native `~/.claude/scripts/wake-later.py` store, lock, hold files and
delivery runner. It does not install a second scheduler. The helper must already
be installed on the paired Mac. Scheduling currently supports exact
`opencode:host:ses_...` sessions in the paired native database only.

| Tool | Meaning |
| --- | --- |
| `snooze_session` | Save a wake instruction and defer default owner review until due. Running jobs continue. A new owner message clears the native defer. |
| `set_session_reminder` | Save a wake instruction without shelving the session. An existing snooze is preserved. |
| `list_session_reminders` | Read the latest paired native snapshot, including exact reminder IDs, due offsets, lifecycle and defer state. Stale, partial and unavailable are explicit. |
| `cancel_session_reminder` | Cancel one exact reminder on one exact session. Other reminders remain. |
| `unsnooze_session` | Clear session defers; retain reminders. Does not unhide or clear the independent Paused display preference. |
| `schedule_operation_status` | Check an earlier schedule command. Applied means locally saved, not that a wake has fired. |
| `hide_session` / `unhide_session` | Change the independent persistent hidden registry, not scheduling or execution. |

Creation takes exactly one of an offset-bearing RFC3339 `due_at` or positive
`duration_seconds`, plus the wake instruction in `text`. Durations are anchored
at the first cloud save. Pass `reminder_id` to either timed tool to edit an
existing pending reminder. Resolve date-specific timezones before sending an
absolute timestamp; timezone-less wall times are rejected.

A creation receipt reserves an exact `reminder_id`, even while queued. Use that
ID to cancel the queued creation without waiting for the Mac. The reserved ID
does not prove the Mac has created the reminder.

Mutations require the owner's explicit instruction and the existing
`messages:send` grant. Reuse the same operation ID and identical arguments on
retry. Native receipts are stored atomically in the existing reminder record,
so a lost ACK cannot duplicate or replay an old change over a newer one.
Queued is not applied; failed confirmation does not prove nothing changed.
Read the reminder snapshot before issuing a replacement after an uncertain
outcome. Pausing is a separate persistent native display preference with no wake time;
it does not stop provider execution and is never used to implement snooze, hide or a reminder. No history is deleted.

Deploy the additive Worker before installing the new connector. Only connectors
advertising `session_scheduling=1` lease schedule commands; older connectors
cannot interpret them as prompts. The native helper delivers due reminders via
its existing runner and can deliver late after sleep or connectivity loss.

Full reminder metadata uses byte-bounded pages, separate from core runtime
publication. Listing cursors bind to the captured content and filters; follow
`next_cursor` until null, including after an empty filtered page. The runtime
review overlay carries only shelf metadata for the captured owner sessions.
Reminder-list upload failures must not block fresh statuses or owner snapshots.

Use Node 24, Cloudflare access to the **existing account**, and this directory:

```console
npm ci
npm test
npm run build
npx wrangler whoami
npx wrangler deployments list --config wrangler.private.jsonc
```

Confirm the account owns the existing Worker before an intentional deployment:

```console
npm run deploy
```

This updates the same Worker, not a new service. Keep `name`, `ISSUER`, the
Durable Object binding/class and migration history unchanged. Do not delete or
recreate the Worker or replace its secrets. No push or PR automatically deploys.

Wire types, validation, MCP inputs, routes and limits share one [contract](contracts/README.md).
Edit its TypeScript source and run `npm run contracts:generate`. Tests and builds
reject generated drift and type errors before deployment.

`npm run deploy` now runs the installed-connector live gate after deployment.
Do not deploy directly with Wrangler: that bypasses the gate. A failed gate means
the rollout is not healthy, even if Cloudflare accepted the upload.

The gate requires the paired Mac, its running installed bridge, native OpenCode V2,
and the existing operator `neonctl` login. It creates one disposable session and a
bounded sleep process. Fresh MCP reads must show idle, working, idle, then removal.
It never calls a model or changes another session. Temporary read credentials are
removed on success and failure. Cleanup failure also fails the gate.

Run `npm run verify:live` to repeat it without deploying. Your Mac's
`~/.claude/scripts/install-latest.sh agentview` runs this same gate after replacing
the binary and restarting only the bridge. It reports installation success only
after the gate passes. A receipt in `~/.local/state/agentview/bridge/release-check.json`
records the running binary hash and cloud observation timestamps, not secrets.
The receipt proves that rollout, not perpetual health. Failed checks remove it.

After rollout, each authenticated connector poll checks runtime publication age
independently of heartbeats. A continuously online Mac alerts after two minutes
without a usable runtime snapshot while the phone is active, or 20 minutes while
idle (idle status publishing is every 15 minutes). Time spent idle does not count toward the
active deadline. Partial snapshots do not erase the last usable time. The incident
log records snapshot age, active-window age, poll gap, and snapshot availability.
Startup/wake gets a two-minute grace period;
offline gaps reset continuity. The cloud logs one incident and includes it in poll
responses. The installed Mac bridge shows a notification once per incident, with
durable deduplication across restarts, and logs recovery. No chat text, tokens or
session titles are included. A Mac that is asleep or wholly offline cannot show
this local notification; presence remains offline/unknown in that case.

This is an operator gate for the private bridge. Public GitHub release jobs do not
have the owner's Mac or account credentials; their synthetic tests are not a live
private-bridge pass.

## Investigating a detail lookup

For `list_visible_sessions` or `next_visible_session` failures, correlate
`bridge_mcp_read_received` and `bridge_mcp_read_outcome` by `request_id` in
Workers Logs. The same ID is returned as `X-Request-Id`, in structured read
errors, and in `/v1/timings`. Audit events contain no arguments or session text.
An arrival without an outcome identifies a request that reached the Worker;
an absent completed timing record alone does not establish non-arrival.
Review reads have a 12-second total server budget, including teardown, and at
most one transient retry with a fresh connection and authorization check.
Timeout/unavailable errors carry the failed action and retry guidance, never
an invented candidate or an exhausted queue. The initial body read is bounded
separately by size and time. See
[the incident evidence and limits](test/e2e/REVIEW-READ-RESILIENCE.md).

Recognized inventory/detail reads carry a Worker-generated `X-BAV-Request-ID`
header (identical to `X-Request-Id`) and `_meta.bav_request_id` on MCP tool results.
Match that ID between the client's raw MCP response, Cloudflare
`bridge_mcp_read_received/outcome` events and deferred `bridge_mcp_read_fingerprint`
events for budgeted reads,
and the authenticated `/v1/timings` log (14-day retention). Caller-supplied IDs
and arbitrary headers are never used as the trace identifier.

The trace records lookup mode, source-scoped fingerprints of requested/resolved
native session IDs, snapshot age/state, and failure stage: authentication,
database connection, dispatch/input validation, handler, output validation,
grant recheck, serialization, or response encoding. A name query is not logged
or fingerprinted. Raw session IDs, titles, directories, message text, tokens,
SQL and exception messages/stacks are not logged. Fingerprints can be compared
against a known raw ID by `ReadTrace.target(id)` after `bind(principal, {})`
using that paired source, without writing anything to production.

`wire_bytes/wire_sha256` describe the exact generated JSON-RPC envelope;
`text_bytes/text_sha256` describe its text content. Hashing runs in `waitUntil`,
not before returning the response. `result_state` distinguishes HTTP 200 with a
tool/JSON-RPC error from success. This proves what the Worker built, **not that
ChatGPT received or understood it**. No client acknowledgment is invented.
With a client's raw response, matching wire hashes establish the content reached
that client. `VERIFY_TRACE=1 SESSION_ID=<listed ID> node
test/e2e/session-detail.mjs` verifies headers, MCP metadata, exact wire/text
fingerprints, and retained logs against real reads.

`dropped_calls` reports log eviction in the returned hour buckets. Busy buckets
are byte-bounded below Durable Object's value limit; persistence failures emit
`bridge_mcp_trace_persist_failed` rather than disappearing silently. Metadata
logging failures must not turn a successful read into a tool failure.

For a reported detail-lookup failure, first compare the client's exact tool and
arguments with `/v1/timings`. HTTP 200 alone is not success: inspect `error`,
`lookup_state`, `history_state`, and `message_count`. A successful brief reports
`lookup_state=found`; `history_state=unavailable` is not a missing session.
Diagnostics retain states and counts, not titles, IDs, arguments or conversation
text. If the historical client payload is unavailable, do not infer a backend
failure from the spoken response. Run the read-only live check with
`SESSION_ID=<exact listed ID> node test/e2e/session-detail.mjs`.

## Investigating a missing MCP write

In Cloudflare Workers Logs for `agentvoice-private`, filter to the reported time and
the events `bridge_mcp_write_received` and `bridge_mcp_write_outcome`. Pair them by
the Worker-generated `request_id`. These events cover recognized write-tool calls:
arrival is recorded after identifying the tool in the JSON-RPC envelope, before
authorization or argument validation. The outcome has a bounded reason code
and, when available, the HTTP status. `saved` means a durable save, not delivery
or execution. HTTP 200 alone does not imply success.

The audit goes to short-retention Workers Logs, not the MCP response or the
authenticated timing endpoint. Invocation logs are disabled. The audit does not
include tool arguments, prompts, client IDs, URLs, headers or credentials. A
missing arrival cannot prove a ChatGPT safety decision: a request might never
have reached the Worker, might not have been recognizable, or its log might no
longer be available. Give OpenAI Support the client conversation and timestamp
if the client reports a block and no arrival can be correlated.

## MCP client smoke test

Use [the OpenCode MCP smoke skill](../.agents/skills/bav-mcp-smoke/SKILL.md)
after deployment. The deployed contract probe is in
`test/e2e/tool-contracts.mjs`. It tests the Worker with synthetic data, not
native delivery. The installed bridge gate checks the production bridge
separately.

## Optional ChatGPT client check

Use this only for a ChatGPT-specific investigation. OpenCode and direct MCP
checks do not verify the approval UI or what ChatGPT Voice says.

Use the dedicated BetterAgentView test ChatGPT account, not the owner's main
account. Keep the test pairing separate from the production owner and data.
The production gate still checks the production pairing. If an isolated ChatGPT
test connector for the same build is unavailable, report that blocker instead
of using the owner's account.

1. Create a disposable native OpenCode session in an empty test directory and
   wait for it to appear in the dashboard and history mirror. Open a fresh,
   authenticated ChatGPT web or desktop chat with the deployed BetterAgentView app.
   Refresh the app's tools if ChatGPT is using an old schema, then start another
   fresh chat.
2. Ask ChatGPT to call `list_visible_sessions` for that directory and send a
   unique, harmless instruction to the test session. Check that it passed the
   exact row `id` to `send_session_message` without stripping the prefix. Send and start should not ask for per-action
   approval after the owner gives the instruction. Both still require the write grant.
3. Record the operation and message IDs, verify native admission, then check the
   target OpenCode history for exactly one user message with that ID and text.
   ChatGPT should report the action-specific acknowledgment once. The enqueue receipt is not
   proof of delivery. If checking completion, require a new reply tied to that input.
4. Repeat with a different marker in voice if the client offers BetterAgentView in
   voice mode. Check both what Voice says and what reached OpenCode. Send and
   start should not show an approval screen. A successful write must not sound
   like a failure or invite a retry. The acknowledgment must not imply native execution. When changing write error handling, also
   test a safe rejection such as a start request in a disallowed directory. Check
   that Voice names the actual action and reason. If blocked, record the client,
   what was tried, and what prevented verification. Record the deployed Worker
   version and the text and voice results separately. Remove only your fixture.

For a hide-specific check, review two completed disposable sessions in Voice.
Say "close it, next one" while the first is the clear target. Verify ChatGPT calls
`hide_session` without a `confirmed` argument and continues to the second. Check
for `applied` and verify the first disappears from the dashboard while its
provider history remains. "Next one" alone must not hide a session. If ChatGPT
shows its own approval card, record it separately. Do not change ChatGPT app or
workspace permissions to make the test pass.

## Provisioning is not migration

`private/provision.mjs` is an operator tool for initial setup or explicit schema
maintenance. It applies both SQL schemas, creates or reuses `agentvoice_runtime`,
grants runtime access and writes the three Worker secrets. It requires `neonctl`,
`op`, Cloudflare authentication and the dedicated Google OAuth item. Its macOS
credential path uses the `op-service-account` Keychain item and Homebrew `op`.
Read the script before running it. Do not run it to relocate this repository.

For a separate installation, create a dedicated Neon project and Google web
client, configure the intended owner in `private/auth.mjs`, and change the Worker
name and issuer to your own URL. Register that URL's Google callback. The current
provisioner uses the named 1Password items above, so adapt those names rather than
overwriting an existing installation's secrets. Run from `bridge`:

```console
NEON_PROJECT_ID=<dedicated-project> node private/provision.mjs
npm run deploy
```

The service is single-owner, not a public signup product. Do not point a new
installation at the existing owner's database.

## Operator verification

`start_session` accepts absolute paths, `~/` paths, home-relative paths such
as `code/understand` or `Code/understand`, and whole known project names.
Home-relative paths are anchored to the paired Mac's home, never its working
directory. They are not arbitrary suffix searches. The paired Mac resolves
names against its own unarchived project
inventory: exact spelling first, then case-insensitive matches, then whole
basename aliases with spaces, hyphens and underscores removed. No fuzzy or
prefix matches. Multiple distinct allowed targets fail with
`ambiguous_directory`; choose an explicit path. Display-only grouping aliases
are not launch aliases. Existing explicit unlisted paths still work.

`list_frequent_directories` returns bounded metadata from all unarchived
paired-native sessions, including hidden, paused and scheduled projects:
canonical paths, basename display names, spoken and home-relative aliases,
session frequency and recency (not launch counts). Use `query` for a project
such as Understand. It reads two Durable Object metadata keys, not session
buckets, history joins or previews. The Mac canonicalizes and security-checks
each distinct directory before publication; launch rechecks existence and policy.
Catalogs are capped at 1,000 projects and 80 KB, with `partial` marking truncation.
Legacy connectors explicitly return partial visible-snapshot results, with
historical lookup recovery guidance. A missing discovery row is not a launch
denial. On a bad or ambiguous start, look up the project before asking the owner
for a path. Transport retries preserve arguments and operation IDs; a corrected
directory needs a new operation ID. Only the paired Mac
expands its home and applies canonical-home, symlink, credential-directory
and existence checks.

See [DIRECTORY-START.md](test/e2e/DIRECTORY-START.md) for the native regression.
Deploy the Worker before installing a connector that publishes the optional
project catalog. Older Workers intentionally reject unknown snapshot fields.
An old connector on the new Worker remains supported and clears a prior catalog
instead of presenting stale comprehensive results after rollback.

### Start retries and conflicts

Use a fresh unique operation ID for each distinct new session request. Do not
deduplicate different requests by project, date or task text. Retry a timed-out
start with its exact ID, text and directory spelling. Native aliases such as
`code/understand` and `~/Code/understand` can resolve to the same directory, but
they are different cloud request payloads.

`operation_id_conflict` rejects the changed payload, not the original start.
Its `existing_start` receipt reports the original request's saved status and
session ID without its task text. Inspect that receipt or `start_status` before
doing anything else. Do not replace the operation ID automatically: the original
session may already be running. Directory corrections need a new ID only after
the earlier request was rejected or failed without creating a session.

The `test/e2e` scripts retain their original prepared-VM paths and deployment
targets. `cloud-vm.mjs` also loads Playwright from the operator's Understand
checkout. Inspect and adapt these paths before reuse. `tool-contracts.mjs` writes
disposable synthetic fixtures to the deployed Neon database and removes them on
exit. It is not read-only. None of these scripts runs in CI.

Existing verification and limitations are in [VERIFIED.md](test/e2e/VERIFIED.md).
Maintenance remains tracked in
[voizecode issue #18 (credential renewal, retention and oversized future messages)](https://github.com/moritzWa/voizecode/issues/18).
Its earlier iPhone rollout-gate wording predates the confirmed rollout.
