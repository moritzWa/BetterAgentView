#!/bin/sh
# Runs INSIDE the Space. Idempotent. Expects the staged files in ~/bench/stage
# (uploaded by stage-from-mac.sh) and the repo at ~/agentview.
set -e
B="$HOME/bench"
S="$HOME/.local/state/agentview"
REAL=/Users/m/.local/share/opencode-v2/data/opencode/history-v1.db
mkdir -p "$B/bin" "$B/results" "$S"
chmod 700 "$S"
# agentview names the index after a hash of the OpenCode DB path, so that path must exist as a file.
sudo mkdir -p "$(dirname "$REAL")" /Users/m/.codex /Users/m/.claude
sudo touch "$REAL"
sudo chown -R "$(id -u):$(id -g)" /Users/m
for f in history-search-49ae3dbe0efe6393.db:opencode-index.db \
         codex-history-search-e40aabef3a78e99e.db:codex-index.db \
         claude-history-search-88ccc742ba945d29.db:claude-index.db; do
  dest="${f%%:*}"; src="${f##*:}"
  if [ -f "$B/stage/$src" ]; then mv -f "$B/stage/$src" "$S/$dest"; fi
done
[ -f "$B/stage/hidden-sessions.json" ] && mv -f "$B/stage/hidden-sessions.json" "$S/hidden-sessions.json" && chmod 600 "$S/hidden-sessions.json"
[ -f "$B/stage/opencode-sessions-stub.db" ] && mv -f "$B/stage/opencode-sessions-stub.db" "$B/opencode-sessions-stub.db"
chmod 600 "$S"/*.db 2>/dev/null || true
HERE="$(cd "$(dirname "$0")" && pwd)"
install -m 755 "$HERE/stub-opencode.sh" "$B/bin/opencode"
install -m 755 "$HERE/mock-cli.py" "$B/bin/claude"
install -m 755 "$HERE/mock-cli.py" "$B/bin/codex"
ls -la "$S" "$B" "$B/bin"
