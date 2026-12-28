#!/bin/bash
S=$(cd $(dirname $0); pwd); cd $S
# The engine's two; the bus's are `cells off`, a build with FIXES=1.
m() { (cd mutc; git checkout -q .; sed -i "$2" $3; git diff --stat | tail -1); rm -f mutc/target/native/release/examples/$4; ./bf.sh $4 $4-$1 1 mutc; echo "$1: $(timeout 100 bin/$4-$1 1 500 2>&1 | grep -v ' order ' | tail -4)"; }
m routine 's/if self.slow { None } else { self.layout.routines }/self.layout.routines/' crates/sim/src/exec/block.rs small
m guard 's/; jne =>to);/);/' crates/sim/src/exec/block.rs rndwatch
