#!/usr/bin/env bash
# Assembles the programs and runs the host tool, inside ./x hw (README.md): run.sh programs|mixed|start|systick|options|access|cost|runner
# [ARGS]. The images go to target/scratch/board-programs/images, the builds to the container's /target.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../../.." && pwd)
images=$root/target/scratch/board-programs/images
mkdir -p "$images"
for s in "$here"/programs/*.s; do
    n=$(basename "$s" .s)
    arm-none-eabi-as -I "$here/programs" -o "$images/$n.o" "$s"
    arm-none-eabi-ld -T "$here/programs/link.ld" -o "$images/$n.elf" "$images/$n.o"
    arm-none-eabi-objcopy -O binary "$images/$n.elf" "$images/$n.bin"
done
[ "${1:-}" = build ] && exit
if [ "$1" = runner ]; then
    (cd "$root/hardware/fw" && cargo build --release --quiet --locked -p vectors-runner --target thumbv8m.main-none-eabihf)
    elf=/target/thumbv8m.main-none-eabihf/release/vectors-runner
    arm-none-eabi-objcopy -O binary "$elf" "$images/vectors-runner.image"
    entry() { arm-none-eabi-nm "$elf" | awk -v n="$1" '$3 == n { print $1 }'; }
    set -- "$@" "$(entry reset_entry)" "$(entry thread_entry)"
fi
host=$root/target/scratch/board-programs/host
mkdir -p "$host/src"
cp "$here/Cargo.toml.in" "$host/Cargo.toml"
cp "$here/Cargo.lock.in" "$host/Cargo.lock"
cp "$here"/src/*.rs "$host/src/"
cd "$host"
cargo build --release --quiet --offline --locked
cmd=$1
shift
timeout 300 /target/release/board-programs "$cmd" "$images" "$@"
