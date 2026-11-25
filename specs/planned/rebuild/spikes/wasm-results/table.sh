#!/bin/sh
# The steady-state table from cg.sh's TSVs in DIR: per benchmark, Ir per guest cycle of the window (all) and without
# the install (translation + compile + instantiation) Ir, for interp, winch, cranelift, pulley.
D=$1
printf '%-15s %9s %9s %9s %9s %9s %9s %9s\n' benchmark interp winch winch-x cranelift cl-x pulley pulley-x
for b in $(cut -f1 "$D/interp.tsv"); do
  line=$(for m in interp winch cranelift pulley; do
    awk -v b=$b -v m=$m '$1==b { if (m=="interp") printf "%.1f ", $4/$3; else printf "%.1f %.1f ", $4/$3, ($4-$5)/$3 }' "$D/$m.tsv"
  done)
  printf '%-15s %s\n' "$b" "$line"
done | awk '{printf "%-15s %9s %9s %9s %9s %9s %9s %9s\n", $1,$2,$3,$4,$5,$6,$7,$8}'
