#!/usr/bin/env bash
# Question (c): debug test builds of sim and sim-engine from a clean target dir, tree and table interleaved, three each.
# Usage: buildtime.sh TREE_SRC TABLE_SRC OUT_DIR
set -u
tree=$1 table=$2 out=$3
for n in 1 2 3; do
  for kind in tree table; do
    src=$tree; [ "$kind" = table ] && src=$table
    dir=$out/$kind-$n
    rm -rf "$dir"
    start=$(date +%s.%N)
    (cd "$src" && ./x cargo test --no-run -p sim -p sim-engine --timings --target-dir "$dir") > "$out/$kind-$n.log" 2>&1
    status=$?
    end=$(date +%s.%N)
    echo "$kind $n $status $(awk -v a="$start" -v b="$end" 'BEGIN{printf "%.1f", b-a}') load $(cut -d' ' -f1 /proc/loadavg)" >> "$out/times.txt"
  done
done
echo done >> "$out/times.txt"
