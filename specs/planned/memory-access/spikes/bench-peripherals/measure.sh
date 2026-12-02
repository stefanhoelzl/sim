#!/bin/sh
# Spike study code (specs/planned/memory-access/spikes/bench-peripherals.md), never run by ./x: the report's runs,
# from the repository root, with SCRATCH holding qemu-install/ (qemu/build.sh) and unicorn/run (the report's cc
# command). Per competitor and mode, a small and a large N (rounds of 5 accesses), 5 runs each, one run at a time.
#   measure.sh SCRATCH
set -eu
S=$1
P=specs/planned/memory-access/spikes/bench-peripherals
mkdir -p "$S/elf" "$S/runs"
# competitor, extra argument, platform layer, mode, small N, large N
while read -r sim extra target mode small large; do
    for n in "$small" "$large"; do
        elf=$S/elf/$target-$mode-$n.elf
        "$P/firmware/build.sh" "$target" "$n" "$mode" "$elf"
        [ "$extra" = - ] && extra=
        timeout 1800 uv run --no-project python -I "$P/run.py" "$sim" "$mode" "$elf" "$S/runs/$n" --runs 5 \
            --qemu "$S/qemu-install/bin/qemu-system-arm" --unicorn "$S/unicorn/run" $extra | tee -a "$S/results.jsonl"
    done
done <<EOF
qemu - qemu-an505 mmio 200000 2000000
qemu --lockless qemu-an505 mmio 200000 2000000
qemu - qemu-an505 ram 2000000 20000000
qemu-icount - qemu-an505 mmio 200000 2000000
qemu-icount - qemu-an505 ram 2000000 20000000
renode - renode-l552 mmio 20000 200000
renode - renode-l552 ram 200000 2000000
unicorn - unicorn mmio 300000 3000000
unicorn - unicorn ram 300000 3000000
EOF
