#!/bin/sh
# Real-data typing benchmark of the Ctrl+G picker worker on a COPY of a v2
# history index (documents + messages_fts with the trigram detail=none schema):
# per-keystroke time to the first answer and to the complete one, typing
# "archivlicht", "opencode agentview" and a few more one character at a time,
# against the cost of running the full SQL for every key.
#
#   scripts/bench-picker-typing.sh /path/to/copy-of/history-search-v2-<hash>.db
set -eu
[ $# -eq 1 ] || { echo "usage: $0 <copy of a v2 history-search-v2-*.db>" >&2; exit 2; }
cd "$(dirname "$0")/.."
AGENTVIEW_PICKER_BENCH_V2_DB="$1" \
  python3 "$HOME/.claude/scripts/heavy-job.py" --wait -- \
  cargo test --locked --release --lib -- --ignored --nocapture real_typing_benchmark
