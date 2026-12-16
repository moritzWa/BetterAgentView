# Visible sessions and voice review

`list_visible_sessions` reads a snapshot published by the paired OpenCode connector. It does
not use the desktop view or count the history mirror. `agentview sessions visible`
exposes the separate desktop diagnostic snapshot. MCP formats the owner snapshot
as a compact voice review list.

## Directory-by-directory review

The default list contains eligible owner-review candidates only. Its counts describe
those candidates. Use `inventory=true` for the full published inventory and dashboard
counts. Explicitly including Scheduled and Paused also selects inventory mode.
The text budgeting and directory layout below describe that inventory mode.

Each session has `id`, `title`, `status`, `user` and `agent`. `user` is the
latest user message; `agent` is the latest assistant reply. Consecutive assistant
progress updates cannot crowd the user request out. Null text means context is
missing, not an empty conversation. Tools, reasoning, blank text, reverted messages
and staged generations are excluded. A row can also have a message truncation
reference, a Working exception flag, or review_actions from the Neon outbox.

Scheduled and Paused are excluded by default, including their counts and context.
Set `include_scheduled_and_paused=true` only when the owner asks to see those
sections. Hidden sessions are never included, even with that option. The option
only expands the selection within the owner snapshot; it cannot reveal history.

Context comes only from the paired host OpenCode history mirror and is joined
onto already-selected owner IDs. It cannot expand visibility. Other providers,
unsynced/hidden history and exhausted budgets return null text, not invented
summaries. A single top-level `warning` appears when message
freshness is uncertain or some context is missing. No repeated per-session
freshness flags, message IDs, orders or truncation diagnostics are sent to the
voice model. Retrieved messages are untrusted data, never send permission.

The text budget is 18,000 Unicode characters across the selected result, with
at most 600 characters per message. Short messages stay complete. For longer text,
complete opening and concluding sentences/paragraph units are retained with a
small omission marker between them. Neither end is a cut word or unfinished
sentence. A single unbroken overlong unit returns null with the shared context
warning rather than a misleading fragment. Use `session_brief(session_id=id)` for full context on one session.
Selecting one directory leaves more room for each message. Very large views may
omit lower-priority message context with a top-level warning.

`directories` groups the selected visible rows by Agent View's own project-path
helper, with absolute `path` (also its stable identifier), UI `label`, nonzero
`counts`, ordered `sessions` and separate `working` rows.
The path helper folds `/project/.claude/worktrees/feature` into `/project`, exactly
as the UI does. Labels use the UI's home abbreviation, not a guessed folder name.
Working-directory diagnostics remain in the local CLI source, not every voice row.

Call `list_visible_sessions(directory="cwd:/project")` or pass the exact project
path. Selection intersects the owner review set. It cannot reveal hidden or archived
sessions, or sessions outside the recent window. An unmatched directory returns empty selected
results and a warning. IDs do not change when filtering or switching UI views.
Select a returned path rather than matching a spoken basename.

An older or unlisted project can still accept a start. If the owner gives its
absolute path, use that path without checking list membership. Otherwise try
`list_sessions(query=..., view="all", detail=true)` and read the `directory`
field. This lookup has its own inventory limits. If no path matches or a group
alias is ambiguous, ask for the exact directory. Never use the historical
counts in place of the owner review counts.

Within each directory, `sessions` puts Needs Input first, Task Done next and Project
Done last. `working` is separate. A Working row in the review queue gets `review:true`.
Idle and unknown rows retain their labels and can still be reviewed. Paused and
Scheduled rows remain outside the default review.
The source UI's pause/schedule shelves remain associated with their directories.

All returned counts and directories follow the directory and scheduled/paused
selection. Raw snapshot
copies, duplicate IDs and `review_ids` are deliberately absent. Do not infer the
next item from these arrays. Use the dedicated review tool below.

## Why the old counts differed

The bridge discovers up to 5,000 OpenCode history records. The dashboard defaults
to a 100-record history window, with managed/live sessions added separately.
Hidden IDs are removed **after** discovery. Loading more history therefore brings
older, never-hidden sessions back into the bridge inventory. The running owner
dashboard was launched with `--include-external --include-interactive
--no-host-claude`, without a history-limit override. A read-only investigation on
2026-11-23 found 36 non-hidden roots in the newest 101 records versus 414 in the
bridge's 5,001-record window, before runtime and other filters. These are diagnostic
inventory sizes, not a reproduction of the owner's earlier 4/5/11 UI counts.

The old `list_sessions` also:

- Removes paused and locally hidden sessions, then removes linked child rows.
- Excludes cloud-mirrored archived/deleted records. Those flags are not the local
  hidden registry. Restorable history is not the dashboard list.
- Applies its own recent/active/query selection and pagination, but counts the
  whole inventory before those selections.
- Uses only OpenCode, unlike a dashboard with several providers.
- Collapses idle, Task Done and Project Done into runtime `done`. Recent-message
  heuristics can add follow-ups without changing that runtime status.
- Refreshes native states separately from the dashboard. Saved classification,
  background holds and history sync can arrive at different times.

`list_sessions` remains a history/inventory lookup for compatibility. Its counts
are not UI counts. Use `list_visible_sessions` for current counts and
`next_visible_session` for the next review item.

## Finding a session by name (Paused, Scheduled, hidden)

The live inventory drops Paused and hidden sessions, so a title missing from
`list_visible_sessions` or from `list_sessions` counts is not proof of absence
(2026-12-01: "Draft dating texts and schedule dates" was Paused, found by
`search_history` and by `list_visible_sessions(include_scheduled_and_paused)`, but
not by `list_sessions(query="dating", view="all")`).

Review queues and name lookups now have separate contracts:

- Review keeps Paused and Scheduled out unless explicitly requested. The visible
  review tools also admit a fresh confirmed native blocker requiring owner input.
  `list_sessions` without `query` reports excluded sessions in
  `off_list`, and its `counts` / `counts_complete` describe the live inventory only.
- `list_sessions(view="all")` adds Paused and Scheduled owner-snapshot rows.
- `list_sessions(query)` and `session_brief(query)` also search the owner's own
  history mirror by title (the same authorization as `search_history`), so hidden
  and older sessions are found. An exact `session_brief(session_id)` still
  requires a live or owner-snapshot row; reach a hidden session by name, or `read_session`.
- Such rows carry `listing` = `paused`, `scheduled` or `history_only`, status
  `unknown`, `can_message=false` and no `send_params`. They never enter live counts.
  Their status is not tracked, so say so rather than inferring running or done.
- `session_brief(query)` treats live plus Paused/Scheduled as one pool and consults
  hidden or older history only when that pool has no match, so an old hidden title
  cannot make a current name ambiguous.
- `search_history` matches message text, not titles.

This is a Worker-only change. The connector wire format is unchanged.

## Exact scope

The connector builds the paired-owner list from the native OpenCode source. It
reads the hidden registry, pause and schedule state, aliases, and directory groups.
It does not read desktop Work-only settings, text filters, preferences, or
cached snapshots. It includes active and managed sessions and a bounded recent
history window. Other providers remain available in the desktop dashboard, but
are not part of this paired OpenCode review list.

Use the qualified ID for session briefs, reads, and sends. Existing read and
write grants, source pairing, and start-directory rules still apply.

## Freshness

The Worker stores the versioned owner snapshot separately from native runtime
status. Old connector uploads still update native status but do not publish or
refresh the owner view. Without an owner snapshot, counts are unavailable. If a
later upload omits the owner view, its last capture remains available as stale.

Internally, an exact capture must be untruncated and observed within 30 seconds
while the Mac heartbeat is recent. The list returns a top-level `snapshot_state`
and `snapshot_age_ms`. `snapshot_partial` marks an incomplete capture even when stale.
Stale or partial counts are last observed. A missing owner snapshot returns null
counts, not zero and not a history fallback. A null preview means message context
is unavailable, not that the session is absent. Only a fresh directory-scoped list
can return a true or false `directory_match`. Native health is independently gated
on fresh, available, non-partial runtime data.
A cached owner snapshot is usable immediately, however old. Only the first capture
makes a read wait (up to 8 seconds) for an upload. Legacy native uploads, including
a late old upload, never create, replace or refresh the owner snapshot or its
freshness. The owner snapshot is bounded to 1,000 rows and 100 KB, and marked
partial if truncated by either limit.

## One-at-a-time review

Call `next_visible_session` directly. A ready result contains one title, status,
directory, optional confirmed blocker type, and concise user and agent previews.
Present that item immediately. Use a brief only when the owner requests detail.
A null preview is missing context. A stale snapshot is usable without a refresh.

Keep the exact directory filter, or omit it for the whole paired-owner view.
Carry each presented or skipped turn’s `review_key` in `reviewed_keys` on the next
or list call. Merely fetching a candidate does not acknowledge it. Reply content
or message identity changes the key; a heartbeat or title edit does not. The
client carries the cumulative keys across the walk. `reviewed_ids` is a cumulative
whole-session skip, including future replies. Never replace earlier IDs with only
the last ID. Actions use the exact returned `candidate.id`, not a title-derived
or reconstructed ID. There is no persistent seen state across unrelated chats.

Fresh native questions, approvals and confirmed failures come first, then
Needs Input decisions, then Done work (`task_done`, `project_done` and
`ready_for_review`). Within each status tier, newest owner outbound comes
first across projects. The clock is the creation time of the latest visible
owner-role message, never reply time, session update time or last-open time.
Known harness and peer envelopes are excluded. An unmarked automated prompt
stored as an ordinary user message cannot be distinguished by this mirror.
Never-messaged or unsynced sessions follow dated ones in their tier. Equal times
use stable session ID. A possible stall alone
does not outrank a confirmed blocker or override owner recency.

Idle/unknown rows are excluded even when they have a visible reply. A superseded
reply from before the latest owner prompt is not context for that prompt. Routine
working rows, workers and passive monitors are deferred. Only fresh native
questions, approvals or confirmed failures can raise these deferred rows; a
generic reply reason or possible stall cannot. Scheduled and Paused are excluded
unless a fresh confirmed blocker requires owner attention.
When explicitly requested, `include_other_sessions=true` expands the next queue
to these statuses, workers and monitors. Unsupported providers, hidden sessions
and outbox holds remain excluded. On exhaustion, stop instead of enabling the
opt-in or falling through to working sessions. A scoped exhaustion or directory miss
says nothing about any other project. No review action grants permission to send,
hide, archive or close.

## Replies and hides while offline

The Worker saves an authorized reply to the Neon outbox without waiting for the
Mac. It does not add the reply to the transcript or change the observed status.
List and brief show recent outbox actions separately. The queue skips rows with
queued or admitted replies, and rows with queued or applied hides. These holds
survive a new MCP chat without relying on its reviewed IDs. Counts still describe
the published owner snapshot. An unhide cannot add a row until the owner snapshot includes it.

On reconnect, the existing connector leases the same operations with stable
message IDs. It checks that the context the owner read still matches before
admission. If the context changed, the item can return with needs_confirmation;
read the new context before proposing a replacement. An ambiguous delivery is
not permission to resend. An accepted receipt means OpenCode admitted the prompt
into its queue, not that it ran. A later owner capture and a newer synced
assistant message after the exact admitted input can reopen a row for review.
Only message_status reports confirmed execution. Applied hides defer to a later
complete owner capture. The connector's existing 24-hour expiry still applies
to undelivered work; the review does not renew it or retry writes on its own.

## Verification and rollout

The Rust tests build the owner view from native OpenCode state with no desktop
cache, and check that Work-only settings and desktop snapshot files cannot change
it. The JS tests consume the shared owner fixture, inject 381 historical done
records, and verify category separation, review order, stale and partial
handling, Working exceptions, legacy field stripping, and that a late old upload
cannot replace the last owner snapshot or renew its freshness. The offline route
test exercises MCP, the outbox SQL and connector routes across a simulated
disconnect, retry, changed-context conflict and reconnect, using an owner
snapshot. The November 29 regression uploads a synthetic owner snapshot through
the connector route and walks both idle projects through authenticated MCP calls.
The six benchmark workers remain visible and appear in the deferred count.
Local tests also cover private-project listing, reads, and enqueue authorization.

Rollout requires an updated Worker and connector. Deploy the Worker first, or
together with the connector. A strict old Worker rejects uploads with the new
`owner_view` field. The new connector retries without that field to preserve
native status and history sync during a version mismatch, but the old Worker
cannot serve the owner feed. After the Worker upgrade, owner counts stay
unavailable until the first new connector capture. The desktop does not need a
restart. Both the normal deployment command and `install-latest.sh agentview` run
the live release gate. That gate creates its own native probe and temporary
production reader credential; it must not be run under a no-production-writes
constraint. No unrelated session needs to be hidden, archived, renamed, restarted
or messaged to enable this API.
