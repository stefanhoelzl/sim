#!/bin/bash
# micro.sh: host instructions of one access of the core, the loop's share included (engine-micro.rs under callgrind)
cd "$(dirname "$0")"; mkdir -p cg/micro
one() { valgrind -q --tool=callgrind --smc-check=all '--toggle-collect=*micro::window*' --callgrind-out-file=cg/micro/$2 bin/micro-$1 $3 $4 $5 $6 >/dev/null 2>&1; grep -m1 -E '^(summary|totals):' cg/micro/$2 | awk '{printf "%.1f", $2/40000}'; }
while IFS='|' read name n at range; do for t in word low1; do printf '%-62s %-5s read %6s write %6s\n' "$name" $t $(one $t r $n $at read $range) $(one $t w $n $at write $range); done; done <<L
SRAM, a chip that lists none|0|20000100|
SRAM, one listed, no range|1|20000100|
SRAM, a range of 1 KB from its middle, below it|1|20000100|20010000:400
SRAM, above it, another page|1|20018000|20010000:400
SRAM, beside it, on its page|1|20010204|20010000:200
SRAM, in it, the catch-up empty|1|20010100|20010000:200
the flash (reads), a range in SRAM|1|08001000|20010000:400
L
