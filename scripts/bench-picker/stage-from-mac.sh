#!/bin/bash
# HOST (macOS) side. Copies the real agentview search indices into the benchmark Space ONCE.
# - VACUUM INTO writes a consistent compact copy from a read-only connection; the live
#   WAL databases are never locked for writing, modified or deleted.
# - Keeps one transient staging copy on the Mac and deletes it after the upload.
# - Does NOT copy the 34 GB OpenCode DB: only its small `session` table (ids, titles, folders).
# Usage: stage-from-mac.sh [space]   (default: local:bench-picker)
set -euo pipefail
SPACE="${1:-local:bench-picker}"
STATE="$HOME/.local/state/agentview"
OC_DB="$HOME/.local/share/opencode-v2/data/opencode/history-v1.db"
STAGE="${TMPDIR:-/tmp}/picker-bench-stage"
mkdir -p "$STAGE"; trap 'rm -rf "$STAGE"' EXIT
nice -n 10 sqlite3 -readonly "$STATE/history-search-49ae3dbe0efe6393.db" "VACUUM INTO '$STAGE/opencode-index.db'"
nice -n 10 sqlite3 -readonly "$STATE/codex-history-search-e40aabef3a78e99e.db" "VACUUM INTO '$STAGE/codex-index.db'"
nice -n 10 sqlite3 -readonly "$STATE/claude-history-search-88ccc742ba945d29.db" "VACUUM INTO '$STAGE/claude-index.db'"
cp "$STATE/hidden-sessions.json" "$STAGE/"
( echo "create table session (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT, title TEXT, time_created INTEGER, time_updated INTEGER); begin;"
  nice sqlite3 -readonly "$OC_DB" ".mode insert session" "select id, parent_id, directory, title, time_created, time_updated from session;"
  echo "commit;" ) | sqlite3 "$STAGE/opencode-sessions-stub.db"
cua sandbox exec "${SPACE#local:}" -- 'mkdir -p /home/cua/bench/stage'
for f in "$STAGE"/*; do cua sandbox cp "$f" "$SPACE:/home/cua/bench/stage/$(basename "$f")"; done
echo staged
