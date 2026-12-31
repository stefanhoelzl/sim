#!/usr/bin/env bash
# The pads spike's numbers: host instructions per operation under callgrind, the difference of two windows, by "CASE WAY K".
# Run from the worktree's root after: ./x cargo build --release -p sim-model-bench --example pads
bin=target/native/release/examples/pads; out=$(mktemp -d -p target)
ir() { valgrind -q --tool=callgrind --smc-check=all --toggle-collect='pads::window*' --callgrind-out-file="$out/cg" "$bin" "$@" > "$out/log" 2>&1 || { cat "$out/log"; exit 1; }
       echo "$(grep -E '^totals:|^summary:' "$out/cg" | head -1 | awk '{print $2}') $(awk '/^ops/{print $2, $4}' "$out/log")"; }
for case in "$@"; do
  a=($(ir $case 200)); b=($(ir $case 600))
  awk -v c="$case" "BEGIN{ops=${b[1]}-${a[1]}; print c, (${b[0]}-${a[0]})/ops, \"per op, ops\", ops, \"edges\", ${b[2]}-${a[2]}, \"per us\", (${b[0]}-${a[0]})/400}"
done
rm -r "$out"
