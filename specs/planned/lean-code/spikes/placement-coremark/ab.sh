#!/bin/sh
# ab.sh SET ROUNDS BENCH RUNNERS...: abv.py with the extra events of SET, into ab/SET.json
set -eu
S=$(dirname "$(readlink -f "$0")"); SET=$1; R=$2; B=$3; shift 3
case $SET in
  ic*) X=icmiss:10000188E,ocmiss:20000048F ;;
  br*) X=brmiss:C3,btb2:8B ;;
  rs*) X=resync:96,deredir:91 ;;
  tlb*) X=itlb1:84,itlb2:F85 ;;
esac
mkdir -p "$S/ab"
EXTRA=$X uv run --no-project python -I "$S/tools/abv.py" "$S/ab/$SET.json" --bench "$B" --rounds "$R" "$@" > "$S/ab/$SET.log" 2>&1
