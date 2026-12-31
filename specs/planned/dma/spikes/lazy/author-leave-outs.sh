#!/bin/bash
# author-leave-outs.sh: each rule of author-leave-outs.patch left out by LEFT_OUT, with the tests of the four crates that a rule may reach.
# Run in a copy of the tree with the patch; author-results.txt names the rules.
cd "$(git rev-parse --show-toplevel)"  # a copy of the tree with author-leave-outs.patch
for n in ${RULES:-none $(seq 0 33)}; do
  LEFT_OUT=$n ./x cargo --config 'build.rustflags=["--cap-lints=warn"]' nextest run -p sim -p sim-engine -p sim-model-cortex-m -p sim-model-bench --no-fail-fast \
    -E 'test(interceptors::) | test(transfers::) | test(lazy_master::) | test(board::tests::dma)' > target/leave-$n.log 2>&1
  echo "== $n: $(grep Summary target/leave-$n.log | sed 's/.*\] *//')"
  grep -aE '^ +(FAIL|SIG[A-Z]+|TIMEOUT|ABORT)' target/leave-$n.log | awk '{print $NF}' | sort -u | sed -E 's/::(seed|block)_[0-9]+$/::*/; s/::[a-z_0-9]+$//' | sort | uniq -c | sort -rn | head -5
done
