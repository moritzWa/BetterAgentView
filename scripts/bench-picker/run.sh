#!/bin/bash
# HOST side, one command: ./scripts/bench-picker/run.sh [--build] [--label NAME] [space]
#   --build   rebuild agentview in the Space from this worktree first (release)
#   --label   result prefix (default: baseline)
#   --repeats N   repeats per pass (default 2)
# Wrap in the host queue:  python3 ~/.claude/scripts/heavy-job.py --wait -- ./scripts/bench-picker/run.sh ...
# Runs a cold pass (page caches dropped in the container engine VM first) and two warm passes,
# then copies results/*.json and perf logs back into scripts/bench-picker/results/.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../.." && pwd)"
BUILD=0; LABEL=baseline; SPACE=local:bench-picker; REPEATS=2
while [ $# -gt 0 ]; do
  case "$1" in --build) BUILD=1;; --label) LABEL="$2"; shift;; --repeats) REPEATS="$2"; shift;; *) SPACE="$1";; esac; shift
done
NAME="${SPACE#local:}"
TMP="${TMPDIR:-/tmp}"
tar --no-xattrs -czf "$TMP/bench-picker.tgz" -C "$REPO/scripts" bench-picker 2>/dev/null
cua sandbox cp "$TMP/bench-picker.tgz" "$SPACE:/home/cua/bench-picker.tgz" >/dev/null
cua sandbox exec "$NAME" -- 'cd ~ && tar xzf bench-picker.tgz 2>/dev/null; sh ~/bench-picker/space-setup.sh >/dev/null'
if [ "$BUILD" = 1 ]; then
  tar --no-xattrs --exclude=./target --exclude=./target-msrv --exclude=./.git --exclude='*/node_modules' -czf "$TMP/agentview-src.tgz" -C "$REPO" . 2>/dev/null
  cua sandbox cp "$TMP/agentview-src.tgz" "$SPACE:/home/cua/agentview-src.tgz" >/dev/null
  cua sandbox exec "$NAME" -- 'mkdir -p ~/agentview && cd ~/agentview && find . -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} + ; tar xzf ../agentview-src.tgz 2>/dev/null; true'
  cua sandbox exec --timeout 0 "$NAME" -- 'cd ~/agentview && nice cargo build --release --bin agentview 2>&1 | tail -3'
fi
# Cold: drop the Linux page cache of the VM that hosts the Space containers, then run once.
LIMA_HOME="$HOME/.cua/runtimes/linux/vm/_lima" "$HOME/.cua/runtimes/linux/colima-0.10.3-lima-2.2.0/lima/bin/limactl" \
  shell colima-cua -- sudo sh -c 'sync; echo 3 > /proc/sys/vm/drop_caches' || echo "warning: could not drop VM caches"
cua sandbox exec "$NAME" -- 'sync; echo 3 | sudo tee /proc/sys/vm/drop_caches >/dev/null 2>&1; true'
for pass in cold warm1 warm2; do
  cua sandbox exec --timeout 0 "$NAME" -- "python3 ~/bench-picker/bench.py --label $LABEL-$pass --repeats $REPEATS"
done
mkdir -p "$HERE/results"
for pass in cold warm1 warm2; do
  for f in "$LABEL-$pass.json" "perf-$LABEL-$pass.log"; do cua sandbox cp "$SPACE:/home/cua/bench/results/$f" "$HERE/results/$f" >/dev/null; done
done
echo "results in $HERE/results"
