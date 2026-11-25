#!/bin/sh
# Callgrind of the benchmark window (BKPT #1 to #2) for one executor mode over every benchmark.
# Usage: cg.sh ELF_DIR RUNNER MODE OUTDIR. Per benchmark: OUTDIR/MODE.BENCH.cg (the profile), .txt (runner output),
# and one line in OUTDIR/MODE.tsv: benchmark, ok, window cycles, window Ir, Ir inside the ISA's translation (
# its unit's lowering: translate or translate_instruction), inside `compile_handler`, inside `compile_block`.
E=$1; R=$2; M=$3; O=$4
mkdir -p "$O"
: > "$O/$M.tsv"
incl() { callgrind_annotate --inclusive=yes --threshold=100 "$1" 2>/dev/null | grep -m1 "$2" | awk '{print $1}' | tr -d ,; }
for b in ${BENCHES:-coremark aha-mont64 crc32 cubic edn huffbench matmult-int minver nbody nettle-aes nettle-sha256 nsichneu \
         picojpeg qrduino sglib-combined slre st statemate ud wikisort}; do
  SIM_HT=$M timeout 3000 valgrind --tool=callgrind --collect-atstart=no --toggle-collect='*window*' \
    --callgrind-out-file="$O/$M.$b.cg" "$R" "$E/$b.elf" > "$O/$M.$b.txt" 2> "$O/$M.$b.err"
  cyc=$(sed -n 's/.*window_cycles \([0-9]*\).*/\1/p' "$O/$M.$b.txt")
  ok=$(sed -n 's/.* ok \([a-z]*\).*/\1/p' "$O/$M.$b.txt")
  tot=$(callgrind_annotate --inclusive=yes "$O/$M.$b.cg" 2>/dev/null | sed -n 's/^\([0-9,]*\) .*PROGRAM TOTALS.*/\1/p' | tr -d ,)
  rec=$(incl "$O/$M.$b.cg" 'Isa>::translate')
  ch=$(incl "$O/$M.$b.cg" 'compile_handler')
  cb=$(incl "$O/$M.$b.cg" 'compile_block')
  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$b" "$ok" "$cyc" "$tot" "${rec:-0}" "${ch:-0}" "${cb:-0}" >> "$O/$M.tsv"
done
