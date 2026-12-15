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
