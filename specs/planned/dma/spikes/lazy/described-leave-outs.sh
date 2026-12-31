#!/bin/bash
# described-leave-outs.sh, run in the root of a tree with framework.patch, bench-dma.patch, tests.patch, and described.patch committed: leaves one rule of the described form out
# at a time, runs the test that should see it, and restores the tree. SEEDS sets the seeds. Of `interceptors` three tests fail
# in every run, those that expect a debug build's panic: a rule is seen where more do.
run() { # the rule, the package and its test binary, the filter, the file, the change
  sed -i "$6" "$5"
  if git diff --quiet crates; then echo "$1: NO CHANGE"; return; fi
  binary=$(./x cargo test --release -p "$2" ${3:+--test $3} ${3:---lib} --no-run 2>&1 | sed -n 's/.*Executable.*(\(.*\))$/\1/p')
  seen=$( (cd crates/$2; SIM_WATCHDOG_MEMCHECK=1 timeout 30 ../../$binary $4 2>&1); [ $? = 124 ] && echo "seed 0 hangs")
  echo "$1: $(grep -oE '^test result.*failed|seed:? [0-9]+( hangs)?' <<< "$seen" | sort -u | head -3 | tr '\n' ' ')"
  git checkout -q crates; touch "$5"
}
L=crates/sim/src/memory/lazy.rs D=crates/sim-model-bench/src/board/dma.rs U=crates/sim-model-bench/src/board/dma_2d.rs
C=crates/sim/tests/unit/interceptors/cells.rs X=crates/sim/tests/unit/interceptors/described.rs
M=crates/sim-model-cortex-m/tests/unit/lazy_master.rs E=crates/sim-engine/src/lib.rs
export SEEDS=${SEEDS:-3000}
run "nothing" sim-model-bench "" lazy_and $L '1s/^/\/\/!\n/'
run "nothing, interceptors" sim unit interceptors $L '1s/^/\/\/!\n/'
run "the first unit at its instant" sim-model-bench "" lazy_and $L 's/self.first <= through/self.first < through/'
run "the first unit at its instant, the enumeration" sim unit interceptors $L 's/self.first <= through/self.first < through/'
run "a unit too few" sim unit interceptors $L 's/self.units.min(past + 1)/self.units.min(past.max(1))/'
run "conflicts of one master" sim-model-bench "" lazy_and $L 's/&& conflict(&one, other)/\&\& false \&\& conflict(\&one, other)/'
run "the standing one goes on eagerly" sim-model-bench "" lazy_and $L 's/^                self.eager(view, k);//'
run "the model picks up what a start made eager" sim-model-bench "" lazy_and $D 's/if self.is_late(i) \&\& !self.transfers.is_lazy(i) {/if false \&\& self.is_late(i) \&\& !self.transfers.is_lazy(i) {/'
run "also after a descriptor's load" sim-model-bench "" lazy_and $D 's/self.changed |= u16::from(self.late != 0) << 15;//'
run "a flag once" sim-model-bench "" lazy_and $D 's/if moved == self.channels\[i\].shown {/if false \&\& moved == self.channels[i].shown {/'
run "a circle described anew" sim-model-bench "" lazy_and $D 's/^            self.changed |= 1 << i;$//'
run "the registers with the units moved" sim-model-bench "" lazy_and $D 's/self.transfers.moved((reg \/ CHANNEL) as usize)/0 * self.transfers.moved((reg \/ CHANNEL) as usize)/'
run "a 2D input that shares bytes with the output" sim-model-bench "" lazy_and $U 's/timed &= same || at.end/timed \&= true || same || at.end/'
run "a stop ends the transfer where it is taken" sim unit interceptors $C 's/if offset == STATUS || offset == STOP \&\& self.on {/if false \&\& offset == STATUS {/'
run "the same beside a core" sim-model-cortex-m unit lazy_master $M 's/^                        toy.release(view);//'
run "the word in flight" sim unit interceptors::described $X 's/channel.held.unwrap_or(0)/bytes.load((channel.from + 4 * (k \/ 2)).wrapping_sub(4 * first), Width::W32)?/'
run "the level at the first slot" sim unit interceptors::described $X 's/round.short = next != self.request.value();/round.short = false \&\& next != self.request.value();/'
run "a fetch's fault that waits" sim-model-cortex-m unit a_fetch_past $E '/fn unfetched/,/^    }/s/if core::mem::take/if false \&\& core::mem::take/'
