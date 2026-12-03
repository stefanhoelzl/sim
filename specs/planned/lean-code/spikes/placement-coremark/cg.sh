#!/bin/sh
# cg.sh NAME RUNNER [SHIFT]: callgrind of coremark's gate window (setarch -R), the annotation, into cg/NAME/
set -eu
S=$(dirname "$(readlink -f "$0")"); N=$1; R=$2; SH=${3:-0}
ELF=$HOME/.cache/sim-dev/bench/d76b99aa21343063f899b2af1cf80c89756943322957264287b3a308c6b5c2ab/coremark.elf
W="$S/cg/$N"; rm -rf "$W"; mkdir -p "$W"; cd "$W"
SIM_SHIFT=$SH timeout 3600 setarch -R valgrind -q --tool=callgrind --smc-check=all --dump-instr=yes --collect-jumps=yes \
  --toggle-collect='*profile::window*' --callgrind-out-file=callgrind.out "$R" "$ELF" map > out.txt 2> err.txt
tail -1 out.txt
callgrind_annotate --inclusive=yes callgrind.out > incl.txt
callgrind_annotate callgrind.out > excl.txt
