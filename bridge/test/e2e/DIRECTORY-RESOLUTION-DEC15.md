# Directory resolution investigation, December 15, 2026

## Cause

Incomplete normalization, not a regression or stale installed bridge.

PR #124 (Resolve voice project paths canonically and add lightweight directory
discovery), commit `b232f1e`, added absolute/tilde paths, whole project names,
case-insensitive known matches and `list_frequent_directories`. Both its Worker
shape validator and native resolver still rejected slash-containing relative
paths. The Worker rejected `code/understand` before saving a start, so native
case-insensitive resolution never ran.

The similarly titled prior session, `agentview directory selection bug`, fixed
the desktop's selected folder in scoped views, not MCP input normalization.

## Verified deployed baseline

- Worker: `eb94d1fb-616d-4efd-89e6-85a33a1daedf`, deployed December 13.
- Installed native revision: `dd40bd6`, a descendant of `b232f1e`.
- Installed SHA-256: `987e51b26f07fc8308b98abfbc9505843dc562ec3288e22a8fcd1f19c25d64bc`.
- Running bridge PID 50757's executable inode matched installed inode 1354402075.
- The deployed isolated-source contract test reproduced rejection for both
  `code/understand` and `Code/understand`, but accepted the whole name, tilde and
  absolute forms. Accepted requests were cancelled before admission; all
  synthetic grants and database rows were removed.

Discovery had a separate completeness gap: its input was the filtered runtime
snapshot, not all known native project metadata. Hidden and paused projects and
projects beyond the runtime cap could therefore be absent.

## Fix contract

Slash-containing relative input is anchored to the paired owner's home. It is
not relative to the bridge process CWD and is not an arbitrary suffix search.
Exact paths and names win before case-insensitive known matches. Distinct
canonical matches fail with `ambiguous_directory`. The existing canonical-home,
symlink, traversal and credential-directory policy remains mandatory.

The existing discovery tool now reads a bounded canonical catalog from all
unarchived paired-native session metadata, including hidden, paused and
scheduled projects. It returns aliases, session counts and latest session-use
timestamps without messages or previews. Missing or truncated catalogs are
explicitly partial. Session counts are not launch counts.

Current catalog reads fetch two metadata keys, not runtime session buckets.
Single-session status probes do not collect catalogs, and unchanged catalogs
are not rewritten on heartbeat. Worker rollback strips the optional catalog
before trying the older owner-view compatibility fallback.

## Baseline measurements

Same deployed latency harness, 12 alternating warm samples per route, 50 ms
gap. These include HTTPS, authorization and Worker execution; they are not
isolated native resolver timings.

| Route | p50 | p95 | Max |
| --- | ---: | ---: | ---: |
| mac_presence | 128 ms | 192 ms | 192 ms |
| list_frequent_directories(query=understand) | 141 ms | 274 ms | 274 ms |

The native benchmark dataset is a consistent read-only export of all 6,910
`session_v2` and 1,036 legacy `session` metadata rows. It excludes conversation
content. A separate filesystem metadata manifest preserves which of the 488
distinct historical paths still exist (45 directories) and their canonical
targets, instead of reviving deleted worktrees in the replay.
Space replay remaps the owner's home and uses an isolated filesystem;
it is not a test of macOS filesystem latency or a full OpenCode server benchmark.

## Initial rollout verification

PR #133 merged as `dcdcd8a` after all three PR workflows passed. The Worker
deployed as `eb356628-f22b-4735-8272-7c52e463ac53`; its required installed-bridge
gate passed in 44 s. The normal installer then installed native `dcdcd8a` and
passed its gate in 51 s. The running bridge executable matched installed inode
1365773421 and SHA-256
`c971a68ec2d116b51cb7dd63b69c01b450a38cf8cd94f674018429289cbf03c6`.
The shared OpenCode server retained PID 13577 and port 49218. Its December 9
startup time did not change. Maintenance's readiness watcher was stopped
through a peer handshake before either live gate.

The deployed isolated-source contract test accepted all five requested forms,
rejected traversal/system paths and returned the canonical off-list catalog
with exact usage metadata. Temporary grants and test rows were removed.
A read-only check against the actual paired Mac returned
`/Users/m/Code/understand`, aliases `understand`, `Code/understand` and
`~/Code/understand`, 328 unarchived sessions and `partial=false`.

One initial catalog call returned `operation_failed` during rollout. The full
contract rerun then passed without code changes, and 12 subsequent live catalog
samples had no errors. The original exception was not captured, so its cause
is not established. A separate local reproduction did confirm a version-skew
gap: the new Worker client receives 401 from an old Durable Object that lacks
the new metadata route, while the old runtime-read route still works. The
compatibility follow-up falls back only on metadata-route 401/404, marks the
legacy catalog partial, and still propagates other errors and fallback failures.
It also preserves status on a plain-text 404 before attempting JSON parsing.

The follow-up passed all 216 bridge tests and the build/typecheck on the host.
In the own Linux Space, the exact two changed files passed 18 directory/latency
tests. Full 7,946-row metadata replays before and after the real new/previous
Durable Object calls returned identical answers for all 157 inputs and exact
recall/count/recency for all 38 projects. The old-object fallback made no cache
writes; the new object's two-key route returned the unchanged complete catalog.
Truncated catalogs stayed partial, and an old connector cleared stale catalog
data rather than returning it as complete. Thirty process-local timing samples
gave new-object p50/p95/max 0.093/0.175/0.358 ms and old-object fallback
1.637/2.320/3.911 ms. These do not include production network latency.

## Live HTTP samples after installation

Same harness and queries, 12 alternating samples per route, 50 ms gap:

| Route | p50 | p95 | Max | Errors |
| --- | ---: | ---: | ---: | ---: |
| mac_presence | 198 ms | 240 ms | 240 ms | 0 |
| list_frequent_directories(query=understand) | 207 ms | 364 ms | 364 ms | 0 |

These were different live inventory/load windows, not a controlled code
comparison. Control latency rose 70 ms; catalog latency rose 66 ms. The database
connection median rose from 32 to 73 ms. The catalog gate phase fell from 18 to
5 ms and the tool phase stayed about 29 ms. Use the paired frozen-metadata
native replay in `DIRECTORY-NATIVE-RESULTS-DEC15.md` for the controlled comparison.
