#!/bin/sh
# Compile cost per unit (examples/compile_cost.rs) under callgrind, per mode. Usage: compile.sh ELF RUNNER OUTDIR MODE...
# Prints per mode the inclusive Ir and call count of each xlate/compile/inst instance.
E=$1; R=$2; O=$3; shift 3
mkdir -p "$O"
for m in "$@"; do
  timeout 3000 valgrind --tool=callgrind --collect-atstart=no --toggle-collect='*compile_cost::bucket*' \
    --toggle-collect='*compile_cost::batch*' --callgrind-out-file="$O/compile.$m.cg" "$R" "$E" "$m" > "$O/compile.$m.txt" 2>&1
  echo "== $m"
  grep -E '^(bucket|all)' "$O/compile.$m.txt"
  callgrind_annotate --inclusive=yes --threshold=100 "$O/compile.$m.cg" 2>/dev/null \
    | grep -E 'compile_cost::(xlate|compile|inst|bucket|batch)::<' | sed -E 's/ \[.*//; s/\?\?\?://'
done
