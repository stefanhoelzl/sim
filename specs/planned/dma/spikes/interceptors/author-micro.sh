cd "$(dirname "$0")"; mkdir -p cg/micro
for o in "" OWN=1; do for f in 0 1 2 3 4; do for w in read write; do
 echo "own=[$o] form $f $w $(env $o valgrind -q --tool=callgrind --smc-check=all '--toggle-collect=*micro::window*' --dump-instr=yes --callgrind-out-file=cg/micro/$f$w bin/micro $f 20000100 $w 2>/dev/null) $(grep -m1 -E '^(summary|totals):' cg/micro/$f$w | awk '{print $2/40000}')"
done; done; done
