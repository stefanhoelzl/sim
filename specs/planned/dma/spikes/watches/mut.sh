#!/bin/bash
S=$(cd $(dirname $0); pwd); cd $S
m() { (cd mutc; git checkout -q .; sed -i "$2" $3; git diff --stat | tail -1); rm -f mutc/target/native/release/examples/$4; ./bf.sh $4 $4-$1 1 mutc; echo "$1: $(timeout 100 bin/$4-$1 1 500 2>&1 | tail -2)"; }
m routine 's/if self.slow { None } else { self.layout.routines }/self.layout.routines/' crates/sim/src/exec/block.rs small
m always 's/if self.turn >= (at, slot) { at } else/if self.turn >= (at, slot) || true { at } else/' crates/sim/src/memory/agenda.rs order
m list 's/agenda.raise(at, usize::MAX);/{}/; s/agenda.raise(access.instant().into(), usize::MAX);/{}/' crates/sim/src/memory.rs order
m nowake 's/super::catch_up::<C>((&mut \*state, &mut \*region, &mut \*agenda), k, at);/{ let _ = k; }/' crates/sim/src/memory/master.rs order
