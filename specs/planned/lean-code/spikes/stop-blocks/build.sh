#!/bin/sh
# build.sh TREE VARIANT: the examples bench and steps of TREE, as runners/<example>-VARIANT, each old binary removed
# first.
set -eu
S=$(dirname "$(readlink -f "$0")"); W=$1; V=$2
cd "$W"
for e in bench steps; do rm -f target/native/release/examples/$e "$S/runners/$e-$V"; done
cp "$S/steps.rs" crates/sim-model-cortex-m/examples/steps.rs
trap 'rm -f "$W/crates/sim-model-cortex-m/examples/steps.rs"' EXIT
./x cargo build --release -p sim-model-cortex-m --examples --features testing > "$S/build-$V.log" 2>&1
for e in bench steps; do cp target/native/release/examples/$e "$S/runners/$e-$V"; done
cd "$S/runners" && sha256sum bench-$V steps-$V | tee -a sha256.txt
