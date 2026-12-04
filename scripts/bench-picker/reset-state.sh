#!/bin/sh
# Runs INSIDE the Space. Puts the pristine OLD-schema indices back and removes every v2 file, so the
# next agentview start has to migrate. Usage: reset-state.sh [--keep-v2]  (keeps v2 files, restores nothing)
set -e
S="$HOME/.local/state/agentview"
P="$HOME/bench/pristine"
pkill -x agentview 2>/dev/null || true
tmux kill-server 2>/dev/null || true
sleep 1
if [ "$1" = "--keep-v2" ]; then exit 0; fi
rm -f "$S"/*history-search-v2-* "$S"/history-refresh-lock.db* 
for f in history-search-49ae3dbe0efe6393.db codex-history-search-e40aabef3a78e99e.db claude-history-search-88ccc742ba945d29.db; do
  # The big OpenCode index has no pristine copy (the shared Cua disk cannot hold two): the app only
  # ever reads it (AGENTVIEW_BENCH_NO_REFRESH), so deleting the v2 files above is the whole reset.
  [ -f "$P/$f" ] || continue
  rm -f "$S/$f" "$S/$f-wal" "$S/$f-shm"
  cp "$P/$f" "$S/$f"
  chmod 600 "$S/$f"
done
ls -la "$S" | grep -i search
