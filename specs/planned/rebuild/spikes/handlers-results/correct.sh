#!/bin/sh
# Every benchmark of the gate build under each executor: the stop, self-check, cycles, and state and memory digests.
# Usage: correct.sh ELF_DIR RUNNER MODE... (SIM_HT_COUNT=1 in the environment also counts guest instructions).
E=$1; R=$2; shift 2
for b in coremark aha-mont64 crc32 cubic edn huffbench matmult-int minver nbody nettle-aes nettle-sha256 nsichneu \
         picojpeg qrduino sglib-combined slre st statemate ud wikisort; do
  for m in "$@"; do
    printf '%s %s ' "$b" "$m"
    SIM_HT=$m timeout 600 "$R" "$E/$b.elf" 2>&1 | tr '\n' ' '
    echo
  done
done
