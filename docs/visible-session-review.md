# Visible sessions and voice review

`list_visible_sessions` reads a snapshot published by the running dashboard. It does
not rediscover sessions or count the history database. `agentview sessions visible`
exposes the raw diagnostic snapshot. The MCP formats that source as a compact voice
review list, not a copy of the debugger.

## Directory-by-directory review

Each session has `id`, `title`, `status`, `user` and `agent`. `user` is the
latest user message; `agent` is the latest assistant reply. Consecutive assistant
progress updates cannot crowd the user request out. Null text means context is
missing, not an empty conversation. Tools, reasoning, blank text, reverted messages
and staged generations are excluded. A row can also have a message truncation
reference, a Working exception flag, or review_actions from the Neon outbox.

Scheduled and Paused are excluded by default, including their counts and context.
Set `include_scheduled_and_paused=true` only when the owner asks to see those
sections. Hidden sessions are never included, even with that option. The option
only expands the selection within the published UI set; it cannot reveal history.

Context comes only from the paired host OpenCode history mirror and is joined
onto already-selected UI IDs. It cannot expand visibility. Other providers,
unsynced/hidden history and exhausted budgets return null text, not invented
summaries. A single top-level `warning` appears when UI freshness or message
freshness is uncertain, or some context is missing. No repeated per-session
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
path. Selection intersects the current UI set; it never discovers hidden, archived,
filtered-out or historical sessions. An unmatched directory returns empty selected
results and a warning. IDs do not change when filtering or switching UI views.
Select a returned path rather than matching a spoken basename.

Within each directory, `sessions` puts Needs Input first, Task Done next and Project
Done last. `working` is separate. A Working row in the review queue gets `review:true`.
Idle and unknown rows retain their labels and can still be reviewed. Paused and
Scheduled rows remain outside the default review.
The source UI's pause/schedule shelves remain associated with their directories.

All returned counts and directories follow the directory and scheduled/paused
selection. Raw dashboard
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

- Review (`list_visible_sessions`, `next_visible_session`, `list_sessions` without
  `query`) keeps Paused and Scheduled out. `list_sessions` reports how many in
  `off_list`, and its `counts` / `counts_complete` describe the live inventory only.
- `list_sessions(view="all")` adds Paused and Scheduled dashboard rows.
- `list_sessions(query)` and `session_brief(query)` also search the owner's own
  history mirror by title (the same authorization as `search_history`), so hidden
  and older sessions are found. An exact `session_brief(session_id)` still
  requires a live or dashboard row; reach a hidden session by name, or `read_session`.
- Such rows carry `listing` = `paused`, `scheduled` or `history_only`, status
  `unknown`, `can_message=false` and no `send_params`. They never enter live counts.
  Their status is not tracked, so say so rather than inferring running or done.
- `session_brief(query)` treats live plus Paused/Scheduled as one pool and consults
  hidden or older history only when that pool has no match, so an old hidden title
  cannot make a current name ambiguous.
- `search_history` matches message text, not titles.

This is a Worker-only change. The connector wire format is unchanged.

## Exact scope

The publisher walks `App::groups()`, the same groups the renderer uses. This
preserves the dashboard's discovery options, provider coverage, hidden registry,
scope/text filters, saved classification, aliases, child layout, pause and schedule
overlays. It does not modify sessions or UI state.

- The source uses full filtered group membership, including children,
  collapsed rows and rows behind Show More. Review `counts` follows that membership
  minus Scheduled/Paused by default (opt in to include those shelves), and
  the status group totals. In directory view, category counts span the folders.
- The local diagnostic source retains `listed`, full UI groups and page counts.
  Terminal viewport clipping and temporary popups do not redefine the workstream
  set. These diagnostic fields are not duplicated in the voice response.
- The local `terminal_title` copies the actual terminal tab title. That existing
  title counts the discovery snapshot before text/scope filters and combines
  Ready for Review with Needs Input. It can differ from filtered group counts;
  neither is interchangeable with the bridge history inventory.
- `id` is the stable, provider/runtime-qualified UI identity. Track reviewed IDs,
  never array positions, titles or spoken aliases. `session_brief` accepts the
  qualified ID and returns native send parameters. Only paired OpenCode rows support this bridge's history/send
  tools; other providers are counted but must not be sent to OpenCode tools.
- Categories are `needs_input`, `working`, `task_done`, `project_done`, plus
  `idle`, `ready_for_review`, `scheduled`, `paused`, `unknown`. Unknown and idle
  states are never silently relabeled as Task Done. Task Done means the latest
  task finished, not the project. Project Done means the workstream is wrapped up;
  it still does not authorize closing it.

## Freshness and multiple dashboards

Each real dashboard publishes a private, atomic file every two seconds while its
event loop runs. Fixtures never publish. The connector reads the most recently
refreshed dashboard file, identifies it with `dashboard_id`, and ignores files
older than 15 seconds. Multiple dashboards are **not** merged. The local diagnostic
source retains the dashboard ID. A parked, blocked or closed
dashboard can expire. This is not proof that its sessions are done.

Internally, an exact capture must be untruncated and observed within 30 seconds
while the Mac heartbeat is recent. The list returns a top-level `snapshot_state`
and `snapshot_age_ms`. `snapshot_partial` marks an incomplete capture even when stale.
Stale or partial counts are last observed. A missing
snapshot returns null counts, not zero and not a history fallback. A null
preview means message context is unavailable, not that the session is absent.
Only a fresh directory-scoped list can return a true or false `directory_match`.
Native health is independently gated on fresh, available, non-partial runtime data.
The local snapshot is bounded to 1,000 rows/groups and 100 KB; oversized snapshots
expire rather than silently claiming exactness.

## One-at-a-time review

1. Use `list_visible_sessions` for directory paths and counts. Report any limitation.
2. Call `next_visible_session` again on every “next.” Omit `directory` for a
   whole-dashboard review. Pass an exact directory path only if the owner wants
   that project. Keep the scope and accumulate exact `reviewed_ids` across calls,
   including rows the owner asked to skip. Do not mark a row reviewed just because
   the tool selected it. The client carries these IDs so a retry, new snapshot,
   or Worker restart cannot advance the review by itself. There is no saved walk
   to resume across voice chats unless the client retains the IDs.
3. The queue handles Needs Input first, then Task Done and Project Done, then
   Ready for Review, Working exceptions, and idle or unknown projects. Within a
   tier, it groups by the dashboard’s project path. Idle does not mean waiting
   or finished. A visible idle project can be next even with no native status.
4. The queue defers linked children, standalone runs titled exactly `bench`
   in a benchmark folder ending in `-bench` (or named `bench`), and sessions
   explicitly titled as passive monitors or watchers. These are narrow title
   hints, not proof of worker role or project state. A fresh native question,
   approval, failure, or possible stall raises these rows. A generic reply flag
   alone does not. Routine Working and unsupported providers are also counted
   separately. Deferral does not change the dashboard list, and the owner can
   still ask for an individual paired session by name.
5. Only `ready` supplies a candidate. Use its exact ID for `session_brief` and
   its exact dashboard title when speaking. If the brief fails, say details are
   unavailable for that candidate. Do not infer it disappeared or pick another.
   A stale or partial snapshot can identify an included row. The brief uses its
   synced history even if the top-level runtime inventory omits it. If history
   has not synced, the brief returns the last-observed identity without a
   transcript or safe reply context.
6. Keep reviewing when the snapshot is stale or partial. Say how old it is and
   do not describe its counts, status or scope as live. If no usable snapshot
   exists, or the tool errors, retry once and then pause. Never substitute
   historical inventory. On exhaustion, report scope and nonzero deferred or
   held counts. For stale or partial results, say there are no more known items
   in that snapshot. Only a fresh result can confirm a directory is absent. A
   scoped result says nothing about another project.
7. Review one item and stop. Ask its actual decision, if any. Do not ask whether
   to close after each item. No completion or deferral grants permission to hide,
   archive, close or send.

## Replies and hides while offline

The Worker saves an authorized reply to the Neon outbox without waiting for the
Mac. It does not add the reply to the transcript or change the observed status.
List and brief show recent outbox actions separately. The queue skips rows with
queued or admitted replies, and rows with queued or applied hides. These holds
survive a new MCP chat without relying on its reviewed IDs. Counts still describe
the published dashboard. An unhide cannot add a row until the dashboard finds it.

On reconnect, the existing connector leases the same operations with stable
message IDs. It checks that the context the owner read still matches before
admission. If the context changed, the item can return with needs_confirmation;
read the new context before proposing a replacement. An ambiguous delivery is
not permission to resend. An accepted receipt means OpenCode admitted the prompt
into its queue, not that it ran. A later dashboard capture and a newer synced
assistant message after the exact admitted input can reopen a row for review.
Only message_status reports confirmed execution. Applied hides defer to a later
complete dashboard capture. The connector's existing 24-hour expiry still applies
to undelivered work; the review does not renew it or retry writes on its own.

## Verification and rollout

The Rust UI test renders a real `App` with Ratatui's headless TestBackend and
compares its published data with the shared MCP fixture. It also checks filtering
and collapse behavior against rendered text. The JS tests consume that same
fixture, inject 381 historical done records, and verify unchanged UI counts,
category separation, review order, stale/partial handling and Working exceptions.
The offline route test exercises MCP, the outbox SQL and connector routes across
a simulated disconnect, retry, changed-context conflict and reconnect.
The November 29 regression also uploads a synthetic dashboard through the
connector route and walks both idle projects through authenticated MCP calls.
The six benchmark workers remain visible and appear in the deferred count.

Once dashboard snapshots are already working, this review policy needs only a
Worker deployment and a refresh of the BetterAgentView tool list in ChatGPT.
It does not change the connector or dashboard snapshot format. Initial rollout
of dashboard snapshots needs an updated connector and a restarted dashboard.
An old dashboard deliberately returns unavailable instead of an approximate set.
Older strict Workers reject the optional dashboard field; the updated connector
retries that validation rejection without it, preserving existing status sync.
The new visible tool still requires an updated Worker. Both the normal deployment
command and `install-latest.sh agentview` run the live release gate. That gate
creates its own native probe and temporary production reader credential; it must
not be run under a no-production-writes constraint. No unrelated session needs to
be hidden, archived, renamed, restarted or messaged to enable this API.
