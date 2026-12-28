#!/bin/bash
# cg.sh TAG ELF...: the window's host instructions of each ELF on bin/TAG, one line each: "TAG ELF Ir"
S=$(cd $(dirname $0); pwd); T=$1; shift
one() { d=$S/cg/$T/$1; mkdir -p $d; cd $d; valgrind -q --tool=callgrind --smc-check=all "--toggle-collect=*profile::window*" --callgrind-out-file=cg $S/bin/$T $S/elfs/$1.elf map > log 2>&1; echo "$T $1 $(grep -m1 -E '^(summary|totals):' cg | awk '{print $2}')"; }
export -f one; export S T; printf '%s\n' "$@" | xargs -P 8 -I{} bash -c 'one {}' | sort
