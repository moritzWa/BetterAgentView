#!/bin/bash
# HOST side. Cold pass (VM page cache dropped) + two warm passes of the picker harness with a binary that is
# already built in the Space. No upload, no build.
#   run-passes.sh LABEL BINARY (--keep-v2 | --reset) [repeats]
#   --reset    delete every v2 index file first (old-schema indices only: what main reads)
#   --keep-v2  leave the v2 files a previous migration built (what the fix reads)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
LABEL="$1"; BIN="$2"; MODE="$3"; REPEATS="${4:-2}"
NAME="${BENCH_SPACE:-bench-picker2}"
if [ "$MODE" = "--reset" ]; then cua sandbox exec "$NAME" -- 'sh ~/bench-picker/reset-state.sh >/dev/null'; else cua sandbox exec "$NAME" -- 'sh ~/bench-picker/reset-state.sh --keep-v2'; fi
cua sandbox exec "$NAME" -- 'ls ~/.local/state/agentview | grep -i search'
LIMA_HOME="$HOME/.cua/runtimes/linux/vm/_lima" "$HOME/.cua/runtimes/linux/colima-0.10.3-lima-2.2.0/lima/bin/limactl" \
  shell colima-cua -- sudo sh -c 'sync; echo 3 > /proc/sys/vm/drop_caches' || echo "warning: could not drop VM caches"
for pass in cold warm1 warm2; do
  cua sandbox exec "$NAME" -- 'sync; echo 3 | sudo tee /proc/sys/vm/drop_caches >/dev/null 2>&1; free -m | head -2' || true
  cua sandbox exec --timeout 0 "$NAME" -- "python3 ~/bench-picker/bench.py --binary $BIN --label $LABEL-$pass --repeats $REPEATS | tail -40"
done
mkdir -p "$HERE/results"
for pass in cold warm1 warm2; do
  for f in "$LABEL-$pass.json" "perf-$LABEL-$pass.log" "perf-$LABEL-$pass.log.1"; do cua sandbox cp "$NAME:/home/cua/bench/results/$f" "$HERE/results/$f" >/dev/null 2>&1 || true; done
done
echo "results in $HERE/results"
