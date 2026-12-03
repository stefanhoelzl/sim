#!/bin/sh
# build.sh NAME REV [steps]: the runners of REV (a commit or branch), exported by git archive into
# target/block-alignment/src-<clean|steps> (whose target/ is kept between builds). Clean: the examples bench and
# profile, as runners/bench-NAME and runners/profile-NAME. With `steps`: feature 5's seams (seams.py here,
# `kept nopairs`) and steps runner (stop-blocks/steps.rs), the example steps as runners/steps-NAME. Each old binary
# removed first; the sha256s appended to runners/sha256.txt. The placement spike's build.sh with its work outside specs/.
set -eu
N=$1; V=$2; K=${3:-clean}
W=$(git rev-parse --show-toplevel); C=$(git rev-parse --short "$V")
S=$W/target/block-alignment; SP=$W/specs/planned/lean-code/spikes/stop-blocks
mkdir -p "$S/src-$K" "$S/runners"
git archive "$V" > "$S/src-$K.tar"
cd "$S/src-$K"
find . -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} +
tar -m -xf "$S/src-$K.tar" && rm "$S/src-$K.tar"
if [ "$K" = steps ]; then
  uv run --no-project python -I "$W/specs/planned/lean-code/spikes/block-alignment/seams.py" "$S/src-$K" kept nopairs
  cp "$SP/steps.rs" crates/sim-model-cortex-m/examples/steps.rs
  E="steps"
else
  E="bench profile"
fi
for e in $E; do rm -f "target/native/release/examples/$e" "$S/runners/$e-$N"; done
./x cargo build --release -p sim-model-cortex-m --examples --features testing > "$S/build-$N-$K.log" 2>&1
for e in $E; do cp "target/native/release/examples/$e" "$S/runners/$e-$N"; done
cd "$S/runners" && for e in $E; do echo "$e-$N $C $(sha256sum "$e-$N" | cut -d' ' -f1)"; done | tee -a sha256.txt
