#!/bin/sh
# build.sh VARIANT: the examples bench, profile, steps of the study worktree's checkout, as runners/<example>-VARIANT,
# each old binary removed first.
set -eu
S=$(dirname "$(readlink -f "$0")"); W=$S/wt; V=$1
cd "$W"
for e in bench profile steps; do rm -f target/native/release/examples/$e "$S/runners/$e-$V"; done
cp "$S/steps.rs" crates/sim-model-cortex-m/examples/steps.rs
trap 'rm -f "$W/crates/sim-model-cortex-m/examples/steps.rs"' EXIT
./x cargo build --release -p sim-model-cortex-m --examples --features testing > "$S/build-$V.log" 2>&1
for e in bench profile steps; do cp target/native/release/examples/$e "$S/runners/$e-$V"; done
cd "$S/runners" && sha256sum bench-$V profile-$V steps-$V | tee -a sha256.txt
