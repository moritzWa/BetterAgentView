# Ctrl+G picker latency benchmark (Cua Space)

Measures keystroke latency of agentview's "find session" picker on Moritz's **real** search
index (~15k candidate sessions) inside a Linux Cua Space, under the real TUI in tmux.
Branch `bench/picker-latency` only. Never merge to main (it carries two bench-only hooks).

## One command

```
python3 ~/.claude/scripts/heavy-job.py --wait -- ./scripts/bench-picker/run.sh --label baseline
# after a fix:  ... run.sh --build --label fix        (rebuilds from this worktree in the Space first)
```

Cold pass (VM page cache dropped), then two warm passes. Results land in
`scripts/bench-picker/results/<label>-{cold,warm1,warm2}.json` (+ `perf-*.log`).
Space: `local:bench-picker` (gVisor container, 4 vCPU, 8 GB). Keep it; do not stop/restart it
(a gVisor stop/start can lose the guest home, which holds the 7.7 GB index).

To measure another branch: check it out in this worktree, re-apply `bench-probe.patch`
(`git apply scripts/bench-picker/bench-probe.patch`), then `run.sh --build --label <name>`.

## What is measured

`bench.py` (runs in the Space) drives agentview in a tmux pane through a tmux control-mode
client (no fork per key or poll) and watches the rendered picker box:

* **isolated**: one key, wait until the picker is quiet, next key. Latency = key sent -> first
  frame of the final popup. Cleanest per-keystroke number (no queued keys).
* **slow**: keys every 60-120 ms (random), typing each query then backspacing it away. Latency =
  key sent -> first frame equal to that key's target popup, or a later key's (coalesced=true).
  Includes queueing behind a busy UI thread, which is what typing feels like.
* **fast/burst**: whole query in one `send-keys` write (and all backspaces in one): time to the
  final popup.
* **popup rows**: height of the box (corner to corner) per keystroke. Ideal: constant.
* **internal_picker_draw_ms**: agentview's own frame cost (perf log `picker-draw`).

Queries: archivlicht, "archiv licht", lead, error, the, each typed then backspaced to empty.
Terminal 160x50.

## Files

| file | where | what |
|---|---|---|
| `run.sh` | host | one-command runner |
| `stage-from-mac.sh` | host | one-time: copies real indices into the Space (VACUUM INTO, read-only source) |
| `space-setup.sh` | Space | places state files, stub OpenCode DB path, stubs |
| `bench.py` | Space | the benchmark |
| `stub-opencode.sh`, `mock-cli.py` | Space | stand-ins for `opencode`, `claude`, `codex` CLIs |
| `bench-probe.patch` | repo | the two bench-only source hooks |
| `BASELINE.md` | repo | numbers for main (9ae9528 + hooks) and what is real vs stubbed |

## Bench-only source hooks

1. `AGENTVIEW_BENCH_NO_REFRESH=1`: `HistoryIndex::refresh` returns immediately. Without it the
   background worker would diff the frozen index against the stub OpenCode DB and rewrite it.
2. `picker-draw` perf-log line after each picker frame (filter text + draw ms).

## Gotchas

* First run of agentview in the Space asks the onboarding question; answer `s` once (done).
* The index file name is a hash of the OpenCode DB path, so `/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db`
  exists in the Space as an empty file. Codex/Claude indices hash `/Users/m/.codex` / `/Users/m/.claude` (CODEX_HOME / CLAUDE_CONFIG_DIR).
* `cua sandbox exec` stops after 120 s unless `--timeout 0`.
* The Space shares a 59 GB containerd disk with every other Space; if `create` fails with
  "no space left on device", free stale images (`cua cache ls`).
