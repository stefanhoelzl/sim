#!/usr/bin/env bash
# Run 1's Zephyr samples (../README.md, "Run 1"), built in the dev container, where the Zephyr SDK is:
#
#   ./x env specs/planned/memory-access/study/runs/zephyr/build.sh [SAMPLE...]
#
# SAMPLE is echo or periodic (default both). The source is the corpus's pinned Zephyr tree (v4.4.2, west filter
# hal_stm32 and cmsis_6, corpus/build.py's Zephyr recipe) in /cache/src-aside/; the board is mps2/an521/cpu0. Each
# ELF lands at target/memory-access-runs/zephyr/<sample>/zephyr.elf, its build tree is deleted after the copy.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../../../.." && pwd)
out=$root/target/memory-access-runs/zephyr
board=mps2/an521/cpu0
shopt -s nullglob
trees=(/cache/src-aside/zephyr-*/zephyr)
if [ ${#trees[@]} -ne 1 ]; then
    echo "build.sh: ${#trees[@]} Zephyr trees in /cache/src-aside; ./x corpus zephyr fetches one" >&2
    exit 1
fi
export ZEPHYR_BASE=${trees[0]} ZEPHYR_TOOLCHAIN_VARIANT=zephyr CCACHE_DIR=/cache/ccache

samples=("$@")
[ ${#samples[@]} -gt 0 ] || samples=(echo periodic)
for s in "${samples[@]}"; do
    d=$out/$s
    rm -rf "$d"
    mkdir -p "$d"
    timeout 1800 cmake -G Ninja -S "$here/$s" -B "$d/build" -DBOARD=$board >"$d/build.log" 2>&1 \
        || { echo "build.sh: cmake of $s failed (log $d/build.log)" >&2; exit 1; }
    timeout 1800 ninja -C "$d/build" >>"$d/build.log" 2>&1 \
        || { echo "build.sh: ninja of $s failed (log $d/build.log)" >&2; exit 1; }
    cp "$d/build/zephyr/zephyr.elf" "$d/build/zephyr/.config" "$d/"
    rm -rf "$d/build"
    echo "$d/zephyr.elf"
done
