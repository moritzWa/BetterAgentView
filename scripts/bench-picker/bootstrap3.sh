#!/bin/bash
# HOST. Rebuild the Space after an OOM stop (its filesystem is lost): stage real indices, install tmux/sqlite3,
# upload bench scripts + the fix3 source, build ~/bin-fix3/{agentview,agentview-tests}, answer the onboarding once.
#   bootstrap3.sh [space] [fix3-worktree]
set -euo pipefail
NAME="${1:-bench-picker2}"; FIX="${2:-$HOME/Code/agentview-bench-fix3}"; T="${TMPDIR:-/tmp}"
"$FIX/scripts/bench-picker/stage-from-mac.sh" "local:$NAME"
cua sandbox exec --timeout 0 "$NAME" -- 'sudo apt-get update >/dev/null 2>&1; sudo apt-get install -y tmux sqlite3 >/dev/null 2>&1; which tmux sqlite3'
tar --no-xattrs --exclude=./target --exclude=./.git --exclude='*/node_modules' --exclude=__pycache__ --exclude=results -czf "$T/src-fix3.tgz" -C "$FIX" .
tar --no-xattrs --exclude=__pycache__ --exclude=results -czf "$T/bp3.tgz" -C "$FIX/scripts" bench-picker
cua sandbox cp "$T/src-fix3.tgz" "$NAME:/home/cua/src-fix3.tgz" >/dev/null
cua sandbox cp "$T/bp3.tgz" "$NAME:/home/cua/bp3.tgz" >/dev/null
cua sandbox exec "$NAME" -- 'cd ~ && tar xzf bp3.tgz && sh ~/bench-picker/space-setup.sh >/dev/null; mkdir -p agentview3 bin-fix3 bench/pristine; tar xzf src-fix3.tgz -C agentview3; rm -f src-fix3.tgz bp3.tgz'
cua sandbox exec --timeout 0 "$NAME" -- bash -c 'export CARGO_TARGET_DIR=$HOME/target; cd ~/agentview3 && nice cargo build --release --bin agentview 2>&1 | tail -1 && cp $CARGO_TARGET_DIR/release/agentview ~/bin-fix3/agentview; nice cargo test --release --lib --no-run 2>&1 | tail -1; T=$(ls -t $CARGO_TARGET_DIR/release/deps/agentview-* | grep -v "\\.d$" | head -1); cp $T ~/bin-fix3/agentview-tests; rm -rf $CARGO_TARGET_DIR ~/.cargo/registry ~/agentview3/target; ls -la ~/bin-fix3; free -m | head -2'
cua sandbox exec "$NAME" -- bash -c 'B=$HOME/bench; tmux kill-server 2>/dev/null; tmux -f /dev/null new-session -d -s ob -x 160 -y 50 -e AGENTVIEW_PERF_LOG=$B/perf-ob.log -e CODEX_HOME=/Users/m/.codex -e CLAUDE_CONFIG_DIR=/Users/m/.claude -e PATH=$B/bin:$PATH "$HOME/bin-fix3/agentview --opencode-bin $B/bin/opencode --claude-bin $B/bin/claude --codex-bin $B/bin/codex --include-external --include-interactive --history-limit 1 --theme dark"; sleep 6; tmux send-keys -t ob s Enter; sleep 5; tmux kill-server; pkill -x agentview; cat ~/.local/state/agentview/onboarding.json'
echo bootstrapped "$NAME"
