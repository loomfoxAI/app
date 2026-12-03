#!/usr/bin/env bash
# CPU benchmark: CPU seconds used in the first 60 s (launch), and average CPU % from 60 s to 120 s (idle).
# Usage: cpu.sh <runs>   (run 0 is a warm-up). Same isolation as bench.sh.
set -uo pipefail
B="$(cd "$(dirname "$0")" && pwd)"
RUNS=${1:-5}
LF_APP="$B/Loomfox.app/Contents/MacOS/loomfox"; ORCA_PROFILE="$B/orca-profile"
LF_ROOT="$B/lf-root"; LF_HOST="$B/lf-host"; OUT="$B/cpu.csv"
echo "app,run,launch_cpu_s,idle_cpu_pct,top_idle_process" > "$OUT"

cpu_s() { # total CPU seconds over pids; ps time is [dd-][hh:]mm:ss.cc
  ps -o time= -p "$(echo "$@" | tr ' ' ',')" 2>/dev/null | awk '{n=split($1,a,/[:-]/); s=0; m=1; for(i=n;i>=1;i--){s+=a[i]*m; m*=(i==n?60:(i==n-1?60:24))} t+=s} END{printf "%.2f", t}'
}
per_proc() { for p in $@; do printf "%s %s\n" "$(cpu_s $p)" "$(ps -o comm= -p $p | sed 's#.*/##')"; done; }
measure() { # app pids-command
  local app=$1 i=$2 get=$3 pids a b top
  sleep 60; pids=$(eval "$get"); a=$(cpu_s $pids); per_proc $pids > "$B/.p1"
  sleep 60; pids=$(eval "$get"); b=$(cpu_s $pids); per_proc $pids > "$B/.p2"
  top=$(paste -d' ' "$B/.p1" "$B/.p2" 2>/dev/null | awk '{d=$3-$1; if(d>m){m=d; $1=$2=$3=""; n=$0}} END{gsub(/^ +/,"",n); print n}')
  echo "$app,$i,$a,$(echo "scale=2; ($b-$a)*100/60" | bc),$top" >> "$OUT"
}
stop_orca() { pkill -9 -f "$ORCA_PROFILE" 2>/dev/null; sleep 2; }
stop_lf() { [ -S "$LF_HOST/host.sock" ] && for p in $(lsof -t "$LF_HOST/host.sock" 2>/dev/null); do kill -9 $p; done
  pkill -9 -f "$LF_APP" 2>/dev/null; sleep 2; rm -rf "$LF_HOST"; }

stop_orca; stop_lf
for i in $(seq 0 "$RUNS"); do
  rm -rf "$LF_ROOT"; cp -R "$B/fixture" "$LF_ROOT"
  LOOMFOX_ROOT="$LF_ROOT" LOOMFOX_HOST_DIR="$LF_HOST" "$LF_APP" >/dev/null 2>&1 & LP=$!
  measure loomfox $i "echo $LP \$(lsof -t $LF_HOST/host.sock 2>/dev/null | grep -v ^$LP\$)"; stop_lf
  /Applications/Orca.app/Contents/MacOS/Orca --user-data-dir="$ORCA_PROFILE" >/dev/null 2>&1 &
  measure orca $i "pgrep -f $ORCA_PROFILE | tr '\n' ' '"; stop_orca
done
cat "$OUT"
