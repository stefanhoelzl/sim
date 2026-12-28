#!/bin/bash
# km.sh OUT TAG... : the ten kernels and the mix, all tags in one pool
O=$1; shift; S=$(pwd); export S
one() { T=${1%%/*}; E=${1#*/}; d=$S/cg/$T/$E; mkdir -p $d; cd $d; valgrind -q --tool=callgrind --smc-check=all "--toggle-collect=*profile::window*" --callgrind-out-file=cg $S/bin/$T $S/elfs/$E.elf map > log 2>&1; echo "$T $E $(grep -m1 -E '^(summary|totals):' cg | awk '{print $2}')"; }
export -f one
for e in $K; do for t in "$@"; do echo $t/$e; done; done | xargs -P ${P:-12} -I{} bash -c 'one {}' >> $O
echo done >> $O
