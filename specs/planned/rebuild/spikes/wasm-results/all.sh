#!/bin/sh
# The second round: every mode on every benchmark, the variants on five, the compile cost; in parallel, waits for all.
# Usage: all.sh ELF_DIR OUTDIR (run from the worktree root).
E=$1; O=$2; S=specs/planned/rebuild/spikes/wasm-results; W=target/native/release/examples
for m in interp winch cranelift pulley; do
  sh $S/cg.sh "$E" $W/wbench $m "$O" > "$O/run.$m.log" 2>&1 &
done
for m in cranelift,mem cranelift,perinsn cranelift,loop cranelift,typed cranelift,noshare winch,mem; do
  BENCHES="coremark crc32 matmult-int huffbench nettle-aes cubic" sh $S/cg.sh "$E" $W/wbench $m "$O" > "$O/run.$m.log" 2>&1 &
done
sh $S/compile.sh "$E/coremark.elf" $W/compile_cost "$O" winch cranelift pulley winch,noshare cranelift,noshare > "$O/compile.txt" 2>&1 &
wait
