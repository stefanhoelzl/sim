#!/bin/sh
# Compile cost over a whole run (callgrind from the start): per benchmark and tier, the inclusive Ir of the ISA's translation (the lowering of
# a new record's instruction or unit), `compile_handler`, `compile_block`, and the run's stats line.
# Usage: cost.sh ELF_DIR RUNNER OUTDIR BENCH...
E=$1; R=$2; O=$3; shift 3
mkdir -p "$O"
incl() { callgrind_annotate --inclusive=yes --threshold=100 "$1" 2>/dev/null | grep -m1 "$2" | awk '{print $1}' | tr -d ,; }
for b in "$@"; do
  for m in handlers blocks; do
    SIM_HT=$m timeout 3000 valgrind --tool=callgrind --callgrind-out-file="$O/$m.$b.cg" "$R" "$E/$b.elf" \
      > "$O/$m.$b.txt" 2> "$O/$m.$b.err"
    printf '%s\t%s\ttranslate %s\tcompile_handler %s\tcompile_block %s\t%s\n' "$b" "$m" \
      "$(incl "$O/$m.$b.cg" 'Isa>::translate')" "$(incl "$O/$m.$b.cg" 'compile_handler')" \
      "$(incl "$O/$m.$b.cg" 'compile_block')" "$(grep stats "$O/$m.$b.txt")"
  done
done
