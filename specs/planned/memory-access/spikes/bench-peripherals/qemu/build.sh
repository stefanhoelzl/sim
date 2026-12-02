#!/bin/sh
# Spike study code (specs/planned/memory-access/spikes/bench-peripherals.md), never run by ./x: QEMU 11.1.2 from the
# pinned archive with the bench-spike device added, built as `./x tools` builds QEMU (x's QEMU_FLAGS), into
# SCRATCH/qemu-install. Low priority, JOBS jobs (default 4).
#   build.sh SCRATCH [JOBS]
set -eu
S=$1 JOBS=${2:-4}
HERE=$(cd "$(dirname "$0")" && pwd)
ARCHIVE=$HOME/.cache/sim-dev/dl/qemu-src-11.1.2/qemu-11.1.2.tar.xz
mkdir -p "$S/qemu-src"
[ -d "$S/qemu-src/qemu-11.1.2" ] || tar -xJf "$ARCHIVE" -C "$S/qemu-src"
SRC=$S/qemu-src/qemu-11.1.2
cp "$HERE/bench-spike.c" "$HERE/../model/bench_model.h" "$SRC/hw/misc/"
grep -q "bench-spike.c" "$SRC/hw/misc/meson.build" ||
    echo "system_ss.add(files('bench-spike.c'))" >>"$SRC/hw/misc/meson.build"
cd "$SRC"
[ -f build/build.ninja ] || nice -n 19 ./configure --prefix="$S/qemu-install" --target-list=arm-softmmu \
    --enable-plugins --disable-docs --disable-werror
nice -n 19 ionice -c3 make -j"$JOBS"
make install
