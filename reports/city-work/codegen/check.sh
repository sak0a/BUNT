#!/bin/bash
set -eu
for t in auto gewave32; do
    export RADV_PERFTEST=
    if [ "$t" = gewave32 ];then export RADV_PERFTEST=$t;fi
    python3 -B screen.py "$1" "$2" "$3" "$4" > "geometry-$t.csv"
    python3 -B screen.py "$1" "$2" "$3" "$4" "$5" > "stack-$t.csv"
done
