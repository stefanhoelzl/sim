//! The protocol of the ISA vectors' runner (specs/architecture/isa-vectors.md, "A run on the board").
//!
//! The runner lives in the STM32U575's SRAM2, the batch and its outcomes in SRAM3. The host writes a header and one
//! [`Record`] per input; the runner runs each, collects it, compares the data and stack windows with their baseline
//! ([`compare`]), and appends one outcome record per run ([`Out`], read back by [`decode`]). Between the two, the
//! runner talks to the debugger through DCRDR ([`msg`]).
//!
//! ```text
//!  host ──► header, records (SRAM3) ──► runner: fill (Filler), run, collect, compare ──► outcome records (SRAM3)
//!  runner ──► DCRDR: case i at its BKPT | batch done (n words) | ready | error ──► host
//! ```
#![no_std]
#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

use sim_vectors_format::{Memory, Pattern, layout};

mod fp;
pub use fp::{FP, FP_MAX_INPUTS, FP_WORDS, fp_at, fp_end, fp_of, fp_words, write_fp};

/// Where things lie: the runner in SRAM2 (its gate first), the batch in SRAM3 [RM0456 r7 §2.3.2 Figure 4 p.142].
pub mod map {
    /// The gate: the NMI's and the faults' stubs, the trampoline, the launch record; open to the case.
    pub const GATE: u32 = 0x2003_0000;
    /// The runner's area after the gate: its vector table first, its code, data, and stack; closed to the case.
    pub const AREA: u32 = 0x2003_0400;
    /// The end of SRAM2.
    pub const AREA_END: u32 = 0x2004_0000;
    /// The batch: the header, then the records; closed to the case.
    pub const BATCH: u32 = 0x2004_0000;
    /// The first record.
    pub const INPUTS: u32 = BATCH + 0x100;
    /// The outcome records.
    pub const OUT: u32 = 0x2008_0000;
    /// Their end.
    pub const OUT_END: u32 = 0x200A_0000;
    /// The baseline of the data and stack windows, a copy of what they hold before a run.
    pub const SHADOW: u32 = 0x200A_4000;
    /// The FP part of each record of a batch that has them ([`super::FP`]), behind the baseline.
    pub const FP: u32 = 0x200A_9000;
    /// The runner's cycle counters.
    pub const STATS: u32 = 0x200B_F000;
    /// The end of the batch's part of SRAM3.
    pub const BATCH_END: u32 = 0x200C_0000;
    /// The most records a batch holds.
    pub const MAX_INPUTS: u32 = (OUT - INPUTS) / super::RECORD_BYTES;
}

/// The words of the batch's header.
pub mod header {
    /// The command: [`START`], [`RUNNING`], or [`DONE`].
    pub const CMD: u32 = 0;
    /// The records.
    pub const N: u32 = 1;
    /// The core clock: [`super::Clock`].
    pub const CLOCK: u32 = 2;
    /// The mode and its options: [`super::Mode`] in bits 7:0, [`super::NO_CLOSE`], [`super::BKPT_IN_HARDFAULT`],
    /// and [`super::FP`].
    pub const MODE: u32 = 3;
    /// The outcome words, when done.
    pub const OUT_WORDS: u32 = 4;
    /// The record being run.
    pub const PROGRESS: u32 = 5;
    /// The host's: run the batch.
    pub const START: u32 = 0x5354_4152;
    /// The runner's: under way.
    pub const RUNNING: u32 = 0x5255_4E21;
    /// The runner's: every record ran.
    pub const DONE: u32 = 0x444F_4E45;
}

/// The messages in DCRDR, which the debugger reads with DHCSR in one transaction: `kind << 20 | argument`.
pub mod msg {
    /// A case halted at its BKPT; the argument is its record.
    pub const CASE: u32 = 0x5A1;
    /// A batch is done; the argument is its outcome words.
    pub const DONE: u32 = 0x5A2;
    /// The runner is ready for a batch.
    pub const READY: u32 = 0x5A3;
    /// The runner failed; the argument says where.
    pub const ERROR: u32 = 0x5AF;

    /// The message of `kind` with `arg` (20 bits).
    #[must_use]
    pub const fn make(kind: u32, arg: u32) -> u32 {
        kind << 20 | arg & 0xF_FFFF
    }

    /// The kind of `m`.
    #[must_use]
    pub const fn kind(m: u32) -> u32 {
        m >> 20
    }

    /// The argument of `m`.
    #[must_use]
    pub const fn arg(m: u32) -> u32 {
        m & 0xF_FFFF
    }
}

/// How the runs of a batch are stepped: the format crate's, whose `route` gives an input's.
pub use sim_vectors_format::Mode;

/// An option of the mode word: the runner leaves its area and the batch open to the case.
pub const NO_CLOSE: u32 = 1 << 8;
/// An option of the mode word, the self-test's: the `HardFault` handler executes a BKPT, which locks the core up.
pub const BKPT_IN_HARDFAULT: u32 = 1 << 9;

/// The core clock the runner sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    /// The reset clock, MSIS 4 MHz.
    Reset = 0,
    /// 160 MHz: PLL1 from MSIS, voltage range 1 with the booster, `FLASH_ACR.LATENCY` 4.
    Mhz160 = 2,
}

/// The words of a record.
pub const RECORD_WORDS: usize = 32;
/// Its bytes.
pub const RECORD_BYTES: u32 = 128;

/// One run of an input as the runner reads it: the registers, the special registers with the run's masks, the
/// instruction, the pattern, and the monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    /// R0 to R15; R13 the stack pointer CONTROL.SPSEL selects, R15 the instruction's address.
    pub regs: [u32; 16],
    /// The xPSR, ITSTATE included.
    pub xpsr: u32,
    /// The main stack pointer.
    pub msp: u32,
    /// The process stack pointer.
    pub psp: u32,
    /// PRIMASK of the run.
    pub primask: u32,
    /// FAULTMASK of the run.
    pub faultmask: u32,
    /// BASEPRI.
    pub basepri: u32,
    /// CONTROL.nPRIV and CONTROL.SPSEL.
    pub control: u32,
    /// The instruction's bytes, little-endian: a halfword or two.
    pub insn: u32,
    /// Its size, 2 or 4.
    pub size: u32,
    /// What the regions hold.
    pub pattern: Pattern,
    /// The monitor: its address and size, where open.
    pub exclusive: Option<(u32, u32)>,
}

impl Record {
    /// Its words.
    #[must_use]
    pub fn to_words(&self) -> [u32; RECORD_WORDS] {
        let mut w = [0; RECORD_WORDS];
        w[..16].copy_from_slice(&self.regs);
        w[16..23].copy_from_slice(&[
            self.xpsr,
            self.msp,
            self.psp,
            self.primask,
            self.faultmask,
            self.basepri,
            self.control,
        ]);
        w[23] = self.insn;
        w[24] = self.size;
        let (kind, value) = match self.pattern.memory {
            Memory::Word(v) => (0, v),
            Memory::Function(k) => (1, u32::try_from(k).unwrap_or(u32::MAX)),
            Memory::Targets(bits) => (2, bits),
            Memory::Store => (3, 0),
        };
        w[25] = kind | u32::from(self.pattern.sp) << 8;
        w[26] = value;
        if let Some((addr, size)) = self.exclusive {
            w[27] = addr;
            w[28] = size;
        }
        w
    }

    /// The record of `w`, if its pattern and its sizes are some.
    #[must_use]
    pub fn from_words(w: &[u32; RECORD_WORDS]) -> Option<Self> {
        let mut regs = [0; 16];
        regs.copy_from_slice(&w[..16]);
        let memory = match (w[25] & 0xFF, w[26]) {
            (0, v) => Memory::Word(v),
            (1, k @ 0..=3) => Memory::Function(k as usize),
            (2, bits @ 0..=3) => Memory::Targets(bits),
            (3, _) => Memory::Store,
            _ => return None,
        };
        let exclusive = match w[28] {
            0 => None,
            size @ (1 | 2 | 4) => Some((w[27], size)),
            _ => return None,
        };
        matches!(w[24], 2 | 4).then_some(Self {
            regs,
            xpsr: w[16],
            msp: w[17],
            psp: w[18],
            primask: w[19],
            faultmask: w[20],
            basepri: w[21],
            control: w[22],
            insn: w[23],
            size: w[24],
            pattern: Pattern {
                memory,
                sp: w[25] >> 8 & 1 == 1,
            },
            exclusive,
        })
    }

    /// The xPSR, MSP, PSP, and CONTROL with the masks and BASEPRI in one word, as the outcome records hold them:
    /// CONTROL in bits 7:0, PRIMASK 15:8, FAULTMASK 23:16, BASEPRI 31:24.
    #[must_use]
    pub const fn extra(&self) -> u32 {
        self.control | self.primask << 8 | self.faultmask << 16 | self.basepri << 24
    }

    /// Whether the instruction is a BKPT (`1011 1110 imm8`).
    #[must_use]
    pub const fn is_bkpt(&self) -> bool {
        self.size == 2 && self.insn & 0xFF00 == 0xBE00
    }
}

/// The words of a pattern from a word-aligned address on, without the modulo of every byte: the functions' bytes repeat
/// every 1000 bytes (125 of the low part, 8 of the sign), the store's every 16.
#[derive(Clone, Debug)]
pub struct Filler {
    pattern: Pattern,
    /// The period's words of a function or the store, from address 0.
    table: [u32; 250],
}

impl Filler {
    /// The filler of `pattern`.
    #[must_use]
    pub fn new(pattern: Pattern) -> Self {
        let mut table = [0; 250];
        if matches!(pattern.memory, Memory::Function(_) | Memory::Store) {
            for (n, w) in (0u32..).zip(table.iter_mut()) {
                *w = pattern.word(4 * n);
            }
        }
        Self { pattern, table }
    }

    /// Its pattern.
    #[must_use]
    pub const fn pattern(&self) -> Pattern {
        self.pattern
    }

    /// Writes the words of the addresses `lo`, `lo + 4`, ... to `out`; `lo` a multiple of 4.
    pub fn fill(&self, lo: u32, out: &mut [u32]) {
        // The period of the table's words: a function's 250, the store's 4.
        let period = match self.pattern.memory {
            Memory::Function(_) => 250,
            Memory::Store => 4,
            Memory::Word(_) | Memory::Targets(_) => 0,
        };
        if period > 0 {
            let start = (lo / 4) as usize % period;
            let table = &self.table[..period];
            let words = table[start..].iter().chain(table.iter().cycle());
            for (w, t) in out.iter_mut().zip(words) {
                *w = *t;
            }
            return;
        }
        for (a, w) in (lo..).step_by(4).zip(out) {
            *w = self.pattern.word(a);
        }
    }
}

/// What the case may have changed: the data and stack windows, one span.
pub const COMPARED: (u32, u32) = (layout::DATA, layout::STACK_TOP);

/// The words of the compared span.
pub const COMPARED_WORDS: usize = ((COMPARED.1 - COMPARED.0) / 4) as usize;

/// Outcome records are full: the batch gives up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

/// The outcome records being written: the runner's words in SRAM3.
#[derive(Debug)]
pub struct Out<'a> {
    words: &'a mut [u32],
    at: usize,
}

impl<'a> Out<'a> {
    /// Writes into `words` from `at` on.
    #[must_use]
    pub const fn new(words: &'a mut [u32], at: usize) -> Self {
        Self { words, at }
    }

    /// The words written so far, from the start.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.at
    }

    /// Whether none is written.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.at == 0
    }

    /// Appends `w`.
    ///
    /// # Errors
    /// [`Full`] past the end.
    pub fn push(&mut self, w: u32) -> Result<(), Full> {
        *self.words.get_mut(self.at).ok_or(Full)? = w;
        self.at += 1;
        Ok(())
    }

    /// Writes `w` at `at`, written before.
    fn set(&mut self, at: usize, w: u32) {
        if let Some(slot) = self.words.get_mut(at) {
            *slot = w;
        }
    }
}

/// Compares the windows' words with their baseline, restores each that differs, and appends the changed bytes.
///
/// `cur` holds the words from `lo` on, `base` their baseline; each changed byte outside `excl` goes to `out` as
/// `(address - 0x2000_0000) << 8 | byte`. `equal` gives how many words from the start of two slices of a multiple of 4
/// words are equal, rounded down to 4 (the runner's is an LDM loop). Returns the bytes appended.
///
/// # Errors
/// [`Full`] where `out` has no room.
pub fn compare(
    (cur, base): (&mut [u32], &[u32]),
    lo: u32,
    excl: &[(u32, u32)],
    equal: &dyn Fn(&[u32], &[u32]) -> usize,
    out: &mut Out<'_>,
) -> Result<u32, Full> {
    let words = cur.len().min(base.len());
    let mut appended = 0;
    let mut at = 0;
    while at < words {
        let fours = (words - at) & !3;
        if fours > 0 {
            at += equal(&cur[at..at + fours], &base[at..at + fours]);
        }
        let end = (at + 4).min(words);
        for w in at..end {
            let address = lo + 4 * u32::try_from(w).unwrap_or(0);
            appended += changed_bytes((cur[w], base[w]), address, excl, out)?;
            cur[w] = base[w];
        }
        at = end;
    }
    Ok(appended)
}

/// Appends the bytes of the word `now` at `address` that differ from `was`, outside `excl`; how many.
fn changed_bytes(
    (now, was): (u32, u32),
    address: u32,
    excl: &[(u32, u32)],
    out: &mut Out<'_>,
) -> Result<u32, Full> {
    let mut appended = 0;
    for byte in 0..4u32 {
        let x = address + byte;
        let (c, e) = (now >> (8 * byte) & 0xFF, was >> (8 * byte) & 0xFF);
        if c != e && !excl.iter().any(|&(start, end)| x >= start && x < end) {
            out.push((x - 0x2000_0000) << 8 | c)?;
            appended += 1;
        }
    }
    Ok(appended)
}

/// The plain `equal` of [`compare`]: the words before the first group of four that differs.
#[must_use]
pub fn equal_words(a: &[u32], b: &[u32]) -> usize {
    a.chunks(4)
        .zip(b.chunks(4))
        .take_while(|(x, y)| x == y)
        .count()
        * 4
}

/// What a run gave, as its record's status says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// It completed.
    Final = 0,
    /// It raised an exception, which the runner's handler took.
    Exception = 1,
    /// It locked up: the pc `0xEFFF_FFFE` after the step, or a BKPT inside the `HardFault` handler.
    Lockup = 2,
    /// A BKPT the debugger stepped: the pc didn't move.
    Bkpt = 3,
    /// The collect's own exception couldn't stack: the host runs it again on the debugger's careful path.
    Redo = 4,
    /// The FP registers that the run of the record before this one left ([`write_fp`]).
    Fp = 5,
}

/// A flag of a record: the runner found its MPU or SCB setup changed, and wrote it again.
pub const SETUP_CHANGED: u32 = 1;
/// A flag of a record: SP left the windows, and the debugger moved the collect's frame (the careful path).
pub const WILD_SP: u32 = 4;

/// The header word of a record of the run `index` (16 bits).
#[must_use]
pub const fn record_header(status: Status, flags: u32, index: u32) -> u32 {
    0xA5 << 24 | (status as u32) << 20 | (flags & 0xF) << 16 | index & 0xFFFF
}

/// The registers' order in a completed run's mask: R0 to R15, the xPSR, MSP, PSP, and the CONTROL word
/// ([`Record::extra`]).
pub const VALUES: usize = 20;

/// The values of a completed run, as [`write_final`] takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Values(pub [u32; VALUES]);

impl Values {
    /// The values of a record before its run.
    #[must_use]
    pub fn of(r: &Record) -> Self {
        let mut v = [0; VALUES];
        v[..16].copy_from_slice(&r.regs);
        v[16] = r.xpsr;
        v[17] = r.msp;
        v[18] = r.psp;
        v[19] = r.extra();
        Self(v)
    }
}

/// The start of a completed run's record.
///
/// The header, the frame's address, the mask of the values that differ from
/// `before`, and those values; [`end_final`] adds the count of the changed bytes, which [`compare`] appends after it.
///
/// # Errors
/// [`Full`] where `out` has no room.
pub fn write_final(
    out: &mut Out<'_>,
    (index, flags): (u32, u32),
    frame: u32,
    before: &Values,
    after: &Values,
) -> Result<usize, Full> {
    out.push(record_header(Status::Final, flags, index))?;
    out.push(frame)?;
    let mask = (0..VALUES)
        .filter(|&n| before.0[n] != after.0[n])
        .fold(0u32, |m, n| m | 1 << n);
    out.push(mask)?;
    for n in (0..VALUES).filter(|n| mask >> n & 1 == 1) {
        out.push(after.0[n])?;
    }
    let count_at = out.len();
    out.push(0)?;
    Ok(count_at)
}

/// Ends a completed run's record: the count of its changed bytes at `count_at`.
pub fn end_final(out: &mut Out<'_>, count_at: usize, bytes: u32) {
    out.set(count_at, bytes);
}

/// What the runner's handler read of an exception.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fault {
    /// The exception number.
    pub ipsr: u32,
    /// CFSR.
    pub cfsr: u32,
    /// HFSR.
    pub hfsr: u32,
    /// MMFAR.
    pub mmfar: u32,
    /// BFAR.
    pub bfar: u32,
    /// DFSR.
    pub dfsr: u32,
    /// The stacked pc.
    pub pc: u32,
}

impl Fault {
    /// Its words.
    #[must_use]
    pub const fn words(&self) -> [u32; 7] {
        [
            self.ipsr, self.cfsr, self.hfsr, self.mmfar, self.bfar, self.dfsr, self.pc,
        ]
    }
}

/// Appends a record of `status` without a body (a BKPT stepped, a redo) or with the fault `f` (an exception, a lockup).
///
/// # Errors
/// [`Full`] where `out` has no room.
pub fn write_other(
    out: &mut Out<'_>,
    (index, flags): (u32, u32),
    status: Status,
    f: Option<&Fault>,
) -> Result<(), Full> {
    out.push(record_header(status, flags, index))?;
    if let Some(f) = f {
        for w in f.words() {
            out.push(w)?;
        }
    }
    Ok(())
}

/// One record read back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run<'a> {
    /// The record's index in the batch.
    pub index: u32,
    /// Its flags.
    pub flags: u32,
    /// What it gave.
    pub body: Body<'a>,
}

/// What a run gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body<'a> {
    /// It completed: the collect's frame address (0 where SP left the windows), the mask, the values it names, and the
    /// changed bytes.
    Final {
        /// The frame's address.
        frame: u32,
        /// Which values differ.
        mask: u32,
        /// Those values, in order.
        values: &'a [u32],
        /// The changed bytes, `(address - 0x2000_0000) << 8 | byte`.
        bytes: &'a [u32],
    },
    /// An exception.
    Exception(Fault),
    /// A lockup.
    Lockup(Fault),
    /// A stepped BKPT.
    Bkpt,
    /// Run again on the careful path.
    Redo,
    /// The FP registers that the run of the record before this one left: which of S0 to S31, FPSCR, and FPCA differ, a bit
    /// each, and their values, in order ([`fp_end`]).
    Fp {
        /// Which differ.
        mask: [u32; 2],
        /// Their values.
        values: &'a [u32],
    },
}

/// Why outcome words aren't records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// A header that isn't one, at this word.
    Header(usize),
    /// The words end inside a record that starts here.
    Short(usize),
}

/// The records of `words`, in order.
///
/// # Errors
/// [`DecodeError`] at the first word that isn't a record's.
pub fn decode(words: &[u32]) -> impl Iterator<Item = Result<Run<'_>, DecodeError>> {
    let mut at = 0;
    let mut failed = false;
    core::iter::from_fn(move || {
        if failed || at >= words.len() {
            return None;
        }
        let r = decode_one(words, &mut at);
        failed = r.is_err();
        Some(r)
    })
}

/// The record at `*at`; `*at` moves past it.
fn decode_one<'a>(words: &'a [u32], at: &mut usize) -> Result<Run<'a>, DecodeError> {
    let start = *at;
    let short = DecodeError::Short(start);
    let h = words[start];
    if h >> 24 != 0xA5 {
        return Err(DecodeError::Header(start));
    }
    let (status, flags, index) = (h >> 20 & 0xF, h >> 16 & 0xF, h & 0xFFFF);
    let take = |at: &mut usize, n: usize| -> Result<&'a [u32], DecodeError> {
        let s = words.get(*at..*at + n).ok_or(short)?;
        *at += n;
        Ok(s)
    };
    *at += 1;
    let fault = |at: &mut usize| -> Result<Fault, DecodeError> {
        let w = take(at, 7)?;
        Ok(Fault {
            ipsr: w[0],
            cfsr: w[1],
            hfsr: w[2],
            mmfar: w[3],
            bfar: w[4],
            dfsr: w[5],
            pc: w[6],
        })
    };
    let body = match status {
        0 => {
            let fm = take(at, 2)?;
            let (frame, mask) = (fm[0], fm[1]);
            let values = take(at, mask.count_ones() as usize)?;
            let n = take(at, 1)?[0] as usize;
            Body::Final {
                frame,
                mask,
                values,
                bytes: take(at, n)?,
            }
        }
        1 => Body::Exception(fault(at)?),
        2 => Body::Lockup(fault(at)?),
        3 => Body::Bkpt,
        4 => Body::Redo,
        5 => {
            let m = take(at, 2)?;
            let mask = [m[0], m[1] & 0b11];
            let n = mask.iter().map(|m| m.count_ones() as usize).sum();
            Body::Fp {
                mask,
                values: take(at, n)?,
            }
        }
        _ => return Err(DecodeError::Header(start)),
    };
    Ok(Run { index, flags, body })
}

// The FP parts and the FP registers' records.
#[cfg(test)]
mod fp_tests;
#[cfg(test)]
mod tests;
