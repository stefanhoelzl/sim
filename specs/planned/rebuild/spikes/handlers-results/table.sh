#!/bin/sh
# The steady-state table from cg.sh's TSVs in DIR and count.txt (guest instructions per window): per benchmark, Ir
# per guest cycle and per guest instruction of the window for interp, handlers, blocks; the window's record Ir share.
D=$1; C=$2
printf '%-15s %8s %8s %8s %8s %8s %8s | %8s %8s %8s %8s\n' benchmark cycles insns interp/c handl/c block/c blk-x/c interp/i handl/i block/i blk-x/i
for b in $(cut -f1 "$D/interp.tsv"); do
  ins=$(awk -v b=$b '$1==b && $2=="handlers" {for(i=1;i<=NF;i++) if($i=="window_insns") print $(i+1)}' "$C")
  awk -v b=$b -v n=$ins -F'\t' '
    FILENAME ~ /interp/ && $1==b { cyc=$3; it=$4 }
    FILENAME ~ /handlers/ && $1==b { h=$4; hx=$4-$5-$6 }
    FILENAME ~ /blocks/ && $1==b { k=$4; kx=$4-$5-$7 }
    END { printf "%-15s %7.2fM %7.2fM %8.1f %8.1f %8.1f %8.1f | %8.1f %8.1f %8.1f %8.1f\n", b, cyc/1e6, n/1e6, it/cyc, h/cyc, k/cyc, kx/cyc, it/n, h/n, k/n, kx/n }
  ' "$D/interp.tsv" "$D/handlers.tsv" "$D/blocks.tsv"
done
