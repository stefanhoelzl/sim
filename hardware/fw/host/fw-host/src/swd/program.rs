//! The SWD packet program and what configures a state machine for it (RP2350 Datasheet r8 §11.4, §11.5, and §11.7,
//! Tables 1038 and 1051 to 1056).
//!
//! The program runs on one state machine with SWCLK as its optional side-set pin, GPIO 16, and SWDIO as the base of
//! `out`, `set`, and `in`, GPIO 17. `out` writes six pins, 17 to 22, so `out pindirs` sets the directions of SWDIO
//! (bit 0) and NRST (bit 5, GPIO 22), and every `out pins` writes NRST's level 0: the program only pulls NRST low or
//! releases it. Both shift registers shift right, with automatic pull and push at 32 bits, so a packet is a bit
//! stream from its least significant bit on. `Y` holds 4, the OK acknowledgment bit-reversed.
//!
//! The entry's `out pc` waits for the next packet: on an empty OSR, automatic pull stalls it until the TX FIFO holds a
//! word (§11.5.4.2), with SWCLK low by its side-set. A transfer packet's tail jumps back to the entry; the pins and the
//! idle packet end in `answer`, whose `in pins, 32` fills the ISR, so automatic push answers their one RX word. A
//! transfer keeps its acknowledgment bits in the ISR, so its first RX word holds them and the first 29 data bits.
//!
//! Every SWD bit takes four PIO cycles, two with SWCLK low and two with it high. The host changes SWDIO as SWCLK
//! falls, and the target samples it as SWCLK rises; the host samples the target's bits as SWCLK rises, at the end of
//! their low phase, as CMSIS-DAP's `SW_READ_BIT` does. The input synchronizers delay what `in pins` sees by two system
//! clocks (§11.5.6.3, p. 824), at most the two PIO cycles of the low phase, so the sample still falls within the
//! bit, which the target drives from just after the rising edge before.
//!
//! ```text
//!  slot  label       instruction                 SWCLK
//!   0    levels:     out pindirs, 27             -        the pins packet: directions of 17 to 22
//!   1    answer:     in pins, 32                 -        .wrap_target; the levels, or an idle packet's answer
//!   2    entry:      out pc, 5 side 0            low      waits for the next packet
//!   3    transfer:   set pindirs, 1              -        drive SWDIO
//!   4                set x, 7                    -
//!   5    request:    out pins, 1 side 0 [1]      low      8 request bits
//!   6                jmp x-- request side 1 [1]  high
//!   7                set pindirs, 0 side 0 [1]   low      release SWDIO: the turnaround
//!   8                set x, 2 side 1 [1]         high
//!   9                nop side 0 [1]              low
//!  10    ack:        in pins, 1 side 1 [1]       high     3 acknowledgment bits
//!  11                jmp x-- ack side 0 [1]      low
//!  12                mov x, ::isr                -
//!  13                jmp x!=y fail               -        not OK: answer the acknowledgment, then drain
//!  14                out pc, 5                   -        to data for a read, to write_turn for a write
//!  15    write_turn: nop side 1 [1]              high     the turnaround of a write
//!  16                set pindirs, 1 side 0       low      drive SWDIO
//!  17    data:       out x, 13                   -        32, so 33 bits: data and parity
//!  18    bit:        out pins, 1 side 0 [1]      low
//!  19                in pins, 1 side 1           high     read data, or a write's echo
//!  20                jmp x-- bit                 -
//!  21                push side 0                 low      the last data bits and the parity
//!  22                set pins, 0                 -        a driven SWDIO idles low
//!  23                jmp entry side 1 [1]        high     a read's turnaround or a write's idle cycle
//!  24    idle:       set pindirs, 1              -        the idle packet: drive SWDIO
//!  25                out x, 27                   -        n - 1
//!  26    iloop:      set pins, 0 side 0 [1]      low      n idle cycles, SWDIO low
//!  27                jmp x-- iloop side 1 [1]    high     .wrap
//!  28    drain:      mov isr, ~null              -        "not run"
//!  29    fail:       out null, 32                -        the rest of the packet's word
//!  30                push                        -
//!  31                jmp drain                   -
//! ```

use crate::program::{self as fields, FJOIN_RX, SLOTS, clkdiv, jmp, set};
use fw_protocol::{OutOfRange, Pin};
use pio::{InstructionOperands, MovDestination, MovOperation, MovSource, Program};
use pio::{SetDestination, pio_asm};

/// The pins packet: `out pc` jumps here.
pub(crate) const LEVELS: u8 = 0;
/// Where every packet starts.
pub(crate) const ENTRY: u8 = 2;
/// The transfer packet.
pub(crate) const TRANSFER: u8 = 3;
/// The turnaround of a write, before its data.
pub(crate) const WRITE_TURN: u8 = 15;
/// The idle packet.
pub(crate) const IDLE: u8 = 24;
/// The data phase.
pub(crate) const DATA: u8 = 17;
/// The slot after which execution wraps to `ANSWER`: the end of the idle loop.
pub(crate) const WRAP_TOP: u8 = 27;
/// Where execution wraps to: the answer of a pins packet or an idle packet, which falls into the entry.
pub(crate) const ANSWER: u8 = 1;

/// SWCLK, the side-set pin.
pub(crate) const SWCLK: Pin = Pin::new::<16>();
/// SWDIO, the base of `out`, `set`, and `in`.
pub(crate) const SWDIO: Pin = Pin::new::<17>();
/// NRST, the sixth `out` pin.
pub(crate) const NRST: Pin = Pin::new::<22>();
/// The pins `out` writes: SWDIO to NRST.
const OUT_PINS: u32 = (NRST.get() - SWDIO.get() + 1) as u32;

/// The SWD packet program, placed at slot 0: `out pc` targets are absolute.
pub(crate) fn program() -> Program<{ SLOTS as usize }> {
    pio_asm!(
        ".side_set 1 opt",
        "levels:",
        "    out pindirs, 27",
        ".wrap_target",
        "answer:",
        "    in pins, 32",
        "entry:",
        "    out pc, 5 side 0",
        "transfer:",
        "    set pindirs, 1",
        "    set x, 7",
        "request:",
        "    out pins, 1 side 0 [1]",
        "    jmp x-- request side 1 [1]",
        "    set pindirs, 0 side 0 [1]",
        "    set x, 2 side 1 [1]",
        "    nop side 0 [1]",
        "ack:",
        "    in pins, 1 side 1 [1]",
        "    jmp x-- ack side 0 [1]",
        "    mov x, ::isr",
        "    jmp x!=y fail",
        "    out pc, 5",
        "write_turn:",
        "    nop side 1 [1]",
        "    set pindirs, 1 side 0",
        "data:",
        "    out x, 13",
        "bit:",
        "    out pins, 1 side 0 [1]",
        "    in pins, 1 side 1",
        "    jmp x-- bit",
        "    push side 0",
        "    set pins, 0",
        "    jmp entry side 1 [1]",
        "idle:",
        "    set pindirs, 1",
        "    out x, 27",
        "iloop:",
        "    set pins, 0 side 0 [1]",
        "    jmp x-- iloop side 1 [1]",
        ".wrap",
        "drain:",
        "    mov isr, ~null",
        "fail:",
        "    out null, 32",
        "    push",
        "    jmp drain",
    )
    .program
}

/// `SMx_EXECCTRL` (Table 1052): `SIDE_EN`, so the side-set is optional; `SIDE_PINDIR` 0, so it sets SWCLK's level;
/// `OUT_STICKY` and `INLINE_OUT_EN` 0; and the wrap.
pub(crate) const EXECCTRL: u32 = fields::SIDE_EN
    | (WRAP_TOP as u32) << fields::WRAP_TOP
    | (ANSWER as u32) << fields::WRAP_BOTTOM;

/// `SMx_SHIFTCTRL` (Table 1053): both shift registers shift right, with automatic pull and push at 32 bits
/// (`PULL_THRESH` and `PUSH_THRESH` 0); `FJOIN` 0 and `IN_COUNT` 0, so no pin is masked.
pub(crate) const SHIFTCTRL: u32 =
    fields::OUT_SHIFTDIR_RIGHT | fields::IN_SHIFTDIR_RIGHT | fields::AUTOPULL | fields::AUTOPUSH;

/// `SMx_PINCTRL` (Table 1056) of the program: two side-set bits with the enable, from SWCLK; one `set` pin and six
/// `out` pins from SWDIO, and `in` from SWDIO.
pub(crate) const PINCTRL: u32 = pinctrl(SWDIO);

/// `SMx_PINCTRL` of the setup: the program's with `SET_BASE` on SWCLK, so a forced `set` drives SWCLK.
pub(crate) const PINCTRL_SETUP: u32 = pinctrl(SWCLK);

/// `SMx_PINCTRL` with `set_base` as the base of `set`.
const fn pinctrl(set_base: Pin) -> u32 {
    2 << fields::SIDESET_COUNT
        | 1 << fields::SET_COUNT
        | OUT_PINS << fields::OUT_COUNT
        | (SWDIO.get() as u32) << fields::IN_BASE
        | (SWCLK.get() as u32) << fields::SIDESET_BASE
        | (set_base.get() as u32) << fields::SET_BASE
        | (SWDIO.get() as u32) << fields::OUT_BASE
}

/// The side-set enable bit of an instruction, `SIDE_EN` set (§11.4, "Delay/side-set").
const SIDE: u16 = 1 << 12;
/// The side-set value 1 of an instruction, SWCLK high.
const SIDE_HIGH: u16 = 1 << 11;

/// `mov` with no delay and no side-set.
const fn mov(destination: MovDestination, op: MovOperation, source: MovSource) -> u16 {
    InstructionOperands::MOV {
        destination,
        op,
        source,
    }
    .encode()
}

/// `nop`, which is `mov y, y`.
const NOP: u16 = mov(MovDestination::Y, MovOperation::None, MovSource::Y);
/// `nop side 1`: SWCLK rises.
pub(crate) const NOP_HIGH: u16 = NOP | SIDE | SIDE_HIGH;
/// `nop side 0`: SWCLK falls.
pub(crate) const NOP_LOW: u16 = NOP | SIDE;
/// `mov pins, null`: the `out` pins low.
pub(crate) const MOV_PINS_NULL: u16 =
    mov(MovDestination::PINS, MovOperation::None, MovSource::NULL);
/// `mov pindirs, null`: the `out` pins input.
pub(crate) const MOV_PINDIRS_NULL: u16 =
    mov(MovDestination::PINDIRS, MovOperation::None, MovSource::NULL);
/// `mov isr, null`: the ISR empty.
pub(crate) const MOV_ISR_NULL: u16 = mov(MovDestination::ISR, MovOperation::None, MovSource::NULL);
/// `set pins, 0`: the `set` pin low.
pub(crate) const SET_PINS_LOW: u16 = set(SetDestination::PINS, 0);
/// `set pindirs, 1`: the `set` pin driven.
pub(crate) const SET_PINDIRS_OUT: u16 = set(SetDestination::PINDIRS, 1);
/// `jmp entry`.
pub(crate) const JMP_ENTRY: u16 = jmp(ENTRY);
/// `set y, 4`: the OK acknowledgment, bit-reversed.
pub(crate) const SET_Y_OK: u16 = set(SetDestination::Y, 4);

/// `set pins, bit side 0`: SWDIO at `bit` while SWCLK falls.
const fn set_low(bit: bool) -> u16 {
    set(SetDestination::PINS, bit as u8) | SIDE
}

/// A register of the state machine or its block that the driver writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reg {
    /// The block's `CTRL`.
    Ctrl,
    /// `SMx_CLKDIV`.
    ClkDiv,
    /// `SMx_EXECCTRL`.
    ExecCtrl,
    /// `SMx_SHIFTCTRL`.
    ShiftCtrl,
    /// `SMx_PINCTRL`.
    PinCtrl,
}

/// How fast a group of forced instructions runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pacing {
    /// As fast as the bus goes.
    Now,
    /// One instruction per half SWD bit, two PIO cycles, paced by a DMA timer.
    HalfBit,
}

/// One write of the driver to the state machine: values to a register in order, or a group of forced instructions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Write {
    /// The values, in order.
    Reg(Reg, Vec<u32>),
    /// The instructions, in order.
    Forced(Vec<u16>, Pacing),
}

/// `CTRL` (Table 1038) with every state machine of the block disabled.
pub(crate) const CTRL_STOP: u32 = 0;

/// `CTRL` with only the state machine `sm` enabled.
pub(crate) const fn ctrl_run(sm: u8) -> u32 {
    1 << (fields::SM_ENABLE + sm as u32)
}

/// `CTRL` with every state machine of the block disabled and `sm` restarted: its shift counters, ISR, delay, and
/// stall cleared.
pub(crate) const fn ctrl_restart(sm: u8) -> u32 {
    1 << (fields::SM_RESTART + sm as u32)
}

/// The setup of state machine `sm` for the program, steps 1 to 4, with the state machine disabled and whatever the
/// last bridge session left in its registers, pin latches, shift registers, and FIFOs. The driver enables it after.
///
/// 1. The registers first, so no forced instruction runs under a stale `EXECCTRL`: with `SIDE_EN` 0 and
///    `SIDE_PINDIR` 1, every instruction would set SWCLK's direction (§11.5.6).
/// 2. GPIO 17 to 22 low and input.
/// 3. SWCLK low and driven, through `set` under a `PINCTRL` with `SET_BASE` on SWCLK.
/// 4. Both FIFOs flushed by a change of `FJOIN_RX`, the shift counters cleared by `SM_RESTART`, the program counter
///    at the entry, and `Y` the OK acknowledgment.
pub(crate) fn setup(divider: Divider, sm: u8) -> Vec<Write> {
    vec![
        Write::Reg(Reg::ClkDiv, vec![divider.clkdiv()]),
        Write::Reg(Reg::ExecCtrl, vec![EXECCTRL]),
        Write::Reg(Reg::ShiftCtrl, vec![SHIFTCTRL]),
        Write::Reg(Reg::PinCtrl, vec![PINCTRL]),
        Write::Forced(vec![MOV_PINS_NULL, MOV_PINDIRS_NULL], Pacing::Now),
        Write::Reg(Reg::PinCtrl, vec![PINCTRL_SETUP]),
        Write::Forced(vec![SET_PINS_LOW, SET_PINDIRS_OUT], Pacing::Now),
        Write::Reg(Reg::PinCtrl, vec![PINCTRL]),
        flush(),
        ctrl(ctrl_restart(sm)),
        Write::Forced(restart().to_vec(), Pacing::Now),
    ]
}

/// The write of `value` to `CTRL`.
pub(crate) fn ctrl(value: u32) -> Write {
    Write::Reg(Reg::Ctrl, vec![value])
}

/// The flush of both FIFOs: `FJOIN_RX` set and cleared again (Table 1053).
pub(crate) fn flush() -> Write {
    Write::Reg(Reg::ShiftCtrl, vec![SHIFTCTRL | FJOIN_RX, SHIFTCTRL])
}

/// The forced instructions after a restart: the program counter at the entry and `Y` the OK acknowledgment.
pub(crate) const fn restart() -> [u16; 2] {
    [JMP_ENTRY, SET_Y_OK]
}

/// The forced instructions of the resume after a drain, at half-bit pace with the state machine disabled: one SWCLK
/// cycle with SWDIO released, the turnaround after a WAIT or a FAULT; the ISR empty, since the drain leaves it all
/// ones; and the program counter at the entry.
pub(crate) const fn resume() -> [u16; 4] {
    [NOP_HIGH, NOP_LOW, MOV_ISR_NULL, JMP_ENTRY]
}

/// The length of an SWJ sequence in bits: 1 to 64, the bits of a `u64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SequenceLen(u8);

impl TryFrom<u8> for SequenceLen {
    type Error = OutOfRange;

    /// The length of `bits` bits.
    ///
    /// # Errors
    ///
    /// [`OutOfRange`] for 0 and above 64.
    fn try_from(bits: u8) -> Result<Self, OutOfRange> {
        (1..=64)
            .contains(&bits)
            .then_some(Self(bits))
            .ok_or(OutOfRange)
    }
}

/// The forced instructions of the SWJ sequence of the `len` lowest bits of `bits`, least significant first, at
/// half-bit pace with the state machine disabled: SWDIO driven, then per bit SWDIO at the bit while SWCLK falls and
/// SWCLK rising, then the jump to the entry.
pub(crate) fn sequence(len: SequenceLen, bits: u64) -> Vec<u16> {
    let each = (0..len.0).flat_map(|i| [set_low(bits >> i & 1 == 1), NOP_HIGH]);
    [SET_PINDIRS_OUT]
        .into_iter()
        .chain(each)
        .chain([JMP_ENTRY])
        .collect()
}

/// PIO cycles per SWD bit.
const CYCLES_PER_BIT: u32 = 4;
/// `clk_sys` in kHz, the 144 MHz of the capture board.
const SYS_KHZ: u32 = 144_000;
/// The SWD clock in kHz at divider 1: 36 MHz.
const FASTEST_KHZ: u32 = SYS_KHZ / CYCLES_PER_BIT;
/// The divider of the slowest SWD clock, 2 kHz: a half bit is `2 × divider` system clocks, the `y` of a pacing timer,
/// a `u16`.
const MAX_DIVIDER: u16 = 18_000;
/// The PIO cycles of a write packet, the longest transfer (the interpreter's tests count every packet's cycles).
pub(crate) const WRITE_CYCLES: u32 = 196;
/// The PIO cycles of a read packet.
pub(crate) const READ_CYCLES: u32 = 193;
/// The PIO cycles of a pins packet.
pub(crate) const PINS_CYCLES: u32 = 3;
/// The PIO cycles the first packet of a batch adds: its entry's `out` waits one cycle for the empty OSR's refill.
pub(crate) const REFILL_CYCLES: u32 = 1;
/// The longest run of one batch in ms, half of a batch's `Wait`.
pub(crate) const BATCH_MS: u32 = 250;
/// The longest run of one batch, in system clocks.
const BATCH_CLOCKS: u32 = SYS_KHZ * BATCH_MS;

/// The integer divider of the state machine's clock for an SWD clock; a fractional one makes some bits shorter than
/// the rest (§11.5.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Divider(u16);

impl Divider {
    /// The divider of the slowest SWD clock, 2 kHz, whose frames at half-bit pace encode the longest.
    pub(crate) const SLOWEST: Self = Self(MAX_DIVIDER);

    /// The divider of the fastest SWD clock at most `khz`: 1 to 18000. `None` below 2 kHz.
    pub(crate) fn new(khz: u32) -> Option<Self> {
        u16::try_from(FASTEST_KHZ.div_ceil(khz.max(1)))
            .ok()
            .filter(|&divider| divider <= MAX_DIVIDER)
            .map(Self)
    }

    /// The SWD clock it gives, in kHz, rounded down.
    pub(crate) fn khz(self) -> u32 {
        FASTEST_KHZ / u32::from(self.0)
    }

    /// `SMx_CLKDIV`.
    pub(crate) fn clkdiv(self) -> u32 {
        clkdiv(self.0)
    }

    /// The `y` of the pacing timer whose `x` is 1: one transfer per half SWD bit.
    pub(crate) fn half_bit(self) -> u16 {
        self.0 * 2
    }

    /// The PIO cycles that run within a batch's time.
    pub(crate) const fn batch_cycles(self) -> u32 {
        BATCH_CLOCKS / self.0 as u32
    }
}

#[cfg(test)]
mod tests;
