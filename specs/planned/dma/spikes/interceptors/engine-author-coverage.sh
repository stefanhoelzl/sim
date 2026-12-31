#!/bin/bash
# The gate's coverage verdict where the unit tests' watchdog stops a slow test, whose process then writes no profile: the gate's own run of
# the unit tests under llvm-cov, each stopped test again alone, and the gate's own verdict (tools/gate/gate.py, coverage_verdict) on all
# the profiles, over the files that the gate counts. A test that fails for another reason fails alone too.
cd "$(git rev-parse --show-toplevel)"; T=target/native/llvm-cov-target O=target/engine-author-coverage; mkdir -p $O
P=$(for p in sim sim-arch-armv8m sim-engine sim-macros sim-model-bench sim-model-cortex-m sim-test-support sim-vectors sim-vectors-format; do echo -n "-p $p "; done)
echo "commit $(git rev-parse --short HEAD), $(git status --short | wc -l) files changed"
CARGO_INCREMENTAL=1 ./x cargo llvm-cov nextest $P --no-fail-fast --json --summary-only --output-path $O/first.json > $O/run.log 2>&1
grep Summary $O/run.log | tail -1
grep -E '^ +(FAIL|SIG[A-Z]+|TIMEOUT) ' $O/run.log | awk '{print $(NF-1), $NF}' | sort -u > $O/stopped.txt
while read -r package name; do
  grep -m1 "the test .$name. passed its" $O/run.log
  for b in $(ls -t $T/debug/deps/unit-* | grep -v '\.d$'); do
    LLVM_PROFILE_FILE=/dev/null "$b" --list 2>/dev/null | grep -qx "$name: test" || continue
    echo "alone, $package $name: $(LLVM_PROFILE_FILE="$PWD/$T/alone-%p-%m.profraw" "$b" --exact "$name" 2>&1 | grep 'test result')"; break
  done
done < $O/stopped.txt
rm -f $T/*.profdata
./x cargo llvm-cov report $P --json --summary-only --output-path $O/summary.json > /dev/null 2>&1; ./x cargo llvm-cov report $P --json --output-path $O/full.json > /dev/null 2>&1
uv run --no-project - <<'PY'
import json, pathlib, sys, tomllib
sys.dont_write_bytecode = True; sys.path[:0] = ["tools/gate", "tools"]
import gate
o = pathlib.Path("target/engine-author-coverage"); load = lambda n: json.loads((o / n).read_text())
exempt = tomllib.loads(pathlib.Path("Cargo.toml").read_text())["workspace"]["metadata"]["gate"]["coverage-exempt-files"]
summary, root = load("summary.json"), pathlib.Path.cwd()
counted = lambda p: p.startswith("crates/") and p not in exempt
files = [f for f in summary["data"][0]["files"] if counted(f["filename"][len(str(root)) + 1:])]
regions = [sum(f["summary"]["regions"][k] for f in files) for k in ("covered", "count")]
print(f"{len(files)} files, {regions[0]} of {regions[1]} regions; the gate's verdict:", gate.coverage_verdict(summary, lambda: load("full.json"), root, counted))
PY
