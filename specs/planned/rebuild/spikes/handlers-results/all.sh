#!/bin/sh
# Every mode on every benchmark under callgrind, in parallel; waits for all.
# Usage: all.sh ELF_DIR OUTDIR [RUNNER] (run from the worktree root; RUNNER defaults to the built hbench).
E=$1; O=$2; S=specs/planned/rebuild/spikes/handlers-results; R=${3:-target/native/release/examples/hbench}
for m in ${MODES:-interp handlers blocks}; do
  sh $S/cg.sh "$E" "$R" $m "$O" > "$O.run.$m.log" 2>&1 &
done
wait
