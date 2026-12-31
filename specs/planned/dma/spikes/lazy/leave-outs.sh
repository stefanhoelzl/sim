#!/bin/bash
# leave-outs.sh, run in the root of a tree with framework.patch, bench-dma.patch, and tests.patch committed: leaves one
# rule out at a time, runs the test that should see it, and restores the tree. SEEDS sets the seeds. Of `interceptors` three
# tests fail in every run, those that expect a debug build's panic: a rule is seen where more do.
run() { # the rule, the package and its test binary, the filter, the file, the change
  sed -i "$6" "$5"
  if git diff --quiet crates; then echo "$1: NO CHANGE"; return; fi
  ./x cargo test --release -p "$2" ${3:+--test $3} ${3:---lib} --no-run 2>&1 | grep -E "^error" -A5
  name=${3:-${2//-/_}}
  binary=$(ls -t target/native/release/deps/$name-* | grep -v '\.d$' | head -1)
  echo "$1: $( (cd crates/$2; SIM_WATCHDOG_MEMCHECK=1 timeout 300 ../../$binary $4 2>&1) | grep -E '^test result' | cut -c1-60)"
  git checkout -q crates; touch "$5"
}
L=crates/sim/src/memory/lazy.rs I=crates/sim/src/memory/intercept.rs A=crates/sim/src/memory/agenda.rs
V=crates/sim/src/memory/view.rs D=crates/sim-model-bench/src/board/dma.rs U=crates/sim-model-bench/src/board/dma_2d.rs
E=crates/sim-engine/src/lib.rs C=crates/sim/tests/unit/interceptors/contend.rs
export SEEDS=${SEEDS:-1000}
run "conflicts of one master" sim-model-bench "" lazy_and $L 's/&& conflict(&one, &other)/\&\& false \&\& conflict(\&one, \&other)/'
run "the standing one goes on eagerly" sim-model-bench "" lazy_and $L 's/^                self.eager(view, k);//'
run "a copy in the units' order" sim-model-bench "" lazy_and $I 's/let step = if a < b/let step = if false \&\& a < b/'
run "a 2D input that shares bytes with the output" sim-model-bench "" lazy_and $U 's/timed &= same || surface/timed \&= true || same || surface/'
run "a descriptor's load as a transfer" sim-model-bench "" lazy_and $D 's/self.transfers.start(view, i, &\[descriptor\], false);/let _ = descriptor;/'
run "the whole flash" sim unit interceptors $A 's/then_some(AddressRange { start: base, end, ..range })/then_some(range)/'
run "another master's ranges" sim unit interceptors $V 's/.filter(|_| !slots.ranges().touch(own))/.filter(|_| { let _ = own; true })/'
run "a target with a model" sim unit interceptors $A 's/ \&\& !place.seen;/ \&\& (!place.seen || true);/'
run "the word in flight" sim unit interceptors $C 's/store(to, Width::W32, value)/store(to, Width::W32, bytes.load(to - self.dma.channels[n].to + self.dma.channels[n].from, Width::W32).unwrap_or(value))/'
run "the discard at the set" sim-model-cortex-m unit lazy_master $E 's/if code.stored(&outputs) || code.met/let _ = \&outputs; if code.met/'
run "one instruction a run" sim-model-cortex-m unit lazy_master $E 's/end = end.min(through + sim::time::SimDuration::from_ps(1));//'
run "a catch-up's stores tested" sim-model-cortex-m unit lazy_master $E 's/ || code.met \&\& code.stored(&late) {/ || false \&\& code.stored(\&late) {/'
