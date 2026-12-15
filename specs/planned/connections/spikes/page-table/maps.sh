#!/usr/bin/env bash
# The seven maps, tree and table: per map, each tree's profile runner with the map (maps.patch applied in both trees),
# then the twelve benchmarks of the route maps' rule under callgrind, the window's host instructions to OUT/windows.txt.
# Usage: maps.sh TREE_SRC TABLE_SRC MAPS_DIR ELFS OUT
set -u
tree=$1 table=$2 maps=$3 elfs=$4 out=$5
benches="membench-registers-poll-short membench-registers-timebase membench-registers-status membench-registers-items
         membench-registers-writes membench-registers-config membench-registers-poll-long membench-registers coremark
         membench-arrays-dot embench-statemate membench-code"
mkdir -p "$out"
for map in 1 1b 2 3 4 5 6; do
  for kind in tree table; do
    src=$tree; [ "$kind" = table ] && src=$table
    cp "$maps/map-$map.rs" "$src/crates/sim-model-bench/src/map.rs"
    (cd "$src" && ./x cargo build --release -p sim-model-bench --example profile --target-dir "$out/target-$kind") \
      > "$out/build-$map-$kind.log" 2>&1 || { echo "build $map $kind failed" >> "$out/windows.txt"; continue; }
    cp "$out/target-$kind/release/examples/profile" "$out/profile-$map-$kind"
  done
  for kind in tree table; do
    for b in $benches; do
      (cd "$out" && mkdir -p "run-$map-$kind-$b" && cd "run-$map-$kind-$b" && \
        valgrind -q --tool=callgrind --smc-check=all --toggle-collect='*profile::window*' \
          --callgrind-out-file=cg.out "../profile-$map-$kind" "$elfs/$b.elf" map > run.log 2>&1;
        echo "$map $kind $b $? $(grep '^totals' cg.out | cut -d' ' -f2)" >> ../windows.txt) &
    done
  done
  wait
done
echo done >> "$out/windows.txt"
