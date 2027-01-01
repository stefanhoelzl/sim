#!/bin/bash
# build.sh SLOT TAG L|N [VAR=VALUE...]: this tree's crates copied into target/spike/work-SLOT, and the runner of `./x bench` built there as
# target/spike/bin/TAG. L: as the product, whose BenchDma lists its interceptor; N: the same with the bench machine's list empty.
R=$(cd "$(dirname "$0")"; git rev-parse --show-toplevel); S=$R/target/spike; W=$S/work-$1 T=$2 SET=$3; shift 3
rsync -rc --delete "${SRC:-$R/crates}/" "$W/crates/"
[ "$SET" = N ] && sed -i "s/^    const INTERCEPTORS: &'static \[Interceptor<Self>\] = &INTERCEPTORS;/    const INTERCEPTORS: \&'static [Interceptor<Self>] = if false { \&INTERCEPTORS } else { \&[] };/" "$W/crates/sim-model-bench/src/machine.rs"
cd "$W" && env "$@" ./x cargo rustc --release -p sim-model-bench --example profile -- $EXTRA > "$S/build-$T.log" 2>&1 || { grep -A12 '^error' "$S/build-$T.log" | head -60; exit 1; }
cp target/native/release/examples/profile "$S/bin/$T"
echo "$T: write_value out of line: $(nm -C "$S/bin/$T" | grep -c 'write_value')  size $(stat -c %s "$S/bin/$T")"
