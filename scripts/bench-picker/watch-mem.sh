#!/bin/sh
# Runs INSIDE the Space. Logs container memory and the app's RSS once a second to ~/bench/mem-<label>.csv and kills the
# app (instead of letting the Space be OOM-stopped, which wipes its filesystem) when used memory passes LIMIT_MB.
LABEL="$1"; LIMIT_MB="${2:-14000}"; MAX_SECONDS="${3:-1800}"
started=$(date +%s)
OUT="$HOME/bench/mem-$LABEL.csv"
echo "t_ms,used_mb,cached_mb,app_rss_mb,app_pid" > "$OUT"
while [ $(( $(date +%s) - started )) -lt "$MAX_SECONDS" ]; do
  used=$(awk '/MemTotal/{t=$2} /MemAvailable/{a=$2} END{print int((t-a)/1024)}' /proc/meminfo)
  cached=$(awk '/^Cached/{print int($2/1024)}' /proc/meminfo)
  pid=$(pgrep -x agentview | head -1)
  rss=0; [ -n "$pid" ] && rss=$(awk '/VmRSS/{print int($2/1024)}' /proc/$pid/status 2>/dev/null)
  echo "$(date +%s%3N),$used,$cached,${rss:-0},$pid" >> "$OUT"
  if [ "$used" -gt "$LIMIT_MB" ]; then echo "$(date +%s%3N),KILL,$used" >> "$OUT"; pkill -9 -x agentview; exit 70; fi
  n=$((${n:-0}+1)); [ $((n % 10)) -eq 0 ] && { echo "== $(date +%s%3N) used=$used"; ps -eo rss,comm --sort=-rss | head -5; } >> "$HOME/bench/top-$LABEL.txt"
  sleep 1
done

echo "memory monitor deadline reached" >&2
pkill -TERM -x agentview 2>/dev/null || true
exit 124
