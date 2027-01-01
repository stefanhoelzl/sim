//! The hand-worked cases of a board with a bus beside it, in the notation of specs/architecture/bench-peripherals.md,
//! "The hand-worked cases": accesses of the window, words of memory, and the lines, each at its bench cycle.
//!
//! The specification's RAM at 0 lies at [`RAM`] here, the SRAM's base, and an address that a register holds is written
//! `RAM + a`. Its range that refuses each write by its state is the SRAM's last 4 KB on the test chip [`Refusing`], from
//! [`REFUSED`] on. No range of this machine takes a read and has no route for a write, so a case of one runs at the
//! SRAM's end, from [`END`] on, which has no route at all.

use sim::memory::{Bus, Chip, Transfer, Width};
use sim::signal::Digital;

use super::{BENCH_PERIPHERALS, at, bus, read, write};
use crate::BenchMachine;
use crate::board::{dma, fifo};
use crate::cpu_only::{SRAM, SRAM_SIZE};
use crate::machine::{Refusing, Swapped};

/// The RAM of the cases.
pub(super) const RAM: u32 = SRAM;
/// The offset from [`RAM`] of the 4 KB whose writes [`Refusing`] refuses.
pub(super) const REFUSED: u32 = SRAM_SIZE - 0x1000;
/// The offset from [`RAM`] past its last byte.
pub(super) const END: u32 = SRAM_SIZE;
/// An address that nothing routes.
pub(super) const NOWHERE: u32 = 0x3000_0000;
/// `OWN` of a descriptor's status word.
pub(super) const OWN: u32 = 1 << 31;

/// One access of a case at a bench cycle: `W` writes a register, `R` reads one and expects its value; `M` expects the
/// word and `H` the halfword at an offset of the RAM, and `S` stores a word there, as the core does; `L` expects the
/// ten lines.
#[derive(Clone, Copy, Debug)]
pub(super) enum Op {
    W(u64, u32, u32),
    R(u64, u32, u32),
    M(u64, u32, u32),
    H(u64, u32, u32),
    S(u64, u32, u32),
    L(u64, u32),
}

use Op::{H, L, M, R, S, W};

/// The address of the register at `offset` of the window.
pub(super) const fn register(offset: u32) -> u32 {
    BENCH_PERIPHERALS + offset
}

/// The words 1 to 4 at the RAM's start, `RAM4` of the specification.
pub(super) const RAM4: [Op; 4] = [S(0, 0, 1), S(0, 4, 2), S(0, 8, 3), S(0, 12, 4)];

/// The writes at `t` that start the channel at `channel` with `ctrl`, from `src` to `dst`, `n` beats.
pub(super) const fn start_at(
    t: u64,
    channel: u32,
    ctrl: u32,
    (src, dst, n): (u32, u32, u32),
) -> [Op; 4] {
    [
        W(t, channel + 0x04, src),
        W(t, channel + 0x08, dst),
        W(t, channel + 0x0C, n),
        W(t, channel, ctrl),
    ]
}

/// The five words of a descriptor at the offset `a` of the RAM.
pub(super) const fn descriptor(a: u32, words: [u32; 5]) -> [Op; 5] {
    [
        S(0, a, words[0]),
        S(0, a + 4, words[1]),
        S(0, a + 8, words[2]),
        S(0, a + 12, words[3]),
        S(0, a + 16, words[4]),
    ]
}

/// The ten lines after every operation up to the cycle `c`, bit n line n.
pub(super) fn lines<C: Chip<State = BenchMachine>>(bus: &mut Bus<C>, c: u64) -> u32 {
    bus.wake(at(c));
    let board = &bus.state().chip.board;
    let bit = |(n, line): (u32, &Digital)| u32::from(*line == Digital::HIGH) << n;
    let idle = &board.fifo.ends[1].outs.values()[fifo::IDLE_LINE];
    (0..)
        .zip(board.dma.outs.values()[dma::LINE0..].iter().chain([idle]))
        .map(bit)
        .sum()
}

/// The value of `width` at the offset `a` of the RAM after every operation up to the cycle `c`.
fn memory<C: Chip<State = BenchMachine>>(bus: &mut Bus<C>, c: u64, a: u32, width: Width) -> u32 {
    bus.wake(at(c));
    bus.fetch(RAM + a, width).expect("the RAM answers")
}

/// The core's store of `value` at the offset `a` of the RAM.
fn store<C: Chip<State = BenchMachine>>(bus: &mut Bus<C>, c: u64, a: u32, value: u32) {
    bus.wake(at(c));
    let word = Transfer::new(RAM + a, Width::W32).expect("an aligned word");
    bus.write(word, value, || at(c)).expect("the RAM answers");
}

/// The accesses of `parts` on a new bus of `C`, each value against the expected one; the bus.
pub(super) fn run_on<C: Chip<State = BenchMachine>>(name: &str, parts: &[&[Op]]) -> Bus<C> {
    let mut bus = bus::<C>();
    for (k, op) in parts.concat().into_iter().enumerate() {
        let seen = match op {
            W(c, offset, value) => {
                write(&mut bus, c, offset, value).expect("the window takes a word");
                continue;
            }
            // The RAM before the case, the range that refuses the core's stores included.
            S(0, a, value) => {
                let at = a as usize;
                bus.view_mut(RAM).expect("the RAM has a view")[at..at + 4]
                    .copy_from_slice(&value.to_le_bytes());
                continue;
            }
            S(c, a, value) => {
                store(&mut bus, c, a, value);
                continue;
            }
            R(c, offset, want) => (read(&mut bus, c, offset).expect("a word"), want),
            M(c, a, want) => (memory(&mut bus, c, a, Width::W32), want),
            H(c, a, want) => (memory(&mut bus, c, a, Width::W16), want),
            L(c, want) => (lines(&mut bus, c), want),
        };
        assert_eq!(seen.0, seen.1, "{name}: access {}, {op:x?}", k + 1);
    }
    bus
}

/// The case of `parts` on the bench machine and on [`Swapped`], whose connections come in the reverse order: the same
/// values on both; the bench machine's bus.
pub(super) fn check(name: &str, parts: &[&[Op]]) -> Bus<BenchMachine> {
    run_on::<Swapped>(name, parts);
    run_on(name, parts)
}

/// The case of `parts` on [`Refusing`], the bench machine whose RAM refuses each write from [`REFUSED`] on.
pub(super) fn check_refused(name: &str, parts: &[&[Op]]) -> Bus<Refusing> {
    run_on(name, parts)
}

/// The counts of the DMA and the FIFOs on `bus` up to the cycle `c`.
pub(super) fn counts<C: Chip<State = BenchMachine>>(bus: &Bus<C>, c: u64) -> crate::DmaEvents {
    bus.state().dma_events(at(c))
}
