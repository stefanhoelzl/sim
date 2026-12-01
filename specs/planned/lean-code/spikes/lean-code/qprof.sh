#!/bin/bash
# qprof.sh BENCH: perf record of qemu on the bench ELF
S=$1; b=$2; P=/usr/lib/linux-tools-6.8.0-134/perf
D=$S/qp-$b; rm -rf $D; mkdir -p $D; cd $D; mkfifo stop go
ELF=$(ls -d ~/.cache/sim-dev/bench/e200a052*)/$b.elf
( exec 3<>go; exec 4<>stop; for i in 1 2 3; do read -r -n1 -u4 x; printf g >&3; done ) &
F=$!
timeout 60 taskset -c 4 $P record -o perf.data -e cycles:u -F 2000 ~/.cache/sim-dev/bin/qemu-system-arm -M mps2-an505 -nographic -monitor none -serial null -semihosting-config enable=on,target=native -kernel $ELF >/dev/null 2>err </dev/null
kill $F 2>/dev/null; wait $F 2>/dev/null
echo "== $b"; $P report -i perf.data --stdio --no-children --sort dso,symbol -g none 2>/dev/null | grep -v "^#" | grep -v "^$" | awk '{k=($2 ~ /qemu/)?$0:"JIT"; if($2 ~ /qemu/){s=$0; sub(/^ */,"",s); if(n++<7) print "  " s} else j+=$1} END{print "  generated code (JIT):", j "%"}'
