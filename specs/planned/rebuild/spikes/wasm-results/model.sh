#!/bin/sh
# The model call (examples/model_call.rs) under callgrind: Ir per loop iteration of each guest function, per variant
# and schedule implementation. Usage: model.sh RUNNER MODEL_DIR OUTDIR. MODEL_DIR holds model-rust.wasm (schedule in
# Rust, same module) and model-host.wasm (schedule a host import).
R=$1; M=$2; O=$3; N=100000
mkdir -p "$O"
printf 'variant\tschedule\tacting(g0)\tplain(g2c)\tloop(gnone)\n'
for v in merged-noinline merged-inline merged-winch merged-pulley split; do
  for s in rust host; do
    timeout 600 valgrind --tool=callgrind --collect-atstart=no --toggle-collect='*model_call::measure_*' \
      --callgrind-out-file="$O/model.$v.$s.cg" "$R" "$M/model-$s.wasm" "$v" $N > "$O/model.$v.$s.txt" 2>&1
    row=$(callgrind_annotate --inclusive=yes "$O/model.$v.$s.cg" 2>/dev/null | sed -E 's/ \[.*//; s/\?\?\?://' |
      awk -v n=$N '/model_call::measure_g0$/ {a=$1} /model_call::measure_g2c$/ {b=$1} /model_call::measure_gnone$/ {c=$1}
        END {gsub(",","",a); gsub(",","",b); gsub(",","",c); printf "%.1f\t%.1f\t%.1f", a/n, b/n, c/n}')
    printf '%s\t%s\t%s\n' "$v" "$s" "$row"
  done
done
