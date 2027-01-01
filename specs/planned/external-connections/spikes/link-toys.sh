#!/usr/bin/env bash
# Feature 5's numbers: host instructions of one byte exchanged over the bench link, both ends included, under callgrind,
# the difference of two windows; `writeonly` leaves out the reads of IDR. Run from the worktree's root.
set -euo pipefail
toy=crates/sim-model-bench/examples/link_toy.rs; out=$(mktemp -d -p target)
trap 'rm -rf "$out" "$toy"' EXIT
sed "s|@ROOT@|$PWD|" > "$toy" <<'TOY'
//! Toy, not committed: host instructions of the link's bytes. `link_toy WAY N`.
#![allow(warnings, dead_code, unreachable_pub, missing_docs, missing_debug_implementations, clippy::all, clippy::pedantic, clippy::allow_attributes, clippy::allow_attributes_without_reason)]
mod gpio { #[path = "@ROOT@/crates/sim-model-bench/tests/unit/gpio/desk.rs"] pub(crate) mod desk; }
#[path = "../tests/unit/link/board.rs"] mod board;
use board::Rack;
use gpio::desk::*;
use sim::memory::{Bus, Transfer, Width};
use sim::signal::Digital;
use sim::time::Instant;
use sim_model_bench::gpio::{IDR, MODE, SETCLR};
type B = Bus<Rack<false>>;
fn word(a: u32) -> Transfer { Transfer::new(a, Width::W32).unwrap() }
#[inline(always)]
fn write(b: &mut B, a: u32, v: u32, t: u64) { let t = Instant::from_ps(t); b.wake(t); b.end_run_at(Instant::MAX); let _ = std::hint::black_box(b.write(word(a), v, || t)); }
#[inline(always)]
fn read(b: &mut B, a: u32, t: u64) -> u32 { let t = Instant::from_ps(t); b.wake(t); b.end_run_at(Instant::MAX); std::hint::black_box(b.read(word(a), || t)).unwrap().0 }
#[inline(never)]
fn window(b: &mut B, way: &str, n: u64) {
    for k in 0..n {
        let start = 10 * BIT + 8 * BIT * k;
        let byte = if k % 2 == 0 { 0xB5 } else { 0xC2 };
        match way {
            "peripheral" => { write(b, SHIFTER, byte, start); std::hint::black_box(read(b, SHIFTER, start + 8 * BIT)); }
            _ => for i in 0..8 {
                let one = byte >> i & 1;
                write(b, PORT[0] + SETCLR, 1 | one << 1 | (1 - one) << 17, start + i as u64 * BIT + HALF);
                let fall = start + (i as u64 + 1) * BIT;
                if way != "writeonly" { std::hint::black_box(read(b, PORT[0] + IDR, fall)); }
                write(b, PORT[0] + SETCLR, 1 << 16, fall);
            },
        }
    }
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut b = B::new(Rack::new(Digital::LOW));
    b.state_mut().scope.on = false;
    write(&mut b, PORT[0] + MODE, if a[1] == "peripheral" { 0b01_10_10_10 } else { 0b01_00_01_01 }, 1000);
    write(&mut b, PORT[0] + SETCLR, 8, BIT);
    window(&mut b, &a[1], a[2].parse().unwrap());
    let last = b.state().responder.words().last();
    println!("{last:?} wakes {}", b.state().wakes);
}
TOY
./x cargo build -q --release -p sim-model-bench --example link_toy
ir() { valgrind -q --tool=callgrind --smc-check=all --toggle-collect='*link_toy*window*' \
         --callgrind-out-file="$out/$1.$2" target/native/release/examples/link_toy "$1" "$2" >&2
       grep -E '^(totals|summary):' "$out/$1.$2" | head -1 | awk '{print $2}'; }
for way in peripheral writes writeonly; do
  a=$(ir "$way" 200); b=$(ir "$way" 600); echo "$way $(( (b - a) / 400 ))"
done
