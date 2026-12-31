#!/bin/bash
# build.sh TAG N|L [VAR=VALUE...]: this tree's crates copied into target/spike/work-N or work-L, with engine-author-listed.patch in the second
# (BenchDma lists an interceptor that sets no range), and the runner of `./x bench` built there as target/spike/bin/TAG. It prints whether
# dynasmrt's write_value is out of line. The copies are of `git archive` first, unpacked with `tar --touch`.
R=$(cd "$(dirname "$0")"; git rev-parse --show-toplevel); S=$R/target/spike; T=$1 W=$S/work-$2; SET=$2; shift 2
rsync -rc --delete "$R/crates/" "$W/crates/"
[ "$SET" = L ] && patch -s -d "$W" -p1 < "$R/specs/planned/dma/spikes/interceptors/engine-author-listed.patch"
cd "$W" && env "$@" ./x cargo rustc --release -p sim-model-bench --example profile -- $EXTRA > "$S/build-$T.log" 2>&1 || { grep -A9 '^error' "$S/build-$T.log"; exit 1; }
cp target/native/release/examples/profile "$S/bin/$T"
echo "$T: write_value out of line: $(nm -C "$S/bin/$T" | grep -c 'write_value')  made: $(nm -C "$S/bin/$T" | grep -c 'master::made')"
