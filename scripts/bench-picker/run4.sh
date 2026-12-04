#!/bin/bash
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$HERE/results"
collect() {
 local label="$1"
 for f in "$label.json" "perf-$label.log"; do cua sandbox cp "bench-picker2:/home/cua/bench/results/$f" "$HERE/results/$f"; done
 cua sandbox cp "bench-picker2:/home/cua/bench/mem-$label.csv" "$HERE/results/mem-$label.csv"
}
cold() {
 LIMA_HOME="$HOME/.cua/runtimes/linux/vm/_lima" "$HOME/.cua/runtimes/linux/colima-0.10.3-lima-2.2.0/lima/bin/limactl" shell colima-cua -- sudo sh -c 'sync; echo 3 > /proc/sys/vm/drop_caches'
 echo "$(date -u) host-VM cache drop succeeded $1" >> "$HERE/results/cache4.log"
}
run() {
 local label="$1" bin="$2" mode="$3"
 cua sandbox exec --timeout 0 bench-picker2 -- "python3 ~/bench-picker4/guarded4.py $label python3 ~/bench-picker4/fix4.py --binary $bin --label $label --mode $mode"
 collect "$label"
}
case "${1:-post}" in
 smoke)
  run fix4-smoke /home/cua/bin-fix4/agentview firstkey
  cua sandbox exec --timeout 0 bench-picker2 -- "python3 ~/bench-picker4/guarded4.py navigation4 python3 ~/bench-picker4/navigation_next.py --binary /home/cua/bin-fix4/agentview > /home/cua/bench/results/navigation4.json"
  cua sandbox cp bench-picker2:/home/cua/bench/results/navigation4.json "$HERE/results/navigation4.json"
  cua sandbox cp bench-picker2:/home/cua/bench/perf-next-navigation.log "$HERE/results/perf-navigation4.log"
  ;;
 post)
  for variant in main4 fix4; do
   cold "$variant-firstkey"
   run "$variant-firstkey" "/home/cua/bin-$variant/agentview" firstkey
   cold "$variant-cold"
   for pass in cold warm1 warm2; do run "$variant-$pass" "/home/cua/bin-$variant/agentview" full; done
  done
  ;;
 migration)
  # The sole old-index files remain untouched. Remove only their derived v2 in this isolated Space.
  cua sandbox exec bench-picker2 -- 'sh ~/bench-picker4/reset-state.sh >/dev/null'
  run fix4-migration /home/cua/bin-fix4/agentview migration
  ;;
esac
