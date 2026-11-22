//! Unit tests of the RCC beyond its L3 requirement tests: the clock tree and its gates
//! (RCC-050-bus-clock-gating..RCC-052-clock-disable-latency, RCC-063-msi-range), the peripheral reset lines
//! (RCC-077-rstr-assert, RCC-087-rstr-release, RCC-088-system-reset-or), the backup domain
//! (RCC-090-bdcr-dbp-gate..RCC-096-lsesysrdy-clear), PLL1 (RCC-099-pll1rdy-set..RCC-110-pll1ren-held), and the
//! register rules (RCC-005-access-widths, RCC-007-csr-range-write-gate, RCC-008-seccfgr-tzen0).

use super::Rcc;
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{Clock, Freq, Instant, OutputHandle};

mod access;
mod backup;
mod clocks;
mod gate;
mod pll;
mod resets;

const CR: u32 = 0x00;
const ICSCR1: u32 = 0x08;
const CFGR1: u32 = 0x1C;
const PLL1CFGR: u32 = 0x28;
const PLL1DIVR: u32 = 0x34;
const PLL1FRACR: u32 = 0x38;
const PLL2FRACR: u32 = 0x40;
const PLL3FRACR: u32 = 0x48;
const AHB1RSTR: u32 = 0x60;
const AHB2RSTR1: u32 = 0x64;
const APB1RSTR1: u32 = 0x74;
const APB2RSTR: u32 = 0x7C;
const AHB1ENR: u32 = 0x88;
const AHB2ENR1: u32 = 0x8C;
const AHB3ENR: u32 = 0x94;
const APB1ENR1: u32 = 0x9C;
const APB2ENR: u32 = 0xA4;
const BDCR: u32 = 0xF0;
const CSR: u32 = 0xF4;
const SECCFGR: u32 = 0x110;

/// A clock output's handle, taken from the description.
type ClockLine = fn(&Rcc) -> OutputHandle<Rcc, Clock>;

/// `hz` as a running clock's frequency.
fn clock(hz: u64) -> Option<Freq> {
    Freq::hz(hz).ok()
}

/// The instant `ps` picoseconds after zero.
const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// `n` cycles of `hclk` at reset (4 MHz) after zero.
const fn hc(n: u64) -> Instant {
    Instant::from_ps(n * 250_000)
}

/// `t` plus `ps` picoseconds.
const fn plus(t: Instant, ps: u64) -> Instant {
    Instant::from_ps(t.as_ps() + ps)
}

/// The last picosecond before `t`.
const fn before(t: Instant) -> Instant {
    Instant::from_ps(t.as_ps() - 1)
}

/// A harness of the power-on RCC at address 0.
fn harness() -> Harness {
    Harness::of(Rcc::default()).expect("the harness builds")
}

/// A harness of the power-on RCC and its clock output `line`.
fn with_line(line: ClockLine) -> (Harness, OutputHandle<Rcc, Clock>) {
    let rcc = Rcc::default();
    let handle = line(&rcc);
    (Harness::of(rcc).expect("the harness builds"), handle)
}

/// A word write of `value` at `offset`, which goes through.
fn write(h: &mut Harness, offset: u32, value: u32) {
    assert_eq!(
        h.access(Request::write(offset, value)),
        Reply::ok(0),
        "write {offset:#x}"
    );
}

/// `register` at `t`, read through its views.
fn at(h: &mut Harness, t: Instant, register: u32) -> u32 {
    h.advance_to(t);
    h.peek(register).expect("a register")
}

/// `ICSCR1` selecting MSIS range `range` (MSIRGSEL = 1, MSIKRANGE = 4).
const fn icscr1(range: u32) -> u32 {
    range << 28 | 0x0480_0000
}
