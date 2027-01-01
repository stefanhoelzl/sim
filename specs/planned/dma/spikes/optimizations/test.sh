#!/bin/bash
# test.sh SLOT NAME: the unit and doc tests of the five crates on src/NAME, in work-SLOT
S=$(cd "$(dirname "$0")"; pwd); cd "$S/work-$1"; rsync -rc --delete "$S/src/$2/" crates/
./x cargo test --no-fail-fast -p sim -p sim-engine -p sim-arch-armv8m -p sim-model-cortex-m -p sim-model-bench > "$S/test-$2.log" 2>&1; echo "$2 exit $?"
grep -c '^test .* ok$' "$S/test-$2.log"; grep -h '^test .*FAILED\|^error' "$S/test-$2.log" | sort | uniq -c | head -60
