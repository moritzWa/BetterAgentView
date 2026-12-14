# Status precedence validation, 2026-12-14

PR #131 (fix(status): reconcile live work and child failures), issue #130.

## Scope

The isolated tests pass. The shared dashboard was not installed or restarted.
This is not proof of live server authority or a repaired production session.

The full-run measurements below use functional commit `f389208`.
Baseline: `981a9e6`. Both binaries ran in the same headless Linux aarch64 QEMU VM
with 2 vCPUs and 4 GiB RAM. Both used Rust 1.98.1, the dev profile,
`CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0`, and `-j 2`.
The exact baseline binary was built earlier in a Linux container and transferred
without rebuilding. Its hash was checked in both environments.

## Correctness

### Approval review correction

Review found that an approval classified while idle could be hidden by later
background work or a working child. The prior test covered only a hold that
existed before classification. The correction removes `ASKED_IN_MESSAGE` from
`soft_attention`; it adds no classifier or prose heuristic. Positive blocker
verdicts now keep priority in either order. Targeted logic tests and a matched
approval/child PTY replay are pending the existing serial VM slot. The earlier
full-run numbers below do not certify this follow-up change.

- Library tests: **1,396 passed, 21 ignored**, no failures.
- Eight real-row scenarios, 24 launches per build per scenario: **384 PTY launches**.
- **768 resize and selection checks** passed. The 160-column terminal changed
  between 80 and 81 rows, then restored its selected row and 80-row geometry.
- The sample contained 22 real OpenCode rows. Controlled state changes are named
  separately from the unchanged observed rows.
- The captured native error case uses the real Job.Info shape and timestamps,
  with anonymized IDs. A runtime error wins over an old durable running row even
  when the child has no terminal idle/outcome. New child or parent generations
  suppress the old error. This regression runs the production parser and SQL.
- Normal-looking report:false forks, automation runs, memory housekeeping, and
  valid Code Mode ownership markers remain quiet. Inherited markers do not
  suppress unrelated children. A 100-level tree and a cycle retain full recall.
- Current parent work and native question/permission prompts keep precedence.
  The approval-ordering limit is described above. Resume remains an explicit
  user action.

## Matched PTY timings

All times are milliseconds. Each case has 24 samples per build.
The final harness alternates adjacent baseline/candidate launches and changes
which build runs first. Both binaries use the same fixture and terminal size.
Process launch and PTY parsing are included. The runner waits for 10 ms of quiet
after a matching frame. These are warm-cache process launches, not cold-cache
search timings. Search echo/refinement and migration tests do not apply.

Across all 192 samples per build:

| Path | Baseline p50 / p95 / max | Candidate p50 / p95 / max |
| --- | --- | --- |
| First parent row | 115.823 / 120.762 / 140.029 | 115.316 / 121.496 / 136.479 |
| One-arrow selection | 23.193 / 25.371 / 61.231 | 23.350 / 25.206 / 28.597 |

First parent row:

| Case | Baseline p50 / p95 / max | Candidate p50 / p95 / max |
| --- | --- | --- |
| observed | 114.978 / 117.987 / 120.762 | 114.186 / 118.941 / 119.676 |
| controlled-live-child | 113.918 / 121.083 / 127.130 | 115.862 / 120.119 / 129.214 |
| controlled-failed-child | 114.642 / 120.131 / 121.312 | 114.081 / 121.496 / 121.729 |
| controlled-old-failure | 116.716 / 121.472 / 129.267 | 114.442 / 120.165 / 121.413 |
| controlled-hard-question | 116.308 / 119.627 / 120.024 | 116.935 / 121.531 / 136.479 |
| controlled-failure-live-sibling | 116.456 / 121.727 / 123.189 | 116.177 / 121.052 / 122.920 |
| controlled-active-parent | 116.104 / 119.670 / 140.029 | 115.375 / 125.096 / 127.195 |
| captured-job-error-parent | 114.510 / 119.330 / 119.360 | 115.065 / 122.068 / 124.776 |

One-arrow selection:

| Case | Baseline p50 / p95 / max | Candidate p50 / p95 / max |
| --- | --- | --- |
| observed | 23.121 / 25.108 / 26.052 | 23.291 / 24.814 / 26.495 |
| controlled-live-child | 22.476 / 25.397 / 61.231 | 23.464 / 25.959 / 26.473 |
| controlled-failed-child | 23.370 / 25.172 / 25.371 | 23.241 / 24.276 / 24.487 |
| controlled-old-failure | 23.383 / 25.525 / 26.612 | 23.592 / 25.766 / 26.194 |
| controlled-hard-question | 23.659 / 25.564 / 26.030 | 23.436 / 27.048 / 28.597 |
| controlled-failure-live-sibling | 23.356 / 25.179 / 30.272 | 23.517 / 25.206 / 25.321 |
| controlled-active-parent | 22.930 / 25.019 / 28.822 | 23.087 / 24.865 / 26.504 |
| captured-job-error-parent | 22.954 / 23.999 / 24.073 | 23.519 / 24.731 / 24.920 |

Peak app RSS was 20,888 KiB for each build. The earlier blocked sampling pass
is retained privately, but its numbers are not mixed into these results.

## Added discovery cost

The metadata test reads the production SQL from the Rust source. It uses the
full real snapshot: **6,825 sessions, 2,625 roots, and 5 current Job rows**.
It alternates 200 warm samples after ten warm-up passes. No candidate cap is used.
The query plan uses the primary-key root lookup and the parent-id child index.
It does not scan the full child table for each root. Quiet forks are intentional
exclusions, not a recall limit.

| SQL phase | p50 / p95 / max, ms |
| --- | --- |
| Existing root lookup | 1.969 / 2.090 / 2.233 |
| Root lookup plus failures | 11.733 / 12.142 / 13.428 |
| Added batched failure query | 9.764 / 10.167 / 11.260 |

This measures a warm in-memory metadata phase, not full provider discovery,
a production history scan, or server contention. The lookup adds one batched
SQL query, not a query per descendant. Runtime Job evidence adds one global
subagent request shared for 2.5 seconds. All statuses are needed to distinguish
old durable running rows, runtime errors, and newer running generations.
A cache test proves ten repeated reads share one HTTP request and that a new
server PID cannot reuse the old answer.

One read-only live Job API sample took **10.730 ms for 1,567 response bytes**.
That single sample is not a p95 measurement. The PTY replay made no live provider
or model calls. Tests used isolated HOME/XDG state and did not mutate production.

## Exact artifacts

- Baseline binary SHA-256: `faa8d542a5df85fedcfdaaa564ffda1903e69891640256c7d903b695d97f07fd`
- Candidate binary SHA-256: `7a7c15f14bed11b664ab0770f724e4ab9eb95846718552374bdef5939a1c1a37`
- PTY harness SHA-256: `fcb3df00c16dfe040e998b8cde8b2c5a21ebe068fccc15c31a68a9dc9bb3edaa`
- Metadata harness SHA-256: `9efe2bc07f191d593437762d9a29885bb7e7eb19566fb24b2fc671d48e1d96ae`

Raw private rows, metadata, Job rows, timings, terminal captures, logs, and both
binaries are retained under
`~/Documents/AgentView-OpenCode/status-precedence-2026-12-14/`.
They are not committed because they contain private session names and text.
Owned build/cache/temp directories were removed. The QEMU owner received the
serial test slot back; no BAV process or server was left running.

Reproduction with private fixtures:

```sh
python3 scripts/test-status-precedence.py ./baseline ./candidate rows.json pty.json 24 "$DIED_PARENT" "$ERROR_PARENT"
python3 scripts/bench-status-metadata.py sessions.json metadata-result.json jobs.json
```
