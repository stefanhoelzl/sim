#!/bin/sh
# build.sh SCRATCH NAME REV, run in the repository: the runner examples/profile of REV (a commit or branch), exported by
# git archive into SCRATCH/src (whose target/ is kept between builds), as SCRATCH/runners/profile-NAME, the old binary
# removed first (tar -m: the files new, so cargo rebuilds what changed); its sha256 appended to SCRATCH/runners/sha256.txt.
set -eu
S=$1; N=$2; V=$3
C=$(git rev-parse --short "$V")
mkdir -p "$S/src" "$S/runners"
git archive "$V" > "$S/src.tar"
cd "$S/src"
find . -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} +
tar -m -xf "$S/src.tar" && rm "$S/src.tar"
rm -f target/native/release/examples/profile "$S/runners/profile-$N"
./x cargo build --release -p sim-model-cortex-m --example profile --features testing > "$S/build-$N.log" 2>&1
cp target/native/release/examples/profile "$S/runners/profile-$N"
cd "$S/runners" && echo "$N $C $(sha256sum profile-$N)" | tee -a sha256.txt
