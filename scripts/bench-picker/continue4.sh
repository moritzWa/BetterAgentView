#!/bin/bash
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
collect() {
 local label="$1"
 for f in "$label.json" "perf-$label.log"; do cua sandbox cp "bench-picker2:/home/cua/bench/results/$f" "$HERE/results/$f"; done
 cua sandbox cp "bench-picker2:/home/cua/bench/mem-$label.csv" "$HERE/results/mem-$label.csv"
}
run() {
 local label="$1" mode="$2"
 cua sandbox exec --timeout 0 bench-picker2 -- "python3 ~/bench-picker4/guarded4.py $label python3 ~/bench-picker4/fix4.py --binary /home/cua/bin-fix4-latest/agentview --label $label --mode $mode"
 collect "$label"
}
LIMA_HOME="$HOME/.cua/runtimes/linux/vm/_lima" "$HOME/.cua/runtimes/linux/colima-0.10.3-lima-2.2.0/lima/bin/limactl" shell colima-cua -- sudo sh -c 'sync; echo 3 > /proc/sys/vm/drop_caches'
echo "$(date -u) host-VM cache drop succeeded a2519de-firstkey" >> "$HERE/results/cache4.log"
run fix4-latest-firstkey firstkey
LIMA_HOME="$HOME/.cua/runtimes/linux/vm/_lima" "$HOME/.cua/runtimes/linux/colima-0.10.3-lima-2.2.0/lima/bin/limactl" shell colima-cua -- sudo sh -c 'sync; echo 3 > /proc/sys/vm/drop_caches'
echo "$(date -u) host-VM cache drop succeeded a2519de-cold" >> "$HERE/results/cache4.log"
for pass in cold warm1 warm2; do run "fix4-latest-$pass" full; done
nav_rc=0
cua sandbox exec --timeout 0 bench-picker2 -- 'python3 ~/bench-picker4/guarded4.py latest-navigation python3 ~/bench-picker4/navigation4.py --binary /home/cua/bin-fix4-latest/agentview' > "$HERE/results/navigation-latest4-summary.json" || nav_rc=$?
echo "$nav_rc" > "$HERE/results/navigation-latest4-status.txt"
for f in navigation4-latest-checks.json navigation4-latest.json perf-navigation4-latest.log; do cua sandbox cp "bench-picker2:/home/cua/bench/results/$f" "$HERE/results/$f"; done
for provider in opencode codex claude; do
 case "$provider" in
  opencode) suffix=49ae3dbe0efe6393;prefix= ;;
  codex) suffix=e40aabef3a78e99e;prefix=codex- ;;
  claude) suffix=88ccc742ba945d29;prefix=claude- ;;
 esac
 cua sandbox exec --timeout 0 bench-picker2 -- "AGENTVIEW_BENCH_OLD_DB=/home/cua/.local/state/agentview/${prefix}history-search-$suffix.db AGENTVIEW_BENCH_V2_DB=/home/cua/.local/state/agentview/${prefix}history-search-v2-$suffix.db /home/cua/bin-fix4-latest/agentview-tests bench_picker_final_equivalence --ignored --nocapture" > "$HERE/results/equivalence-latest4-$provider.log"
done

exit "$nav_rc"
