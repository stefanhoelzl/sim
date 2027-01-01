#!/usr/bin/env bash
# Feature 8: host instructions of pin writes and of an IDR poll, callgrind, the difference of two windows. Run from the worktree root; target/ must exist.
set -euo pipefail
toy=crates/sim-model-bench/examples/pin_toy.rs; out=$(mktemp -d -p target)
trap 'rm -rf "$out" "$toy"' EXIT
sed "s|@ROOT@|$PWD|" > "$toy" <<'TOY'
#![allow(warnings, dead_code, unreachable_pub, missing_docs, missing_debug_implementations, clippy::all, clippy::pedantic, clippy::allow_attributes, clippy::allow_attributes_without_reason)]
#[path = "@ROOT@/crates/sim-model-bench/tests/unit/gpio/desk.rs"] mod desk;
use desk::*;
use sim::memory::{Bus, Transfer, Width};
use sim::signal::Digital;
use sim::time::Instant;
use sim_model_bench::gpio::{IDR, MODE, SETCLR};
type B = Bus<Desk<{desk::WIRED}>>;
fn word(a: u32) -> Transfer { Transfer::new(a, Width::W32).unwrap() }
#[inline(always)]
fn write(b: &mut B, a: u32, v: u32, t: u64) { let t = Instant::from_ps(t); b.wake(t); b.end_run_at(Instant::MAX); let _ = std::hint::black_box(b.write(word(a), v, || t)); }
#[inline(always)]
fn read(b: &mut B, a: u32, t: u64) -> u32 { let t = Instant::from_ps(t); b.wake(t); b.end_run_at(Instant::MAX); std::hint::black_box(b.read(word(a), || t)).unwrap().0 }
#[inline(never)]
fn window(b: &mut B, way: &str, n: u64) {
    for k in 0..n {
        let (t, hi) = (BIT * (k + 10), k % 2 == 0);
        let pins = if way == "one" { 1u32 } else { 0xFFFF };
        match way {
            "one" | "all" => write(b, PORT[0] + SETCLR, if hi { pins } else { pins << 16 }, t),
            _ => { read(b, PORT[0] + IDR, t); }
        }
    }
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut b = B::new(Desk::new(Mcu::new(Digital::LOW), Probe::new()));
    write(&mut b, PORT[0] + MODE, 0x5555_5555, 1000);
    read(&mut b, PORT[0] + IDR, 2 * BIT);
    window(&mut b, &a[1], a[2].parse().unwrap());
    println!("{}", b.state().probe.edges);
}
TOY
./x cargo build -q --release -p sim-model-bench --example pin_toy
ir() { valgrind -q --tool=callgrind --toggle-collect='*pin_toy*window*' --callgrind-out-file="$out/$1.$2" target/native/release/examples/pin_toy "$1" "$2" >&2
       grep -E '^(totals|summary):' "$out/$1.$2" | head -1 | awk '{print $2}'; }
for way in one all poll; do a=$(ir "$way" 200); b=$(ir "$way" 600); echo "$way $(( (b - a) / 400 ))"; done
