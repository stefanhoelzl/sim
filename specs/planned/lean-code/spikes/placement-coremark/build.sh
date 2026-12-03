#!/bin/sh
# build.sh NAME REV: git archive REV into src-NAME (its target/ kept), build the bench and profile examples, copy to
# runners/. REV `keep` rebuilds src-NAME as it is (for local edits).
set -eu
S=$(dirname "$(readlink -f "$0")"); N=$1; V=$2
mkdir -p "$S/src-$N" "$S/runners"
if [ "$V" != keep ]; then
  C=$(git rev-parse --short "$V")
  git archive "$V" > "$S/src-$N.tar"
  cd "$S/src-$N"; find . -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} +
  tar -m -xf "$S/src-$N.tar" && rm "$S/src-$N.tar"
else C=local; fi
cd "$S/src-$N"
for e in bench profile; do rm -f "target/native/release/examples/$e" "$S/runners/$e-$N"; done
./x cargo build --release -p sim-model-cortex-m --examples --features testing > "$S/build-$N.log" 2>&1
for e in bench profile; do cp "target/native/release/examples/$e" "$S/runners/$e-$N"; done
cd "$S/runners" && for e in bench profile; do echo "$e-$N $C $(sha256sum "$e-$N" | cut -d' ' -f1)"; done | tee -a sha256.txt
