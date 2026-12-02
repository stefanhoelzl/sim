#!/bin/sh
# Spike study code (specs/planned/memory-access/spikes/bench-peripherals.md), never run by ./x: benchport.c on the
# platform layer TARGET of bench/firmware/targets/ (its memory.ld and trigger.c) with this spike's bench_plat.h,
# with tools/bench/build.py's flags. MODE: mmio (the models) or ram (the same loop on RAM).
#   build.sh TARGET N MODE OUT.elf     (from the repository root)
set -eu
TARGET=$1 N=$2 MODE=$3 OUT=$4
HERE=$(cd "$(dirname "$0")" && pwd)
FW=bench/firmware
TRIGGER=
[ -f "$FW/targets/$TARGET/trigger.c" ] && TRIGGER=$FW/targets/$TARGET/trigger.c
RAM=
[ "$MODE" = ram ] && RAM=-DSPIKE_RAM
"$HOME/.cache/sim-dev/bin/arm-none-eabi-gcc" -mcpu=cortex-m33 -mthumb -mfloat-abi=soft -O2 -g -std=gnu11 -Wall \
    -Wextra -Werror -ffreestanding -fno-common -DSPIKE_N="$N"u $RAM -I"$FW/common" -I"$HERE/plat/$TARGET" \
    "$HERE/benchport.c" "$FW/common/bench.c" "$FW/common/startup.c" $TRIGGER \
    -nostartfiles --specs=nano.specs -Wl,--gc-sections -Wl,--no-warn-rwx-segments -L"$FW/common" \
    -T "$FW/targets/$TARGET/memory.ld" -o "$OUT"
