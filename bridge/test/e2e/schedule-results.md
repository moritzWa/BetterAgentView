# Scheduling isolated acceptance, December 17, 2026

## Local result

PASS in owned headless Linux arm64 Space `local:schedule-e2e-741b`.
Candidate checkpoint: `08cee989c3dfa901899809d8e82f513a7d3141c2` plus
the uncommitted scheduling safety corrections present at staging.
Baseline: `55292c19322ee030f9bed5535f9a81358e1afb57` (PR 137).

The candidate was generated inside Linux, then built with
`CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked --bin bav`.
All builds/tests ran through the host heavy-job queue. Only the Linux copy
of the macOS Keychain credential lookup was replaced with a token-file read
asserting the loopback endpoint. No production code was edited by this harness.

Native acceptance used actual HTTPS Worker routing, PostgreSQL transactions,
the real native connector, native OpenCode 2.4.1 and the owner's unchanged
wake-later.py/opencode-message.py copied into a fresh isolated HOME.
The deterministic local model and process-local Durable Object storage were
fixtures. No production-owner credential, host GUI or shared server was used.

Verified:

- Exact prefixed session IDs and operation IDs; raw IDs and timezone-less
  timestamps rejected.
- Visible reminder create, offset-bearing update, cancellation and history.
- Every accepted operation retried: same receipt, no second connector lease.
- Schedule edits did not add/delete native transcript entries.
- A real slow native model/tool turn finished while its session was snoozed.
- Real 160x38 PTY row disappeared from the main list during snooze and returned
  after keep; the separate control row stayed visible.
- Default MCP review excluded the snoozed target before and after the slow turn.
- Keep cleared defer while preserving the pending reminder.
- Actual wall-clock due reminder delivered its unique marker into the separate
  native receiver exactly once across two executions of the real backend.
- Delivered status and cleared holds were published; PTY row returned.
- Actual native paged reminder transport returned all 1,108 history rows,
  including the final injected pagination canary, without duplicates.
  The 1,105 extra cancelled records were explicitly synthetic volume fixtures.

The local harness forces a new runtime capture by removing only its own
`runtime-checked.json` cadence stamp. This is correctness coverage, not a
measurement of production synchronization cadence.

## Matched performance

Frozen input SHA-256:
`1e4ef6681dd173eea911d8732d9054d12b53e58f27bb435ed00b53532533039c`.
There are 38 captured rows (including two reconstructed stale-label examples)
and 76 real latest user/assistant texts. No production data was mutated.

Same harness, same PGlite DB, Node 24.21, HTTP MCP serialization, 16 warmups,
alternating version order, 1,000 measured samples per version/path.
Default-review membership matched exactly: 18 reviewed rows; expanded walk
visited all 38 rows once and exhausted.

| Path | Before p50/p95/max ms | After p50/p95/max ms |
| --- | --- | --- |
| Next review | 2.44 / 4.39 / 17.60 | 2.48 / 4.33 / 28.25 |
| Default list | 2.54 / 4.72 / 31.66 | 2.59 / 4.86 / 24.04 |

The default-list p95 increased by 0.14 ms. Next-review p95 decreased by
0.06 ms; its single-run maximum increased by 10.65 ms.
These measurements do not support claiming every tail became faster.

New paths, 1,000 samples each:

| Path | p50/p95/max ms |
| --- | --- |
| Snooze enqueue | 1.12 / 3.85 / 50.17 |
| Reminder enqueue | 1.31 / 2.14 / 14.21 |
| List reminders | 0.21 / 0.37 / 7.91 |
| List with one active snooze overlay | 2.85 / 4.84 / 9.16 |

New-path timings are model-free local Worker timings, not cloud/network or
spoken-response latency. Enqueue used real disposable PGlite writes;
reminder-read and wake-signal transport were stubbed in this benchmark.
Native correctness above used the actual transport. The isolated overlay
also verified expiration at due time without requiring a delivery receipt.
No UI migration was introduced; existing installed-bridge and live deployment
gates remain separate evidence.

## Artifact hashes

- Candidate staged source archive:
  `bed05c10b427b7b3a5c7c27dce227ebf968af7cf86a85916690ea14ac2e87181`
- Candidate Linux fixture binary:
  `23a7dd38cca6fd362757989c63d1a7066f161312f0301f1e7031b63256a16bcd`
- Native OpenCode:
  `6495e0563da9966f8c2a2ff564c8561158c5751b65a1dde421b1dcfd43af3b6b`
- Actual wake-later backend:
  `63030e6482f7668c5d47d46d6fddd2898b0a9652b9ec7f9a47291b863468622f`
- Benchmark harness:
  `1a1cc1b6161d66d579d180b56aca3259a0e00b19b70bf8457a1f015fe0a5c40f`

Exact source/file manifests and private logs remain in the owned staging
folder until the remote smoke completes, then must be archived/cleaned.

## Remote smoke readiness

`schedule-remote-native.py` is adapted from the prior successful deployed
directory smoke. Each requested tool is executed by a genuine disposable native
OpenCode runner against remote HTTPS MCP, with a different native receiver.
The helper verifies native tool parts and backs up the runner's SQLite evidence.
It covers scheduling create/update/cancel/list/snooze/keep, invalid timezone
rejection and one native wake marker across two backend runs.

This extension has not yet run. It requires post-deployment notification,
a short-lived fixture source credential JSON at
`/tmp/schedule-remote-credentials.json` (0600), and a remote fixture binary whose
credential substitution asserts that exact isolated source. Never use the
production-owner grant. The orchestrator must revoke/remove fixture credentials
and rows, and verify `av_owner_source` unchanged, even on failure.
## Authoritative expanded validation

Authored `contract.mts`, `responses.mts`, `private/mcp.mts` hashes matched
host and guest before copying the seven generated outputs back into the host
worktree. Native source was restored to the unmodified credential lookup
before validation; the full suites did not use the Keychain fixture shim.

- `npm run contracts:check`: PASS.
- `npm run typecheck`: PASS.
- Full bridge `node --test --test-concurrency=2 test/*.test.mjs`:
  **235 passed, zero failed, two skipped (237 total)**.
- Latest `scripts/test-bridge-schedule.py`: **14 passed**.
- CI-pinned Rust 1.75.0
  `cargo clippy --all-targets --locked -- -D warnings`: PASS.
- CI-pinned Rust 1.75.0 `cargo fmt --all -- --check`: PASS.
  No source formatting edits were needed.
- Native source identity after restoring the fixture shim:
  `src/bridge/mod.rs`
  `b6715fe22ae4f0f31717405497726dd2215e3969c5a43199f22797d8c24d70a1`,
  matching the host.

### Full Rust suite limitations, reproduced on frozen baseline

Unfiltered `cargo test --locked` with Rust 1.98.1 failed three library tests
in this gVisor Space: **1,455 passed, three failed, 23 ignored**.
A second full attempt with two Rust test threads had the same three failures.
The exact same failures were then reproduced individually on frozen baseline
`55292c1`:

1. `native_session::tests::a_paste_larger_than_the_pty_input_queue_waits_for_the_provider_to_read`
   reports that the stalled provider left room for the entire paste.
2. `native_session::tests::shown_output_gives_the_terminal_graphics_quietly_and_answers_the_provider`
   fails `modes.graphics.has_placements()`.
3. `vm_disk::tests::sparse_file_counts_allocated_blocks_not_apparent_length`
   sees an empty 8 GB sparse file reported as 8 GB allocated.

Continuing past those failures exposed six real-PTY integration failures.
A separate explicit baseline `cargo test --locked --test real_tty` reproduced
the same **35 passed, six failed, four ignored**:

- `claude_launch_stays_on_the_dashboard_and_enter_attaches_full_screen`
- `copilot_login_reloads_the_exact_account_model_catalog`
- `cursor_login_reloads_account_models_and_launches_without_freezing_the_tui`
- `pi_launch_enters_native_foreground_and_returns_to_exact_managed_row`
- `sqlite_harnesses_launch_foreground_detach_rename_and_resume_together`
- `terminal_harness_backgrounds_resumes_stops_then_deletes_in_a_real_pty`

All six time out waiting for managed provider rows. Their screen says the task
launched but its provider record is not visible yet. No unrelated source or
tests were changed to suppress these failures.

The candidate was then forcibly rebuilt after baseline verification (a shared
Cargo target can otherwise reuse baseline test executables). The complete
candidate suite, excluding only these nine explicitly reproduced baseline
failures, passed **1,567 tests, zero failed, 36 ignored, nine filtered** across
26 test binaries/doc-test runs. Its library count was **1,455 passed, 23 ignored,
three filtered**, confirming the candidate rather than the smaller baseline
library was executed.

Thus the unrestricted Rust suite is **not green in this Space**. The nine
failures are baseline-reproduced limitations, not scheduling regressions.
Do not describe the filtered command as an unqualified full-suite pass.

Unpinned Rust 1.98.1 Clippy additionally reported 26 existing warnings in
unchanged adapter/UI/native/terminal/voice code. The repository quality job
pins Rust 1.75.0, where the requested all-targets `-D warnings` command passed.
No unrelated lint fixes were made.

### Generated output SHA-256

| File | SHA-256 |
| --- | --- |
| `bridge/contracts/contract.mjs` | `312fe546cda7a8ed97eb68ef794d597691ea4e45dae7bbd8f17115c1bf4d4bf4` |
| `bridge/contracts/responses.mjs` | `ed1d5afd5e6c0baca7e4a7977866d6263c54e6827a27423e01a7031c72956104` |
| `bridge/contracts/contract.schema.json` | `928223a293dc647a739a68c0da9d497e02d65beb8d60b98ba7f688223b9bd6e7` |
| `bridge/contracts/mcp-inputs.schema.json` | `9613d02c7206a122c1c20940cdc4985e4e35285027aa060012c280f7e5812f2a` |
| `bridge/contracts/mcp-outputs.schema.json` | `07ade017a4312bc7b740bd5c99b7fe9adc07ab3e4fb6dc0a89ed2cc679422754` |
| `bridge/private/mcp.mjs` | `6ba1bd7775d7d6319102b16acef92589eb85551ff68f679aa93ad789580072fb` |
| `src/bridge/contract.rs` | `47436aeb197faf034386eb6b58bc9789fae96c9590ee5a6d1297123e41c6986b` |

`bridge/test/e2e/schedule-remote.mjs` now provides the guarded post-deployment
fixture orchestrator. It refuses to run without explicit deployment approval,
provisions only a random scoped source, checks the production primary source
before/after, revokes/deletes its synthetic credentials/rows in cleanup, and
never logs credentials. It has not made any production call.
## Final cloud integration rerun after PR 139 rebase

This section supersedes earlier cloud test counts and performance comparisons.
The earlier `55292c1` measurements remain historical evidence, not the final
baseline comparison.

Candidate: checkpoint `35308fa9dd82a74dff185bb9950a769faa3ef3c0` plus the
frozen authored cloud integration (bounded metadata reads, committed-receipt
schedule response, canonical named-lookup ID and offline cancellation receipt).
Final baseline:
`0b850891178d4bd12047f62e600ca29c2755bf25` (PR 139 bounded review).

Authored files matched host/guest before final generation:
- `contract.mts`: `ef3ca450ec740add9e68ad678dcbcd725fe2562711e74e687901b50a84893018`
- `responses.mts`: `d7542defd184adc913942063a2b45486cdb61a659ed6ff8b09dd85601a5846b6`
- `private/mcp.mts`: `200685e45a73571df7ba2868b0722f100b69d5fcb9b083bb736da044a7448d3d`

Final contracts generation/check and TypeScript passed. Seven generated files
were copied back to the host. Changed generated hashes:
- `responses.mjs`: `599f4e144881fe0e5a3106f4289c700bacab5d7b148a7b387db9cd1108177f59`
- `mcp-outputs.schema.json`: `92ecb09a517bb761f65be519815335dc3fe0567936023a2f8ca2181658665617`
- `private/mcp.mjs`: `9e3b5b7b4fa4e87fb52d94503c7ccbfd6b0efc113fc671694794da2705cc5c78`

Other generated hashes are unchanged from the earlier complete table.

### Resolved full bridge-suite audit expectation mismatch

Final full bridge run: **281 passed, two failed, two skipped (285 total)**.
Both failures are existing PR 139 audit assertions in
`bridge/test/review-budget.test.mjs`, named:

- `next_visible_session: handler gate authentication failure is never retried`
- `list_visible_sessions: handler gate authentication failure is never retried`

Both successfully check one invocation/no retry and an MCP error, then fail
only because the audit reason is now `unauthorized`, while the assertion still
expects `operation_failed`. This harness agent did not change either assertion
or the production error mapping. The parent subsequently resolved the expected semantic as documented below.

The new scheduling budget, canonical ID, committed-receipt and offline
create/cancel regression checks passed.

### Final matched latency

Same frozen dataset, same benchmark harness, 16 warmups and 1,000 measured
samples per version/path. Complete default membership matched (18 rows), and
expanded walk returned all 38 exact IDs once then exhausted.

| Path | Baseline p50/p95/max ms | Candidate p50/p95/max ms |
| --- | --- | --- |
| Next review | 2.53 / 4.77 / 24.08 | 2.56 / 5.01 / 22.40 |
| Default list | 2.64 / 5.26 / 10.40 | 2.68 / 5.05 / 10.28 |

Next-review p95 increased 0.24 ms; default-list p95 decreased 0.21 ms.
New-path p50/p95/max ms, 1,000 samples each:

- Snooze enqueue: **1.07 / 2.37 / 9.23**
- Reminder enqueue: **0.95 / 1.50 / 6.95**
- List reminders: **0.21 / 0.38 / 12.03**
- Active snooze overlay list: **2.42 / 3.71 / 7.04**

Benchmark transport caveats remain as documented above; this is not cloud or
native-delivery latency.

### Final native acceptance

PASS again with final generated cloud integration and the previously verified,
unchanged native fixture binary. Native/helper source hashes still match the
earlier tested versions.

Additional final assertions prove:
- Named `session_brief` returns the exact canonical `session.id`, both before
  snooze and while the session is Scheduled.
- Create and cancel can both be queued before any native pickup, using the
  reserved `reminder_id` returned by the create receipt. Two native delivery
  passes apply create/cancel in FIFO order; the wake text never enters history.
- Full paged native transport now returns **1,109 records** without duplicates
  or loss (the extra real record is the cancelled offline-create fixture).
- Actual due wake still enters native history **once** across two backend runs.

All native/model/PTY processes exited; PostgreSQL stopped. The owned Space is
retained only for the planned post-deployment isolated remote smoke.

### Final full bridge suite green

Only the parent's updated `bridge/test/review-budget.test.mjs` was refreshed.
The tests now explicitly require `denial.error === 'unauthorized'`,
`retryable === false`, and audit reason `unauthorized`, matching the typed
`SyncError('unauthorized', 401)`. Production code and generated hashes did not
change. Prior failures above are retained as the explanation, not open blockers.

Contracts check and TypeScript passed again. The final complete bridge suite
passed **283 tests, zero failed, two skipped (285 total)** with
`node --test --test-concurrency=2 test/*.test.mjs`.
Native acceptance and matched benchmark were not repeated because only the
expectations changed. The previous passing evidence remains current.


## Final accepted-snooze capture-causality regression

Refreshed only `visible.mjs`, `outbox.mjs` and `schedule.test.mjs`.
The new isolated SQL fixture proves an accepted snooze hold remains active
when only the owner snapshot is newer, and retires only after a sufficiently
new, available/full, independently captured reminder summary. No production
history or native scheduling record was mutated by this SQL regression.

Full bridge suite: **284 passed, zero failed, two skipped (286 total)**.
Contracts check and TypeScript passed. Generated and native hashes are unchanged.
Prior native E2E evidence remains current; that flow was not repeated.

Same baseline `0b850891178d4bd12047f62e600ca29c2755bf25`, same replay input
and unchanged benchmark harness, 16 warmups, 1,000 samples per version/path:

| Path | Baseline p50/p95/max ms | Candidate p50/p95/max ms |
| --- | --- | --- |
| Next review | 2.31 / 3.66 / 13.76 | 2.35 / 3.50 / 11.02 |
| Default list | 2.41 / 3.84 / 13.78 | 2.46 / 3.76 / 11.95 |

Complete default membership matched (18 rows), all 38 expanded rows were visited
once, and both walks exhausted. New paths, 1,000 samples each, p50/p95/max ms:

- Snooze enqueue: **0.78 / 1.05 / 6.49**
- Reminder enqueue: **0.88 / 1.51 / 7.86**
- List reminders: **0.22 / 0.33 / 23.22**
- Active snooze overlay list: **2.23 / 3.01 / 7.58**

These are this matched run's numbers; differing absolute times versus earlier
runs reflect workload/cache/host conditions and are not cross-run speedups.
All previously documented benchmark transport limitations still apply.

Final changed-source SHA-256:
- `visible.mjs`: `015d2a24cacb0b682a6f8649503234ace08b89c961557a3502c7d2d5310df337`
- `outbox.mjs`: `c969f96ee4803d3964332887af2b4d6bdbc83b44d5a2cc6ed2d7fcdc18cecaab`
- `schedule.test.mjs`: `29eb415bb18bee6a5a08d0a9cf4abecbf1c6834fe838460a08ee6762a59ac1ad`

## Deployed isolated native OpenCode smoke: PASS

Production source: merged PR 140, main
`6d6843fdad462feb3fc7f98ddf8a74e9b456a36c`.

Cloudflare `deployments list` independently confirmed the active deployment
at **100%** was Worker version
`87d43247-9803-49f4-866a-8ecdc3c10c31`,
created December 17, 2026 at 17:19:21 UTC and deployed at 17:19:22 UTC.
This read did not deploy or modify anything.

The actual native OpenCode 2.4.1 runner connected over HTTPS MCP using a newly
provisioned short-lived credential for a random isolated fixture source.
The receiver was a different native OpenCode service, port, HOME, config and
history DB. No production-owner grant, user-history write, schema change,
shared server restart or additional deployment occurred.

### Tool advertisement and genuine native execution

Explicit deployed `tools/list` returned **31 tools**, including all six new
scheduling names plus `hide_session` and `unhide_session`. The deterministic
model also asserted that all eight were exposed to its native OpenCode runner.

The successful run generated **32 genuine native tool parts in 32 runner
sessions**, backed by a consistent SQLite evidence copy with
`PRAGMA integrity_check = ok`:

| Tool | Native tool-call records |
| --- | ---: |
| `session_brief` | 1 |
| `list_sessions` | 1 |
| `list_session_reminders` | 8 |
| `snooze_session` | 5 |
| `set_session_reminder` | 4 |
| `schedule_operation_status` | 7 |
| `cancel_session_reminder` | 4 |
| `unsnooze_session` | 2 |
| **Total** | **32** |

The calls verify canonical named-lookup action ID, list, visible reminder
create/update/cancel, snooze, keep, exact operation replay/status and a safe
timezone-less timestamp rejection. The rejected timestamp remained
`invalid_schedule_request`, not an accepted schedule.

### Real receiver outcome

- A real slow model/tool turn finished while the receiver was snoozed.
- Initial native history IDs remained present; no scheduling operation deleted
  history or introduced an unexpected user input.
- Receiver user inputs were exactly: initial seed, explicitly submitted slow
  work prompt, and the unique wake marker.
- The actual unchanged `wake-later.py` backend ran twice; the unique wake marker
  appeared in native history **exactly once**.
- The remote list then reported that reminder `delivered`.

### Cleanup verification

The Python fixture deleted its three own receiver sessions via the native API
and synced their tombstones. Read-only SQLite inspection afterwards found
**zero receiver session rows and zero receiver user-message rows**.
Runner and receiver native/model processes exited; a fresh process check found
none running.

The orchestrator revoked both fixture tokens, removed every synthetic source
row, removed its pairing, and asserted `av_owner_source` matched the original
primary source both before and after cleanup. It removed its host credential
directory and guest 0600 credential file.

A separate read-only Neon audit independently found **zero remaining rows**
for this exact fixture source in each of:
`av_staged_deletes`, `av_messages`, `av_baselines`, `av_receipts`, `av_sessions`,
`av_outbox`, `av_starts`, `av_credentials`, and `av_pairings`.

### Harness-only edge retry and hashes

The first attempt stopped before native services started: the explicit
Python `urllib` tools-list probe received an edge 403 with the default Python
User-Agent. Its fixture credentials/rows were cleaned up and primary-source
invariance passed. Adding
`User-Agent: BetterAgentView-Schedule-E2E/1`
to the isolated probe and remote MCP client resolved it. No production code,
grant policy or deployment was changed. Both attempt logs were inspected during
testing; only the curated successful evidence archive remains after approved cleanup.

The deployed smoke refinements were first tested in the owned guest/scratch
harness, then ported with targeted patches into the repository's
`bridge/test/e2e/schedule-remote-native.py`. Its SHA-256 matches the executed
guest script exactly, with no portable-path differences. The `.mjs`
orchestrator was already the executed version and needed no source change.

- Executed guest smoke script:
  `1d92be969f151b9b504efd531f708b14bde09582179d5dbeb8fc21fc5ab4d043`
- Remote fixture native connector:
  `e4ff651bc6c8b1f759ac99822c1db3b8a6db787170adfdeb13e7b8cbe4f833c7`
- Private deployed evidence archive:
  `0479b434250939b258f4f9def765c0e98f19018762b297b6f02a154655d58f2b`

### Reproducible harness and final cleanup

The port includes explicit fixture User-Agent headers, direct `tools/list`
advertisement assertions, all eight native-model tool exposure checks, the
slow-work-during-snooze check, and native history/input-count preservation.
Python syntax and an offline model/probe regression passed: request User-Agent
and `tools/list`, deterministic tool call, missing-tool rejection, and tool-result
acknowledgment. The `.mjs` orchestrator passed `node --check`. No production or
remote mutating calls were repeated.

The only retained private deliverable is:
`~/Documents/AgentView-OpenCode/mcp-scheduling-2026-12-17/remote-deployed-evidence.tgz`
plus the folder's short `README.md`. The archive's SHA-256 remains
`0479b434250939b258f4f9def765c0e98f19018762b297b6f02a154655d58f2b`.
Its seven allowlisted regular files are synthetic results, advertised tools,
the integrity-checked native runner SQLite evidence, and four service logs.
No credential/config/token files are included; bearer-token, database-URL and
credential-field secret-pattern scans passed. All fixture credentials were
already revoked and synthetic cloud rows removed as verified above.

After verifying the curated copy, the owned Space
`local:schedule-e2e-741b` was deleted and confirmed absent. The entire owned
scratch root `~/Documents/_scratch/2026-12-17-schedule-e2e/` was deleted,
including frozen private replay inputs, benchmark copies, source archives,
temporary audit/regression scripts and uncurated logs. No peer Space or staging
was touched. Test services had already stopped; no task-owned leftovers remain
outside the two repository changes and the curated two-file deliverable.

macOS Keychain and spoken ChatGPT behavior remain outside this Linux
native-client proof. The parent owns committing/pushing these final harness and
evidence changes and its main-CI waiter.
