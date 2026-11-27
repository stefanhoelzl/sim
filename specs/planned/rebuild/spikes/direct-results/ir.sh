#!/usr/bin/env bash
# Host instructions of the benchmark window (BKPT #1 to #2) under callgrind, one line per benchmark:
# `name window_cycles Ir`. The executor and variant come from the environment (SIM_DX, SIM_DX_*).
# Usage: ir.sh OUTDIR [BENCH...]; runs up to $JOBS (default 8) at once; callgrind files in OUTDIR.
set -u
B=${SIM_BENCH:-$HOME/.cache/sim-dev/bench/e33c2fad70ec210c163287ccbaa0ee483fdad1c7bc9496b6a94f045a013956e6}
D=${DBENCH:-target/native/release/examples/dbench}
out=$1
shift
mkdir -p "$out"
names=("$@")
[ ${#names[@]} -eq 0 ] && names=(coremark aha-mont64 crc32 cubic edn huffbench matmult-int minver nbody nettle-aes nettle-sha256 nsichneu picojpeg qrduino sglib-combined slre st statemate ud wikisort)
run() {
  local b=$1
  timeout 900 valgrind --tool=callgrind --toggle-collect='*window*' --callgrind-out-file="$out/$b.cg" \
    "$D" "$B/$b.elf" > "$out/$b.out" 2> "$out/$b.err"
  local ir cyc
  ir=$(grep -E '^(summary|totals):' "$out/$b.cg" | head -1 | awk '{print $2}')
  cyc=$(grep -o 'window_cycles [0-9]*' "$out/$b.out" | awk '{print $2}')
  echo "$b $cyc $ir"
}
export -f run
export out B D
printf '%s\n' "${names[@]}" | xargs -P "${JOBS:-8}" -I{} bash -c 'run {}' | sort
