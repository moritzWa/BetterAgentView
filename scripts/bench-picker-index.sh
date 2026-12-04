#!/bin/sh
# Real-data benchmark of the Ctrl+G picker index: runs the old-to-v2 migration on
# a COPY of an old-schema history index, then times the first answer and the
# complete answer for typical queries on both the old and the new index.
#
#   scripts/bench-picker-index.sh /path/to/copy-of/history-search-<hash>.db
#
# Never point it at ~/.local/state/agentview (the test refuses). The copy needs
# its own directory to be readable; the migration writes only to a temp dir.
set -eu
[ $# -eq 1 ] || { echo "usage: $0 <copy of an old-schema history-search-*.db>" >&2; exit 2; }
cd "$(dirname "$0")/.."
AGENTVIEW_PICKER_BENCH_OLD_DB="$1" \
  python3 "$HOME/.claude/scripts/heavy-job.py" --wait -- \
  cargo test --locked --release --lib -- --ignored --nocapture real_picker_index_benchmark
