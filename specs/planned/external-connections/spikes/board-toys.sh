#!/usr/bin/env bash
# The board spike's toy numbers: host instructions per operation, (3 000 operations - 1 000) / 2 000, under callgrind.
# Run from the worktree's root after: ./x cargo build --release -p sim-model-bench --example board_toys
bin=target/native/release/examples/board_toys; out=$(mktemp -d -p target)
ir() { valgrind -q --tool=callgrind --toggle-collect='board_toys::window*' --callgrind-out-file="$out/cg" "$bin" "$@" > "$out/log" 2>&1 || { cat "$out/log"; exit 1; }
       grep -E '^totals:|^summary:' "$out/cg" | head -1 | awk '{print $2}'; }
for case in "$@"; do
  a=$(ir "$case" 1000); b=$(ir "$case" 3000)
  echo "$case $(awk "BEGIN{print ($b-$a)/2000}") $(head -1 "$out/log")"
done
rm -r "$out"
