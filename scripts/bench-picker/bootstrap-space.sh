#!/bin/bash
# HOST side. Rebuilds the fix-benchmark Space from nothing (needed after the Space is OOM-stopped: a
# restart gives a fresh, empty filesystem). Stages the real indices (8 GB upload), installs tmux and
# sqlite3, uploads both source trees (fix: ~/agentview, baseline: ~/agentview-base) and builds them into
# ~/bin-fix/agentview and ~/bin-base/agentview.
#   bootstrap-space.sh [space-name] [fix-worktree] [baseline-worktree]
set -euo pipefail
NAME="${1:-bench-picker2}"; FIX="${2:-$HOME/Code/agentview-bench-fix}"; BASE="${3:-$HOME/Code/agentview-bench-base2}"
T="${TMPDIR:-/tmp}"
"$FIX/scripts/bench-picker/stage-from-mac.sh" "local:$NAME"
cua sandbox exec --timeout 0 "$NAME" -- 'sudo apt-get update >/dev/null 2>&1; sudo apt-get install -y tmux sqlite3 >/dev/null 2>&1; which tmux sqlite3'
for w in fix base; do
  d="$FIX"; [ $w = base ] && d="$BASE"
  tar --no-xattrs --exclude=./target --exclude=./.git --exclude='*/node_modules' --exclude=__pycache__ --exclude=results -czf "$T/src-$w.tgz" -C "$d" .
  cua sandbox cp "$T/src-$w.tgz" "$NAME:/home/cua/src-$w.tgz" >/dev/null
done
tar --no-xattrs --exclude=__pycache__ --exclude=results -czf "$T/bp.tgz" -C "$FIX/scripts" bench-picker
cua sandbox cp "$T/bp.tgz" "$NAME:/home/cua/bp.tgz" >/dev/null
cua sandbox exec "$NAME" -- 'cd ~ && tar xzf bp.tgz && sh ~/bench-picker/space-setup.sh >/dev/null; mkdir -p ~/agentview ~/agentview-base ~/bench/pristine ~/bin-fix ~/bin-base; tar xzf src-fix.tgz -C ~/agentview; tar xzf src-base.tgz -C ~/agentview-base; rm -f src-*.tgz bp.tgz'
cua sandbox exec --timeout 0 "$NAME" -- bash -c 'export CARGO_TARGET_DIR=$HOME/target; cd ~/agentview && nice cargo build --release --bin agentview 2>&1 | tail -1 && cp $CARGO_TARGET_DIR/release/agentview ~/bin-fix/agentview && T=$(nice cargo test --release --lib --no-run --message-format=json 2>/dev/null | python3 -c "import sys,json; print([json.loads(l)[\"executable\"] for l in sys.stdin if l.startswith(\"{\") and json.loads(l).get(\"executable\") and json.loads(l)[\"target\"][\"name\"]==\"betteragentview\" and json.loads(l)[\"profile\"][\"test\"]][-1])") && cp $T ~/bin-fix/agentview-tests; cd ~/agentview-base && nice cargo build --release --bin agentview 2>&1 | tail -1 && cp $CARGO_TARGET_DIR/release/agentview ~/bin-base/agentview; rm -rf $CARGO_TARGET_DIR ~/agentview/target ~/agentview-base/target ~/.cargo/registry; ls -la ~/bin-fix ~/bin-base'
# Memory note: gVisor keeps every file it has read or written in the sandbox memory, and the Space is
# OOM-stopped (filesystem lost) when that passes its limit. So the 3-4 GB of build output is deleted above.
# first-run onboarding question: answer "skip" once
cua sandbox exec "$NAME" -- bash -c 'B=$HOME/bench; tmux kill-server 2>/dev/null; tmux -f /dev/null new-session -d -s ob -x 160 -y 50 -e AGENTVIEW_PERF_LOG=$B/perf-ob.log -e CODEX_HOME=/Users/m/.codex -e CLAUDE_CONFIG_DIR=/Users/m/.claude -e PATH=$B/bin:$PATH "$HOME/bin-base/agentview --opencode-bin $B/bin/opencode --claude-bin $B/bin/claude --codex-bin $B/bin/codex --include-external --include-interactive --history-limit 1 --theme dark"; sleep 6; tmux send-keys -t ob s Enter; sleep 5; tmux kill-server; pkill -x agentview; cat ~/.local/state/agentview/onboarding.json'
echo bootstrapped "$NAME"
