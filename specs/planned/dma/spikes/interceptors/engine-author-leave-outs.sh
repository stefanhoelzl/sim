#!/bin/bash
# each rule left out by LEFT_OUT, with the tests of the four crates that a rule may reach
cd "$(git rev-parse --show-toplevel)"  # a copy of the tree with engine-author-leave-outs.patch
for n in ${RULES:-0 1 2 3 4 5 6 7 8 9}; do
  LEFT_OUT=$n ./x cargo nextest run -p sim -p sim-engine -p sim-model-cortex-m --no-fail-fast -E 'test(interceptors::) | test(words::) | test(listed::) | test(lazy_master::) | test(lowered::) | test(patched::)' > target/leave-$n.log 2>&1
  echo "== LEFT_OUT=$n: $(grep Summary target/leave-$n.log | sed 's/.*\] *//')"
  grep -E '^ +(FAIL|SIG[A-Z]+|TIMEOUT) ' target/leave-$n.log | awk '{print $NF}' | sort -u | sed -E 's/(large|middle|small|flash)_(early|late|in_slices)$/*/; s/seed_[0-9]+$/seed_*/' | sort | uniq -c
done
