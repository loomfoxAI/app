#!/usr/bin/env bash
# One launch per app; per-process footprint and top categories at 10 s, 20 s, 40 s.
B="$(cd "$(dirname "$0")" && pwd)"
LF_APP="$B/Loomfox.app/Contents/MacOS/loomfox"; P="$B/orca-profile"
show() { for p in $1; do footprint -p $p 2>/dev/null | awk -v p=$p 'NR==2{print "  " $0} /^ *[0-9.]+ [KMG]B/ && n<4 && $1+0>0 && ($2=="MB"||$2=="GB"){print "     " $0; n++}'; done; }
rm -rf $B/lf-root $B/lf-host; cp -R $B/fixture $B/lf-root
r=$(LOOMFOX_ROOT=$B/lf-root LOOMFOX_HOST_DIR=$B/lf-host $B/firstwin 30 $LF_APP); pid=${r#* }
for t in 10 20 40; do sleep $([ $t = 10 ] && echo 10 || ([ $t = 20 ] && echo 10 || echo 20)); echo "loomfox @${t}s"; show "$pid $(lsof -t $B/lf-host/host.sock 2>/dev/null | grep -v ^$pid$)"; done
for p in $(lsof -t $B/lf-host/host.sock 2>/dev/null); do kill -9 $p; done; kill -9 $pid; rm -rf $B/lf-host
r=$(FIRSTWIN_MATCH=$P $B/firstwin 30 /Applications/Orca.app/Contents/MacOS/Orca --user-data-dir=$P)
for t in 10 20 40; do sleep $([ $t = 10 ] && echo 10 || ([ $t = 20 ] && echo 10 || echo 20)); echo "orca @${t}s"; show "$(pgrep -f $P | tr '\n' ' ')"; done
pkill -9 -f $P
