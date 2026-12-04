#!/bin/sh
# Stand-in for the `opencode` CLI inside the benchmark Space (BENCH ONLY).
# agentview asks it for two things:
#   opencode db path                  -> the OpenCode DB path (its hash names the real index file)
#   opencode db "<SQL>" --format tsv  -> the root-session list that feeds the picker
# The SQL runs against a small copy of the real `session` table (no messages).
STUB_DB="${BENCH_SESSIONS_DB:-$HOME/bench/opencode-sessions-stub.db}"
REAL_PATH="${BENCH_OPENCODE_DB_PATH:-/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db}"
case "$1" in
  db)
    if [ "$2" = "path" ]; then echo "$REAL_PATH"; exit 0; fi
    exec sqlite3 -header -separator '	' "$STUB_DB" "$2"
    ;;
  --version|-v|version) echo "1.99.0"; exit 0 ;;
  *) echo "{}"; exit 0 ;;
esac
