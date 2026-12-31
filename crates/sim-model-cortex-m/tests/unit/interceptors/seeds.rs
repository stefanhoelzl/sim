//! Random programs beside two copiers, functions of a seed, the same on every run: loads and stores of every width, split
//! ones, `LDM`, `STM`, `LDRD`, `STRD`, pushes, frames, starts by a wake-up and in the register's callback, stops, reads
//! of the counts, and halts in the middle, which the host resumes. The copies go below the stack pointer, where the
//! frames lie, above it, and into a small RAM. Lazy against eager, whole and in random slices; and the whole run against
//! the sliced one.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use sim_model_cortex_m::CortexM;

use super::{
    Board, CONSTANTS, Copier, Copy, LARGE, OTHER, SECOND, SMALL, Toy, cycle, machine, same, wait,
};
use crate::agenda::mov32;
use crate::random_sleeps::Draws;

/// The stack pointer. A frame's first five words, R0 to R3 and R12, lie in the output below it; its other three, the
/// return address among them, past its end, so that no program branches into data.
const STACK: u32 = LARGE + 0x8000;
const BELOW: u32 = STACK - 0x5C;

/// The cycles that every program ends within.
const END: u64 = 12_000;

/// The copies of `seed`: no unit of one writes what the other reads or writes, so that their order doesn't show.
fn copies(draws: &mut Draws) -> [Copy; 2] {
    let mut one = |from: [u32; 2], to: [u32; 2]| Copy {
        from: from[usize::from(draws.below(2) == 1)],
        to: to[usize::from(draws.below(2) == 1)],
        units: 1 + small(draws, 20),
        every: 1 + draws.below(16),
    };
    [
        one([LARGE + 0x1000, CONSTANTS], [BELOW, STACK + 0x40]),
        one([OTHER, LARGE + 0x1000], [SMALL, LARGE + 0x5000]),
    ]
}

/// A number below `n`.
fn small(draws: &mut Draws, n: u64) -> u32 {
    u32::try_from(draws.below(n)).expect("a small number")
}

/// The next instruction of a program: r4 holds the second copier's registers, the first's 16 bytes on; r5 and r6 lie in
/// or beside the ranges; r0 to r3 are free.
fn instruction(draws: &mut Draws) -> Vec<u16> {
    let mut below = |n: u64| u16::try_from(draws.below(n)).expect("a small number");
    let (rt, at) = (below(4), below(24));
    let base = 5 + below(2);
    // The copier: its registers' offset, in words, in a T1 encoding's immediate.
    let copier = below(2) * 4;
    let register = |op: u16, word: u16| op | (copier + word) << 6 | 4 << 3 | rt;
    let odd = 4 * at + 1 + below(3);
    match below(24) {
        // STR to START, to NOW, and to STOP, of r4, never 0; LDR of COUNT (T1, §C2.4.224, .78).
        0..=2 => vec![register(0x6000, 3)],
        3 => vec![register(0x6000, 1)],
        4 if below(3) == 0 => vec![0x6000 | (copier + 2) << 6 | 4 << 3 | 4],
        4 | 5 => vec![register(0x6800, 0)],
        // LDR, STR, LDRH, STRH, LDRB, STRB (T1, §C2.4.78, .224, .90, .228, .81, .226).
        6 => vec![0x6800 | at << 6 | base << 3 | rt],
        7 => vec![0x6000 | at << 6 | base << 3 | rt],
        8 => vec![0x8800 | at << 6 | base << 3 | rt],
        9 => vec![0x8000 | at << 6 | base << 3 | rt],
        10 => vec![0x7800 | at << 6 | base << 3 | rt],
        11 => vec![0x7000 | at << 6 | base << 3 | rt],
        // LDR.W and STR.W off a word (T3, §C2.4.78, .224).
        12 => vec![0xF8D0 | base, rt << 12 | odd],
        13 => vec![0xF8C0 | base, rt << 12 | odd],
        // LDM.W and STM.W of r0 to r3 (T2, §C2.4.72, .222).
        14 => vec![0xE890 | base, 0x000F],
        15 => vec![0xE880 | base, 0x000F],
        // LDRD and STRD of r0 and r1, or r2 and r3 (T1, §C2.4.87, .227).
        16 | 17 => vec![0xE9D0 | base, if rt < 2 { 0x0100 } else { 0x2300 } | at],
        18 | 19 => vec![0xE9C0 | base, if rt < 2 { 0x0100 } else { 0x2300 } | at],
        // PUSH and POP of r0 to r3 (T1, §C2.4.131, .127); SVC #0 (T1, §C2.4.250).
        20 => vec![0xB40F, 0xBC0F],
        21 => vec![0xDF00],
        // A halt, one time in four; NOPs (T1, §C2.4.128).
        22 if at < 6 => vec![0xBE00],
        _ => [vec![0x1800 | rt << 6], vec![0xBF00; usize::from(at)]].concat(),
    }
}

/// The program of `draws` beside `copies`: twelve rounds of 16 instructions, each round's bases near two of the ranges.
fn program(draws: &mut Draws, copies: [Copy; 2]) -> Vec<u16> {
    let places = copies.map(|copy| [copy.from, copy.to]).concat();
    let mut code = mov32(4, SECOND).to_vec();
    for _ in 0..12 {
        for base in [5, 6] {
            let place = places[usize::try_from(draws.below(4)).expect("an index")];
            let shift = 4 * small(draws, 12);
            // No access below a small RAM's first byte, and none over a frame's return address.
            let place = if place == BELOW { place } else { place + shift };
            code.extend(mov32(base, place));
        }
        for _ in 0..16 {
            code.extend(instruction(draws));
        }
    }
    code.extend(wait(150));
    code
}

fn made(seed: u64, lazy: bool) -> CortexM<Board> {
    let mut draws = Draws::new(seed);
    let copies = copies(&mut draws);
    let toy = Toy::new(copies.map(|copy| Copier::new(copy, lazy)));
    // The handler: LDR r1, [sp, #4]; LDR r2, [r5, #8]; ADDS r2, r2, r1; STR r2, [sp, #8]; BX lr.
    let handler = [0x9901, 0x68AA, 0x1852, 0x9202, 0x4770];
    machine(toy, STACK, &program(&mut draws, copies), &handler)
}

/// Runs `seed`, lazy beside eager, whole between its halts, or `sliced` in slices of 1 to 90 cycles: the eager machine
/// at its last halt, the halts before it, and the calls of the interceptors.
fn run(seed: u64, sliced: bool) -> (CortexM<Board>, u32, u32) {
    let [mut lazy, mut eager] = [true, false].map(|lazy| made(seed, lazy));
    let mut lengths = Draws::new(!seed);
    let last = last_halt(&eager);
    let (mut to, mut halts) = (0, 0);
    loop {
        to += if sliced { 1 + lengths.below(90) } else { END };
        lazy.run_until(cycle(to));
        eager.run_until(cycle(to));
        assert!(same(&lazy, &eager), "at cycle {to}, sliced: {sliced}");
        assert!(to < 50 * END, "the program ends");
        let Some(stop) = eager.stop() else { continue };
        if stop.pc == last {
            let called = lazy.bus().state().called();
            return (eager, halts, called);
        }
        halts += 1;
        for core in [&mut lazy, &mut eager] {
            core.resume(stop.pc + 2).expect("halted");
        }
    }
}

/// The address of the program's last halt.
fn last_halt(core: &CortexM<Board>) -> u32 {
    let flash = core.bus().view(super::FLASH).expect("the flash has bytes");
    let (halfwords, _) = flash[..0xE00].as_chunks();
    let halts = halfwords
        .iter()
        .rposition(|&h| u16::from_le_bytes(h) == 0xBE00);
    super::FLASH + 2 * u32::try_from(halts.expect("a halt")).expect("an offset")
}

fn check(seed: u64) {
    let (whole, halts, called) = run(seed, false);
    let (sliced, _, _) = run(seed, true);
    assert!(same(&whole, &sliced), "whole as in slices");
    assert!(called > 10, "{called} calls, {halts} halts");
}

mod lazy_as_eager {
    use super::check;

    sim_test_support::test_each!(check; [
        seed_1 = 1, seed_2 = 2, seed_3 = 3, seed_4 = 4, seed_5 = 5, seed_6 = 6, seed_7 = 7, seed_8 = 8,
        seed_9 = 9, seed_10 = 10, seed_11 = 11, seed_12 = 12, seed_13 = 13, seed_14 = 14, seed_15 = 15, seed_16 = 16,
        seed_17 = 17, seed_18 = 18, seed_19 = 19, seed_20 = 20, seed_21 = 21, seed_22 = 22, seed_23 = 23, seed_24 = 24,
        seed_25 = 25, seed_26 = 26, seed_27 = 27, seed_28 = 28, seed_29 = 29, seed_30 = 30, seed_31 = 31, seed_32 = 32,
        seed_33 = 33, seed_34 = 34, seed_35 = 35, seed_36 = 36, seed_37 = 37, seed_38 = 38, seed_39 = 39, seed_40 = 40,
        seed_41 = 41, seed_42 = 42, seed_43 = 43, seed_44 = 44, seed_45 = 45, seed_46 = 46, seed_47 = 47, seed_48 = 48,
    ]);
}
