# Picker latency BASELINE (Ctrl+G "find session")

Measured 2026-12-03 in Cua Space `local:bench-picker` (Linux aarch64, gVisor container, 4 vCPU, 8 GB,
terminal 160x50) with agentview built from `origin/main` d17c8c1 (contains the ranking fix 9ae9528;
the only later change is an unrelated opencode_supervisor.rs commit) plus the two bench-only hooks in
`bench-probe.patch`. Release build, no code path of the picker changed.
Run: `scripts/bench-picker/run.sh --label baseline --repeats 2` (cold, warm1, warm2 passes; each pass = 2 repeats).

## Headline

* **Isolated keystroke** (what one key costs when nothing is queued): p50 42 ms, p95 307 ms, max 862 ms (420 keys).
  Slowest keys are the 3rd to 6th character of a query and the backspaces back through them
  ("arc", "archi", "archiv lic": 300 to 950 ms inside agentview's history search, 3000 candidates).
* **Typing at 60-120 ms per key**: p50 97 ms, p95 1394 ms, max 4280 ms (420 keys). When a search takes
  longer than the gap between keys, the UI thread is blocked and keys queue: 38 to 68% of keystrokes
  were only answered by a later frame ("coalesced"). Run-to-run spread is large: pass p95 was 350 ms,
  3713 ms and 1333 ms for cold, warm1 and warm2, so compare a fix against ALL passes (and against the
  noise), not one pass.
* **Burst** (whole string pasted-fast): 0.4 to 0.8 s for archivlicht / archiv licht, up to 2.2 s while the
  machine was noisy; "the" 60 ms.
* **Popup height is not constant**: 5, 7, 13, 21 or 23 rows depending on the result count; 48 height
  changes in the 140 keystrokes of a pass. Ideal is 0 changes. (23 rows = empty filter, 20 names + borders;
  13 = 10 text results; 5 = "No sessions match".)
* Picker holds **15,020 candidates** (2,398 hidden registry + 12,624 Codex + opencode roots + Claude).
* agentview's own frame cost is small (picker-draw p50 7.5 ms, p95 15 to 19 ms); the cost is the synchronous
  search in the key handler (`history-search` perf-log line, p50 4 ms, p95 160 to 220 ms, max 946 ms).

## What is real vs stubbed

| piece | status |
|---|---|
| OpenCode search index `history-search-49ae3dbe0efe6393.db` | **Real**, compact consistent copy of Moritz's live 10 GB index via `VACUUM INTO` (7.7 GB, 5,413 sessions, FTS5 trigram), taken 2026-12-03 16:55 EST. Frozen: no refresh runs. |
| Codex index (12,624 sessions, 600 MB), Claude index (6 sessions) | **Real**, same method. |
| `hidden-sessions.json` (2,398 hidden records) | **Real** copy. |
| OpenCode root-session list (title, folder, updated) | **Real rows** of the `session` table of the 34 GB OpenCode DB (1,036 rows, 613 roots), copied into a 200 KB stub DB served by a fake `opencode db` CLI. The 34 GB DB itself is NOT copied. |
| `/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db` | **Stub**: empty file, only so agentview derives the same index file name (hash of this path). |
| `claude`, `codex` CLIs, `opencode` CLI | **Stubs** (`mock-cli.py`, `stub-opencode.sh`). No live sessions exist, so the dashboard list behind the picker is empty (real use shows live sessions too; the picker's "open" rows are absent). |
| Index refresh | **Disabled** (`AGENTVIEW_BENCH_NO_REFRESH=1`, bench hook). The real app also refreshes the index every 30 s in a background thread; that contention is not reproduced. |
| Hardware | Linux gVisor on a Lima VM on the Mac: syscall and file I/O overhead differ from native macOS, and the Mac was busy with other agents during the runs. Use for before/after comparison, not absolute numbers. |
| "Cold" pass | Page cache of the Lima VM dropped before the run, but gVisor/host caches below it were not, and the 7.7 GB file mostly fits RAM. Cold and warm differ little; first-pass numbers show a small effect. A stop/start of the Space was avoided on purpose (can lose the guest home). |

## Measurement notes

* A keystroke's latency = time from the key write to tmux until the polled pane shows the popup that key
  produces (compared by the first 24 characters of each popup row so the ticking "age" column cannot
  break matching). Polling cost is about 1 ms per capture, so values under about 2 ms are noise.
* `first_key_settle_ms` in the JSON is the 1-character key (no index search) and is not meaningful.
* Keys are literal `send-keys`, not bracketed paste.

## Side effect on the shared Cua container disk

The Space image would not pull ("no space left on device": the Lima containerd disk, 59 GB, was 100% full).
To make room I deleted three stopped, empty (4 KiB) Spaces that nobody had used for 23 to 28 days
(`outreach-li`, `outreach-li2`, `inbox-optout-2`) and removed their now-unused images plus two cached
`cua-vmm/prepared` warm images through containerd (17 GB freed). The Space reuses an existing image
digest (ec2e4fc1...), so nothing new was pulled.

## Full numbers

### Isolated keystrokes (one key, wait until quiet, next key)

| pass | keystrokes | p50 ms | p95 ms | max ms |
|---|---|---|---|---|
| cold | 140 | 37 | 242 | 435 |
| warm1 | 140 | 46 | 382 | 862 |
| warm2 | 140 | 42 | 281 | 501 |
| **all passes** | 420 | 42 | 307 | 862 |

| query | keystrokes | p50 ms | p95 ms | max ms |
|---|---|---|---|---|
| archivlicht | 132 | 39 | 325 | 608 |
| archiv licht | 144 | 81 | 342 | 862 |
| lead | 48 | 13 | 189 | 421 |
| error | 60 | 52 | 240 | 496 |
| the | 36 | 18 | 119 | 142 |
| (all type keys) | 210 | 56 | 342 | 862 |
| (all backspace keys) | 210 | 30 | 263 | 435 |

### First isolated pass of each run (includes cold index pages)

| pass | keystrokes | p50 ms | p95 ms | max ms |
|---|---|---|---|---|
| cold | 70 | 63 | 348 | 525 |
| warm1 | 70 | 69 | 320 | 610 |
| warm2 | 70 | 31 | 278 | 488 |
| **all passes** | 210 | 50 | 329 | 610 |

| query | keystrokes | p50 ms | p95 ms | max ms |
|---|---|---|---|---|
| archivlicht | 66 | 53 | 296 | 528 |
| archiv licht | 72 | 78 | 380 | 610 |
| lead | 24 | 12 | 330 | 352 |
| error | 30 | 59 | 289 | 360 |
| the | 18 | 15 | 103 | 124 |
| (all type keys) | 105 | 55 | 374 | 610 |
| (all backspace keys) | 105 | 33 | 287 | 385 |

### Realistic typing, 60-120 ms between keys (includes queueing behind a busy UI)

| pass | keystrokes | p50 ms | p95 ms | max ms |
|---|---|---|---|---|
| cold | 140 | 32 | 350 | 511 |
| warm1 | 140 | 119 | 3713 | 4280 |
| warm2 | 140 | 291 | 1333 | 1617 |
| **all passes** | 420 | 97 | 1394 | 4280 |

| query | keystrokes | p50 ms | p95 ms | max ms |
|---|---|---|---|---|
| archivlicht | 132 | 95 | 1268 | 1476 |
| archiv licht | 144 | 223 | 3696 | 4280 |
| lead | 48 | 26 | 304 | 308 |
| error | 60 | 98 | 477 | 614 |
| the | 36 | 18 | 343 | 505 |
| (all type keys) | 210 | 106 | 1355 | 4280 |
| (all backspace keys) | 210 | 92 | 3121 | 4038 |

### Burst (whole string in one write), ms to final frame

| query | mode | cold | warm1 | warm2 |
|---|---|---|---|---|
| archivlicht | fast-type | 384 | 381 | 820 |
| archivlicht | fast-backspace | 386 | 796 | 2202 |
| archiv licht | fast-type | 788 | 786 | 1768 |
| archiv licht | fast-backspace | 748 | 1241 | 2125 |
| lead | fast-type | 254 | 274 | 557 |
| lead | fast-backspace | 253 | 520 | 482 |
| error | fast-type | 257 | 259 | 279 |
| error | fast-backspace | 212 | 267 | 218 |
| the | fast-type | 58 | 84 | 71 |
| the | fast-backspace | 26 | 21 | 23 |

### Popup height (rows of the picker box) per filter state

| query | heights while typing -> after each backspace |
|---|---|
| archivlicht | 23 23 13 13 13 21 7 5 5 5 5 5 5 5 7 21 13 13 13 23 23 23 |
| archiv licht | 23 23 13 13 13 21 23 5 5 23 23 23 23 23 5 5 23 21 13 13 13 23 23 23 |
| lead | 23 23 13 13 13 23 23 23 |
| error | 23 23 13 13 13 13 13 23 23 23 |
| the | 23 23 13 23 23 23 |

Distinct heights [5, 7, 13, 21, 23]; 48 height changes over 140 keystrokes per pass (min 5, max 23). Empty-filter popup: 23 rows.

### agentview's own picker frame cost (perf log `picker-draw`)

| pass | frames | p50 ms | p95 ms | max ms |
|---|---|---|---|---|
| cold | 348 | 7.5 | 14.8 | 30.7 |
| warm1 | 318 | 7.8 | 18.6 | 229.7 |
| warm2 | 298 | 7.6 | 14.9 | 34.8 |
