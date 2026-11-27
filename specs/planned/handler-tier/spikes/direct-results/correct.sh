#!/usr/bin/env bash
# Correctness: every benchmark on the interpreter and on the translator (the variant of the SIM_DX_* environment),
# comparing stop, self-check, window and total cycles, r0, output, state and SRAM digests. Usage: correct.sh [BENCH...]
set -u
B=${SIM_BENCH:-$HOME/.cache/sim-dev/bench/e33c2fad70ec210c163287ccbaa0ee483fdad1c7bc9496b6a94f045a013956e6}
D=${DBENCH:-target/native/release/examples/dbench}
names=("$@")
[ ${#names[@]} -eq 0 ] && names=(coremark aha-mont64 crc32 cubic edn huffbench matmult-int minver nbody nettle-aes nettle-sha256 nsichneu picojpeg qrduino sglib-combined slre st statemate ud wikisort)
fail=0
for b in "${names[@]}"; do
  ref=$(env -u SIM_DX_SLICE SIM_DX=interp timeout 30 "$D" "$B/$b.elf" | head -1 | sed -E 's/ window_insns [0-9]+//; s/ wall .*//')
  got=$(SIM_DX=direct timeout 30 "$D" "$B/$b.elf" 2>&1)
  line=$(echo "$got" | head -1 | sed -E 's/ window_insns [0-9]+//; s/ wall .*//')
  if [ "$ref" == "$line" ]; then echo "ok   $b"; else echo "FAIL $b"; echo "  ref $ref"; echo "  got $line"; fail=1; fi
  echo "$got" | grep '^stats' | sed 's/^/  /'
done
exit $fail
