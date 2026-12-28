#!/bin/bash
S=$(cd $(dirname $0); pwd); cd $S
m() { (cd mutc; git checkout -q .; sed -i "$2" $3; git diff --stat | tail -1); rm -f mutc/target/native/release/examples/$4; ./bf.sh $4 $4-$1 1 mutc; echo "$1: $(timeout 100 bin/$4-$1 1 500 2>&1 | grep -v ' order ' | tail -4)"; }
m routine 's/if self.slow { None } else { self.layout.routines }/self.layout.routines/' crates/sim/src/exec/block.rs small
m guard 's/; jne =>to);/);/' crates/sim/src/exec/block.rs rndwatch
m always 's/if self.turn >= (at, slot) { at } else/if self.turn >= (at, slot) || true { at } else/' crates/sim/src/memory/agenda.rs order
m list 's/agenda.raise(access.instant().into(), usize::MAX);/{}/; s/agenda.raise(at, usize::MAX);/{}/' crates/sim/src/memory.rs order
m nowake 's/super::catch_up::<C>((&mut \*state, &mut \*region, &mut \*agenda), k, at);/{ let _ = k; }/' crates/sim/src/memory/master.rs order
m look 's/const LOOKS: bool = !C::LAZY/const LOOKS: bool = false \&\& !C::LAZY/' crates/sim/src/memory.rs order
m callback 's/const LOOKS: bool = !C::LAZY/const LOOKS: bool = false \&\& !C::LAZY/' crates/sim/src/memory.rs flash
m bare 's/bare\[k\] = quiet.*;/bare[k] = true; let _ = quiet;/; s/source\[k\] = quiet.*;/source[k] = true;/' crates/sim/src/memory.rs order
m wave '0,/by_turn::<C>((&mut \*state, &mut \*region, &mut \*agenda), at);/s//{}/' crates/sim/src/memory.rs order
