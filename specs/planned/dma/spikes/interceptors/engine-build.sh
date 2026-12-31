#!/bin/bash
# build.sh TAG SET SEED [VAR=VALUE...]: the runner of the bench machine as bin/TAG; SET base, plain (BenchDma as it is), or lazy (its
# stand-in); SEED the random order of its functions (mold --shuffle-sections), 0 for the linker's.
R=$(cd $(dirname $0)/../..; pwd); S=$R/target/spike; T=$1 SET=$2 SEED=$3; shift 3
if [ $SET = base ]; then cd $S/base; else cd $R; cp $S/$SET/dma*.rs crates/sim-model-bench/src/board/; cp $S/$SET/machine.rs crates/sim-model-bench/src/; fi
A=""; [ $SEED != 0 ] && A="-- -C link-arg=-Wl,--shuffle-sections=$SEED"
env "$@" ./x cargo rustc --release -p sim-model-bench --example profile $A > $S/build.log 2>&1 || { grep -A9 ^error $S/build.log; exit 1; }
cp target/native/release/examples/profile $S/bin/$T; echo "$T $SET $SEED $*"
