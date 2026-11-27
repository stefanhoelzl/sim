#!/usr/bin/env bash
# window.sh CGDIR IRFILE: per benchmark, window cycles, guest instructions (counts.txt), total Ir, Ir in the compiler
# (inclusive DirectExecutor::block), in the interpreter steps, and the interpreter's window Ir (ir-interp.txt).
R=$(dirname "$0")
for b in $(awk '{print $1}' "$2"); do
  cg=$1/$b.cg
  tot=$(grep -E '^(summary|totals):' "$cg" | head -1 | awk '{print $2}')
  ann=$(callgrind_annotate --inclusive=yes "$cg" 2>/dev/null)
  comp=$(echo "$ann" | grep -m1 "DirectExecutor>::block \[" | awk '{print $1}' | tr -d ,)
  step=$(echo "$ann" | grep -m1 "DirectExecutor>::step \[" | awk '{print $1}' | tr -d ,)
  cyc=$(awk -v b="$b" '$1==b{print $2}' "$2")
  ins=$(awk -v b="$b" '$1=="a" && $2==b{print $4}' "$R/counts.txt")
  itot=$(awk -v b="$b" '$1==b{print $3}' "$R/ir-interp.txt")
  echo "$b $cyc $ins $tot ${comp:-0} ${step:-0} $itot"
done
