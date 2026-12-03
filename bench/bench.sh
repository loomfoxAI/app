#!/usr/bin/env bash
# Launch-time and memory benchmark: Loomfox vs Orca, each in an isolated profile.
# Usage: bench.sh <runs>   (the first run of each app is a warm-up and is dropped)
set -uo pipefail
B="$(cd "$(dirname "$0")" && pwd)"
RUNS=${1:-6}
LF_APP="$B/Loomfox.app/Contents/MacOS/loomfox"
ORCA_APP=/Applications/Orca.app/Contents/MacOS/Orca
ORCA_PROFILE="$B/orca-profile"
LF_ROOT="$B/lf-root"
LF_HOST="$B/lf-host"
SAMPLE_AT=60
OUT="$B/results.csv"
echo "app,run,first_window_ms,footprint_mb,processes" > "$OUT"

footprint_mb() { # sum of phys_footprint over pids, in MB
  local total=0 kb
  for p in "$@"; do
    kb=$(footprint -p "$p" 2>/dev/null | awk '/Footprint:/{v=$(NF-5); u=$(NF-4); if(u=="MB")v*=1024; if(u=="GB")v*=1048576; print int(v); exit}')
    total=$((total + ${kb:-0}))
  done
  echo "scale=1; $total/1024" | bc
}

stop_orca() { pkill -9 -f "$ORCA_PROFILE" 2>/dev/null; sleep 2; }
stop_lf() {
  [ -S "$LF_HOST/host.sock" ] && for p in $(lsof -t "$LF_HOST/host.sock" 2>/dev/null); do kill -9 "$p"; done
  pkill -9 -f "$LF_APP" 2>/dev/null; sleep 2; rm -rf "$LF_HOST"
}

run_orca() {
  local i=$1 r ms pid pids
  r=$(FIRSTWIN_MATCH="$ORCA_PROFILE" "$B/firstwin" 30 "$ORCA_APP" "--user-data-dir=$ORCA_PROFILE")
  ms=${r% *}; sleep "$SAMPLE_AT"
  pids=$(pgrep -f "$ORCA_PROFILE" | tr '\n' ' ')
  echo "orca,$i,$ms,$(footprint_mb $pids),$(echo $pids | wc -w | tr -d ' ')" >> "$OUT"
  stop_orca
}

run_lf() {
  local i=$1 r ms pid pids
  rm -rf "$LF_ROOT"; cp -R "$B/fixture" "$LF_ROOT"
  r=$(LOOMFOX_ROOT="$LF_ROOT" LOOMFOX_HOST_DIR="$LF_HOST" "$B/firstwin" 30 "$LF_APP")
  ms=${r% *}; pid=${r#* }; sleep "$SAMPLE_AT"
  pids="$pid $(lsof -t "$LF_HOST/host.sock" 2>/dev/null | grep -v "^$pid$" | tr '\n' ' ')"
  echo "loomfox,$i,$ms,$(footprint_mb $pids),$(echo $pids | wc -w | tr -d ' ')" >> "$OUT"
  stop_lf
}

stop_orca; stop_lf
for i in $(seq 0 "$RUNS"); do run_lf "$i"; run_orca "$i"; done
cat "$OUT"
