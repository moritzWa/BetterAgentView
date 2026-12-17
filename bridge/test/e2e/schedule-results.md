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