//! A test-only interpreter of one PIO state machine running the SWD packet program (RP2350 Datasheet r8 §11.4 and
//! §11.5).
//!
//! It has no decoder: it runs a closed set of instruction forms, exactly those of the program and of the driver's
//! forced instructions, each encoded from the tables of §11.4. The listing of the program is in these forms, and a
//! test checks that it encodes to the words `pio_asm!` assembles; a forced word runs as the form whose encoding it
//! is. It models the configuration the program runs under, both shift registers shifting right with automatic pull
//! and push, and from the setup's registers the side-set (`SIDESET_COUNT`, `SIDE_EN`, `SIDE_PINDIR`), the pin
//! mapping, the wrap, the FIFOs, and `SM_RESTART`. It doesn't model the two system clocks of the input synchronizers
//! (§11.5.6.3): `in pins` reads the inputs after the last cycle, which hold the same bit of the target as two system
//! clocks earlier, since the program samples only at the end of a low phase of two PIO cycles.

use super::program::{ENTRY, Reg};
use crate::program::FJOIN_RX;
use std::collections::VecDeque;

/// The loop over the request bits.
pub(super) const REQUEST: u8 = 5;
/// The loop over the acknowledgment bits.
pub(super) const ACK: u8 = 10;
/// The loop over the data bits.
pub(super) const BIT: u8 = 18;
/// The drain loop.
pub(super) const DRAIN: u8 = 28;
/// The loop over the idle cycles.
pub(super) const ILOOP: u8 = 26;
/// Where a packet with an acknowledgment other than OK goes, and where the drain waits.
pub(super) const FAIL: u8 = 29;

/// The depth of each FIFO.
const DEPTH: usize = 4;
/// `SHIFTCTRL` `FJOIN_TX` (Table 1053): a change of it flushes both FIFOs too, as one of `FJOIN_RX` does.
pub(super) const FJOIN_TX: u32 = 1 << 30;
/// The one value of `SHIFTCTRL` the interpreter runs under: both thresholds 32, both directions right, automatic pull
/// and push, and every other field 0: no FIFO join, and `IN_COUNT` 0.
const SHIFT_RIGHT_AUTO: u32 = 0b1111 << 16;
/// The fields of `EXECCTRL` the interpreter models: `SIDE_EN`, `SIDE_PINDIR`, `WRAP_TOP`, and `WRAP_BOTTOM`; it runs
/// with every other field 0.
const MODELED_EXEC: u32 = 0b11 << 29 | 0x3FF << 7;
/// The threshold of the automatic pull and push.
const THRESHOLD: u32 = 32;

/// The destination of an `out` (§11.4.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OutTo {
    /// `pins`, 000.
    Pins,
    /// `x`, 001.
    X,
    /// `null`, 011.
    Null,
    /// `pindirs`, 100.
    Pindirs,
    /// `pc`, 101.
    Pc,
}

/// The destination of a `set` (§11.4.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SetTo {
    /// `pins`, 000.
    Pins,
    /// `x`, 001.
    X,
    /// `y`, 010.
    Y,
    /// `pindirs`, 100.
    Pindirs,
}

/// The condition of a `jmp` (§11.4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum When {
    /// Always, 000.
    Always,
    /// `x--`, 010: `X` nonzero, decremented either way.
    XDec,
    /// `x!=y`, 101.
    XNeY,
}

/// The `mov` forms (§11.4.10): destination, operation, and source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mov {
    /// `mov pins, null`: 000, 00, 011.
    PinsNull,
    /// `mov x, ::isr`: 001, 10, 110.
    XReversedIsr,
    /// `nop`, `mov y, y`: 010, 00, 010.
    Nop,
    /// `mov pindirs, null`: 011, 00, 011.
    PindirsNull,
    /// `mov isr, null`: 110, 00, 011.
    IsrNull,
    /// `mov isr, ~null`: 110, 01, 011.
    IsrOnes,
}

/// An instruction form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    /// `jmp` (§11.4.2).
    Jmp(When, u8),
    /// `in pins, n` (§11.4.4).
    InPins(u8),
    /// `out` (§11.4.5).
    Out(OutTo, u8),
    /// `push block` (§11.4.6).
    Push,
    /// `mov` (§11.4.10).
    Mov(Mov),
    /// `set` (§11.4.12).
    Set(SetTo, u8),
}

/// An instruction: its form, its optional side-set of SWCLK, and its delay, under `.side_set 1 opt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Instr {
    /// The form.
    pub(super) form: Form,
    /// SWCLK's level, if it sets one.
    pub(super) side: Option<bool>,
    /// The delay cycles.
    pub(super) delay: u8,
}

/// `form` without side-set or delay.
pub(super) const fn bare(form: Form) -> Instr {
    Instr {
        form,
        side: None,
        delay: 0,
    }
}

/// `form` with side-set `side` and `delay`.
pub(super) const fn side(form: Form, side: bool, delay: u8) -> Instr {
    Instr {
        form,
        side: Some(side),
        delay,
    }
}

/// A bit count of `in` or `out`: 32 is 0.
const fn count(n: u8) -> u16 {
    n as u16 & 0x1F
}

impl Form {
    /// The encoding without delay and side-set.
    const fn encode(self) -> u16 {
        match self {
            Self::Jmp(when, address) => {
                let when = match when {
                    When::Always => 0b000,
                    When::XDec => 0b010,
                    When::XNeY => 0b101,
                };
                when << 5 | address as u16
            }
            Self::InPins(n) => 0b010 << 13 | count(n),
            Self::Out(to, n) => {
                let to = match to {
                    OutTo::Pins => 0b000,
                    OutTo::X => 0b001,
                    OutTo::Null => 0b011,
                    OutTo::Pindirs => 0b100,
                    OutTo::Pc => 0b101,
                };
                0b011 << 13 | to << 5 | count(n)
            }
            Self::Push => 0b100 << 13 | 1 << 5,
            Self::Mov(mov) => {
                let (to, op, from) = match mov {
                    Mov::PinsNull => (0b000, 0b00, 0b011),
                    Mov::XReversedIsr => (0b001, 0b10, 0b110),
                    Mov::Nop => (0b010, 0b00, 0b010),
                    Mov::PindirsNull => (0b011, 0b00, 0b011),
                    Mov::IsrNull => (0b110, 0b00, 0b011),
                    Mov::IsrOnes => (0b110, 0b01, 0b011),
                };
                0b101 << 13 | to << 5 | op << 3 | from
            }
            Self::Set(to, data) => {
                let to = match to {
                    SetTo::Pins => 0b000,
                    SetTo::X => 0b001,
                    SetTo::Y => 0b010,
                    SetTo::Pindirs => 0b100,
                };
                0b111 << 13 | to << 5 | data as u16
            }
        }
    }
}

impl Instr {
    /// The encoding under `.side_set 1 opt`: bit 12 the side-set enable, bit 11 SWCLK's level, bits 8 to 10 the
    /// delay.
    pub(super) const fn encode(self) -> u16 {
        let side = match self.side {
            Some(high) => 0b10 | high as u16,
            None => 0,
        };
        self.form.encode() | (side << 3 | self.delay as u16) << 8
    }
}

/// The program's listing, slot by slot, as `swd::program` documents it.
pub(super) fn listing() -> Vec<Instr> {
    use Form::{InPins, Jmp, Out, Push, Set};
    vec![
        bare(Out(OutTo::Pindirs, 27)),
        bare(InPins(32)),
        side(Out(OutTo::Pc, 5), false, 0),
        bare(Set(SetTo::Pindirs, 1)),
        bare(Set(SetTo::X, 7)),
        side(Out(OutTo::Pins, 1), false, 1),
        side(Jmp(When::XDec, REQUEST), true, 1),
        side(Set(SetTo::Pindirs, 0), false, 1),
        side(Set(SetTo::X, 2), true, 1),
        side(Form::Mov(Mov::Nop), false, 1),
        side(InPins(1), true, 1),
        side(Jmp(When::XDec, ACK), false, 1),
        bare(Form::Mov(Mov::XReversedIsr)),
        bare(Jmp(When::XNeY, FAIL)),
        bare(Out(OutTo::Pc, 5)),
        side(Form::Mov(Mov::Nop), true, 1),
        side(Set(SetTo::Pindirs, 1), false, 0),
        bare(Out(OutTo::X, 13)),
        side(Out(OutTo::Pins, 1), false, 1),
        side(InPins(1), true, 0),
        bare(Jmp(When::XDec, BIT)),
        side(Push, false, 0),
        bare(Set(SetTo::Pins, 0)),
        side(Jmp(When::Always, ENTRY), true, 1),
        bare(Set(SetTo::Pindirs, 1)),
        bare(Out(OutTo::X, 27)),
        side(Set(SetTo::Pins, 0), false, 1),
        side(Jmp(When::XDec, ILOOP), true, 1),
        bare(Form::Mov(Mov::IsrOnes)),
        bare(Out(OutTo::Null, 32)),
        bare(Push),
        bare(Jmp(When::Always, DRAIN)),
    ]
}

/// Every instruction the driver forces.
fn forced() -> [Instr; 11] {
    [
        bare(Form::Mov(Mov::PinsNull)),
        bare(Form::Mov(Mov::PindirsNull)),
        bare(Form::Mov(Mov::IsrNull)),
        bare(Form::Set(SetTo::Pins, 0)),
        bare(Form::Set(SetTo::Pindirs, 1)),
        bare(Form::Set(SetTo::Y, 4)),
        bare(Form::Jmp(When::Always, ENTRY)),
        side(Form::Mov(Mov::Nop), true, 0),
        side(Form::Mov(Mov::Nop), false, 0),
        side(Form::Set(SetTo::Pins, 0), false, 0),
        side(Form::Set(SetTo::Pins, 1), false, 0),
    ]
}

/// The instruction a forced `word` runs: the first of the forced instructions and the listing that encodes to it.
pub(super) fn instruction(word: u16) -> Instr {
    forced()
        .into_iter()
        .chain(listing())
        .find(|instr| instr.encode() == word)
        .expect("a forced or listed instruction encodes to the word")
}

/// `n` low bits set, 0 to 32.
fn low(n: u32) -> u32 {
    u32::MAX.checked_shr(32 - n).unwrap_or(0)
}

/// The 5-bit field of `value` from bit `shift` on: a slot or a delay.
fn slot(value: u32, shift: u32) -> u8 {
    u8::try_from(value >> shift & 0x1F).expect("a 5-bit field fits a byte")
}

/// What an instruction did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Did {
    /// It completed; the program counter moves on.
    Next,
    /// It jumped.
    Jump(u8),
    /// It stalled; it runs again on the next cycle.
    Stall,
}

/// One state machine of a block, with the pin latches of the block's GPIO 0 to 31.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Pio {
    /// The instruction memory.
    code: Vec<Instr>,
    /// The program counter.
    pub(super) pc: u8,
    /// Scratch `X`.
    pub(super) x: u32,
    /// Scratch `Y`.
    pub(super) y: u32,
    /// The ISR.
    pub(super) isr: u32,
    /// Its shift count.
    pub(super) isr_count: u32,
    /// The OSR.
    pub(super) osr: u32,
    /// Its shift count.
    pub(super) osr_count: u32,
    /// The TX FIFO.
    pub(super) tx: VecDeque<u32>,
    /// The RX FIFO.
    pub(super) rx: VecDeque<u32>,
    /// `SMx_CLKDIV`.
    pub(super) clkdiv: u32,
    /// `SMx_EXECCTRL`.
    pub(super) execctrl: u32,
    /// `SMx_SHIFTCTRL`.
    pub(super) shiftctrl: u32,
    /// `SMx_PINCTRL`.
    pub(super) pinctrl: u32,
    /// `CTRL`'s enable bit of the state machine.
    pub(super) enabled: bool,
    /// The delay cycles left.
    delay: u8,
    /// Whether the last cycle stalled.
    pub(super) stalled: bool,
    /// The output levels of GPIO 0 to 31.
    pub(super) levels: u32,
    /// The output enables of GPIO 0 to 31.
    pub(super) dirs: u32,
}

impl Pio {
    /// The state machine at reset with the program loaded (Tables 1051 to 1056: the clock divider 1, `WRAP_TOP` 31,
    /// both shifts right, `SET_COUNT` 5).
    pub(super) fn new() -> Self {
        Self {
            code: listing(),
            pc: 0,
            x: 0,
            y: 0,
            isr: 0,
            isr_count: 0,
            osr: 0,
            osr_count: 32,
            tx: VecDeque::new(),
            rx: VecDeque::new(),
            clkdiv: 1 << 16,
            execctrl: 0x1F << 12,
            shiftctrl: 0b11 << 18,
            pinctrl: 5 << 26,
            enabled: false,
            delay: 0,
            stalled: false,
            levels: 0,
            dirs: 0,
        }
    }

    /// Writes `value` to `reg`; `CTRL` as for state machine 0.
    pub(super) fn write(&mut self, reg: Reg, value: u32) {
        match reg {
            Reg::Ctrl => {
                self.enabled = value & 1 == 1;
                if value >> 4 & 1 == 1 {
                    self.restart();
                }
            }
            Reg::ClkDiv => self.clkdiv = value,
            Reg::ExecCtrl => self.execctrl = value & !(1 << 31),
            Reg::ShiftCtrl => {
                if (self.shiftctrl ^ value) & (FJOIN_RX | FJOIN_TX) != 0 {
                    self.tx.clear();
                    self.rx.clear();
                }
                self.shiftctrl = value;
            }
            Reg::PinCtrl => self.pinctrl = value,
        }
    }

    /// `SM_RESTART` (Table 1038): the shift counters and the ISR cleared, the delay and a stall too; not the OSR,
    /// `X`, `Y`, or the program counter.
    fn restart(&mut self) {
        self.isr = 0;
        self.isr_count = 0;
        self.osr_count = 32;
        self.delay = 0;
        self.stalled = false;
    }

    /// Runs the forced instruction `word` at once, without its delay (§11.5.7); a jump sets the program counter.
    pub(super) fn force(&mut self, word: u16, wire: u32) {
        let did = self.exec(instruction(word), wire);
        assert_ne!(did, Did::Stall, "the forced instruction {word:#06x} stalls");
        if let Did::Jump(to) = did {
            self.pc = to;
        }
        self.stalled = false;
    }

    /// Runs one cycle with `wire` the levels of the GPIO inputs.
    pub(super) fn cycle(&mut self, wire: u32) {
        if !self.enabled {
            return;
        }
        assert_eq!(self.shiftctrl, SHIFT_RIGHT_AUTO, "a modeled SHIFTCTRL");
        assert_eq!(self.execctrl & !MODELED_EXEC, 0, "a modeled EXECCTRL");
        if self.delay > 0 {
            self.delay -= 1;
            self.refill();
            return;
        }
        let instr = self.code[usize::from(self.pc)];
        let did = self.exec(instr, wire);
        self.stalled = did == Did::Stall;
        if !self.stalled {
            self.delay = self.side_set(instr).1;
            self.pc = match did {
                Did::Jump(to) => to,
                Did::Next | Did::Stall => self.next_pc(),
            };
        }
        self.refill();
    }

    /// The slot after the program counter, with the wrap: `WRAP_TOP` and `WRAP_BOTTOM` of `EXECCTRL`.
    fn next_pc(&self) -> u8 {
        if self.pc == slot(self.execctrl, 12) {
            slot(self.execctrl, 7)
        } else {
            self.pc + 1
        }
    }

    /// The automatic pull of a cycle that isn't an `out`'s (§11.5.4.2).
    fn refill(&mut self) {
        if self.osr_count >= THRESHOLD
            && let Some(word) = self.tx.pop_front()
        {
            self.osr = word;
            self.osr_count = 0;
        }
    }

    /// The side-set of `instr` under the configuration, the value of its pins if it sets them, and its delay
    /// (§11.5.1): `SIDESET_COUNT` bits from the top of the 5-bit field, the first of them the enable when `SIDE_EN`
    /// is set.
    fn side_set(&self, instr: Instr) -> (Option<u32>, u8) {
        let field = u32::from(instr.encode() >> 8 & 0x1F);
        let count = self.pinctrl >> 29;
        let enable = self.execctrl >> 30 & 1;
        let bits = field.checked_shr(5 - count).unwrap_or(0);
        let active = enable == 0 || bits >> count.saturating_sub(1) & 1 == 1;
        let value = bits & low(count.saturating_sub(enable));
        (active.then_some(value), slot(field & low(5 - count), 0))
    }

    /// Writes `value` to `count` pins from `base` of `latch`, wrapping after GPIO 31 (§11.5.6).
    fn map(latch: &mut u32, base: u32, count: u32, value: u32) {
        let mask = low(count).rotate_left(base);
        *latch = *latch & !mask | value.rotate_left(base) & mask;
    }

    /// Writes `value` to the `out` pins of `latch`.
    fn out_pins(&self, latch: u32, value: u32) -> u32 {
        let mut latch = latch;
        Self::map(
            &mut latch,
            self.pinctrl & 0x1F,
            self.pinctrl >> 20 & 0x3F,
            value,
        );
        latch
    }

    /// Writes `value` to the `set` pins of `latch`.
    fn set_pins(&self, latch: u32, value: u32) -> u32 {
        let mut latch = latch;
        Self::map(
            &mut latch,
            self.pinctrl >> 5 & 0x1F,
            self.pinctrl >> 26 & 7,
            value,
        );
        latch
    }

    /// Runs one cycle of `instr`: its operation, then its side-set, which takes precedence on a pin both write and
    /// acts even when the instruction stalls.
    fn exec(&mut self, instr: Instr, wire: u32) -> Did {
        let did = self.operate(instr.form, wire);
        if let (Some(value), _) = self.side_set(instr) {
            let base = self.pinctrl >> 10 & 0x1F;
            let pins = (self.pinctrl >> 29).saturating_sub(self.execctrl >> 30 & 1);
            if self.execctrl >> 29 & 1 == 1 {
                Self::map(&mut self.dirs, base, pins, value);
            } else {
                Self::map(&mut self.levels, base, pins, value);
            }
        }
        did
    }

    /// The operation of `form`.
    fn operate(&mut self, form: Form, wire: u32) -> Did {
        match form {
            Form::Jmp(when, to) => self.jump(when, to),
            Form::InPins(n) => self.shift_in(wire.rotate_right(self.pinctrl >> 15 & 0x1F), n),
            Form::Out(to, n) => self.shift_out(to, n),
            Form::Push => {
                assert!(self.rx.len() < DEPTH, "the harness drains the RX FIFO");
                self.rx.push_back(self.isr);
                self.isr = 0;
                self.isr_count = 0;
                Did::Next
            }
            Form::Mov(mov) => {
                self.mov(mov);
                Did::Next
            }
            Form::Set(to, data) => {
                let data = u32::from(data);
                match to {
                    SetTo::Pins => self.levels = self.set_pins(self.levels, data),
                    SetTo::X => self.x = data,
                    SetTo::Y => self.y = data,
                    SetTo::Pindirs => self.dirs = self.set_pins(self.dirs, data),
                }
                Did::Next
            }
        }
    }

    /// A `jmp`.
    fn jump(&mut self, when: When, to: u8) -> Did {
        let taken = match when {
            When::Always => true,
            When::XDec => {
                let x = self.x;
                self.x = x.wrapping_sub(1);
                x != 0
            }
            When::XNeY => self.x != self.y,
        };
        if taken { Did::Jump(to) } else { Did::Next }
    }

    /// `in` of the `n` low bits of `data`, shifting right, with the automatic push (§11.5.4.1).
    fn shift_in(&mut self, data: u32, n: u8) -> Did {
        let n = u32::from(n);
        let data = data & low(n);
        self.isr = self.isr.checked_shr(n).unwrap_or(0) | data.checked_shl(32 - n).unwrap_or(0);
        self.isr_count = (self.isr_count + n).min(32);
        if self.isr_count >= THRESHOLD {
            assert!(self.rx.len() < DEPTH, "the harness drains the RX FIFO");
            self.rx.push_back(self.isr);
            self.isr = 0;
            self.isr_count = 0;
        }
        Did::Next
    }

    /// `out` of `n` bits to `to`, shifting right, with the automatic pull (§11.5.4.2).
    fn shift_out(&mut self, to: OutTo, n: u8) -> Did {
        if self.osr_count >= THRESHOLD {
            self.refill();
            return Did::Stall;
        }
        let n = u32::from(n);
        let data = self.osr & low(n);
        self.osr = self.osr.checked_shr(n).unwrap_or(0);
        self.osr_count = (self.osr_count + n).min(32);
        let did = match to {
            OutTo::Pins => {
                self.levels = self.out_pins(self.levels, data);
                Did::Next
            }
            OutTo::X => {
                self.x = data;
                Did::Next
            }
            OutTo::Null => Did::Next,
            OutTo::Pindirs => {
                self.dirs = self.out_pins(self.dirs, data);
                Did::Next
            }
            OutTo::Pc => Did::Jump(slot(data, 0)),
        };
        self.refill();
        did
    }

    /// A `mov`.
    fn mov(&mut self, mov: Mov) {
        match mov {
            Mov::PinsNull => self.levels = self.out_pins(self.levels, 0),
            Mov::XReversedIsr => self.x = self.isr.reverse_bits(),
            Mov::Nop => {}
            Mov::PindirsNull => self.dirs = self.out_pins(self.dirs, 0),
            Mov::IsrNull => {
                self.isr = 0;
                self.isr_count = 0;
            }
            Mov::IsrOnes => {
                self.isr = u32::MAX;
                self.isr_count = 0;
            }
        }
    }
}
