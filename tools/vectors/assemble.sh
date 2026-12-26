#!/usr/bin/env bash
# assemble.sh PROGRAMS IMAGES, under ./x hw (vectors.py), with the pinned Arm GNU toolchain on PATH: assembles every program of PROGRAMS/inputs and of
# PROGRAMS/selftest into the directory IMAGES, which it makes empty first: IMAGES/<group>/<name>.bin, the bytes from the
# code window's start. It stops at the first failure with the file's name.
set -euo pipefail
programs=$1
images=$2
case "$images" in */target/*) ;; *) echo "assemble.sh: $images isn't under target/" >&2; exit 1 ;; esac
rm -rf "$images"
mkdir -p "$images/work"
for source in "$programs"/inputs/*/*.s "$programs"/selftest/*.s; do
    name=$(basename "$(dirname "$source")")/$(basename "$source" .s)
    object=$images/work/program.o
    elf=$images/work/program.elf
    mkdir -p "$images/$(dirname "$name")"
    timeout 20 arm-none-eabi-as --fatal-warnings -I "$programs" -o "$object" "$source" &&
        timeout 20 arm-none-eabi-ld --fatal-warnings -T "$programs/link.ld" -o "$elf" "$object" &&
        timeout 20 arm-none-eabi-objcopy -O binary "$elf" "$images/$name.bin" ||
        { echo "assemble.sh: $source failed" >&2; exit 1; }
done
rm -r "$images/work"
