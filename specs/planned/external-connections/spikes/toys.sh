#!/usr/bin/env bash
# The spike's toy numbers: host instructions per operation, (window of 3 000 ops - window of 1 000) / 2 000, under callgrind.
# Run from the worktree's root after: ./x cargo build --release -p sim-model-bench --example spike --example spike_core
bin=target/native/release/examples; out=$(mktemp -d -p target)
ir() { valgrind -q --tool=callgrind --smc-check=all --toggle-collect="$exe::window*" --callgrind-out-file="$out/cg" "$@" > "$out/log" 2>&1 || { cat "$out/log"; exit 1; }
       grep -E '^totals:|^summary:' "$out/cg" | head -1 | awk '{print $2}'; }
for case in "$@"; do
  exe=spike; [ "${case%%-*}" = core ] && exe=spike_core
  for value in level digital; do
    [ $exe = spike_core ] && [ $value = level ] && continue
    a=$(ir "$bin/$exe" "$case" $value 1000); b=$(ir "$bin/$exe" "$case" $value 3000)
    echo "$case $value $(awk "BEGIN{print ($b-$a)/2000}") $(head -1 "$out/log")"
  done
done
rm -r "$out"
