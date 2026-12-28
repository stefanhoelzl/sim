#!/bin/bash
# runall.sh TAG: each dmabench ELF on bin/TAG: its output, cycles, flushes
S=$(cd $(dirname $0); pwd)
for k in copy message-irq message-poll ring-in ring-out periph list 2d-poll 2d-irq head; do d=$S/w/$1/$k; mkdir -p $d; cd $d; rm -f out.bin; timeout 120 $S/bin/$1 $S/elfs/dmabench-$k.elf map > log 2>&1; echo "$k $(tr -d '\0' < out.bin 2>/dev/null | tr '\n' ' ') want $(grep "^dmabench-$k " $S/base/bench/firmware/dmabench/expected.txt | cut -d' ' -f3) $(tr '\n' ' ' < log)"; done
