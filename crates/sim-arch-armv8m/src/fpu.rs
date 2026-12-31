//! The FPU of a core, and its state (specs/planned/floating-point/fp-state.md): the FPUs a chip can pick ([`Fpu`]),
//! what each does ([`Unit`]), the registers S0 to S31, FPSCR, and those of the System Control Space ([`FpState`]), and
//! the FP check ([`execute_fp_check`]), whose result the state's word `ready` holds until something it depends on
//! changes. And the record of an interrupted FP context in FPCCR and FPCAR (fp-context.md), which an entry makes
//! ([`reserve_fp_frame`]) and by which the check starts the lazy save.
//!
//! ```text
//!  a word of CP10 or CP11 ──► the FPU's decode ──► NoFpu: the core's tables, NOCP
//!                                                  Fpv5Single: its own tables; the check, then the instruction
//!  a load or a store in the System Control Space ──► the core's registers ──► else the FPU's
//! ```

use core::mem::offset_of;

use dynasmrt::DynamicLabel;
use sim::desc::Decoded;

use crate::descriptions::fp;
use crate::exceptions::{Frame, could_take};
use crate::scs::privileged;
use crate::state::{BUS_FAULT, Exception, HARD_FAULT, MEM_MANAGE, SAVING, USAGE_FAULT};
use crate::translate::{self, Emitter, FpEntry, Instance};
use crate::{Armv8mState, CostClass};

/// CONTROL's SPSEL and FPCA, an FP context is active [DDI0553 rB.z §D1.2.29 p.1517].
const SPSEL: u32 = 1 << 1;
pub(crate) const FPCA: u32 = 1 << 2;

/// The FPU's registers [DDI0553 rB.z §D1.2.14 p.1483, §D1.2.100 p.1633, §D1.2.99 p.1632, §D1.2.102, §D1.2.178 to
/// §D1.2.180].
const CPACR: u32 = 0xE000_ED88;
const FPCCR: u32 = 0xE000_EF34;
const FPCAR: u32 = 0xE000_EF38;
const FPDSCR: u32 = 0xE000_EF3C;
const MVFR0: u32 = 0xE000_EF40;
const MVFR1: u32 = 0xE000_EF44;
const MVFR2: u32 = 0xE000_EF48;

/// The lowest bit of CPACR.CP10, bits 21:20.
const CP10: u32 = 20;
/// FPCCR.ASPEN, which makes the check create a context; LSPEN, which makes an entry reserve the FP words of its frame,
/// not store them; and its reset value, both. CLRONRET, which makes a return clear the handler's context.
const ASPEN: u32 = 1 << 31;
pub(crate) const LSPEN: u32 = 1 << 30;
pub(crate) const CLRONRET: u32 = 1 << 28;
const FPCCR_RESET: u32 = 0xC000_0000;
/// FPCCR's record of the context whose words an entry reserved, which the lazy save reads [DDI0553 rB.z §D1.2.100
/// p.1633-1638]: LSPACT, the save is to be made; USER and THREAD, the context's privilege and mode; whether it could
/// have taken a fault, by HFRDY, MMRDY, BFRDY, MONRDY, and UFRDY; and SPLIMVIOL, its frame below the stack limit.
pub(crate) const LSPACT: u32 = 1;
const USER: u32 = 1 << 1;
const THREAD: u32 = 1 << 3;
const HFRDY: u32 = 1 << 4;
const MMRDY: u32 = 1 << 5;
const BFRDY: u32 = 1 << 6;
const MONRDY: u32 = 1 << 8;
const SPLIMVIOL: u32 = 1 << 9;
const UFRDY: u32 = 1 << 10;
const RECORD: u32 = LSPACT | USER | THREAD | HFRDY | MMRDY | BFRDY | MONRDY | SPLIMVIOL | UFRDY;
/// The bits a store writes: FPCCR's but LSPENS, CLRONRETS, TS, SFRDY, and S, which are RAZ/WI from Non-secure state
/// [DDI0553 rB.z §D1.2.100 p.1633-1638]; FPCAR's address, bits 31:3 [§D1.2.99 p.1632]; and FPDSCR's AHP, DN, FZ, and
/// `RMode` [§D1.2.102].
const FPCCR_BITS: u32 = 0xD000_077B;
const FPCAR_BITS: u32 = !7;
const FPDSCR_BITS: u32 = 0x07C0_0000;

/// Whether `hw1:hw2` is a word of CP10 or CP11, the FPU's: `hw1` of `111x110x` or `111x1110`, not of `111x1111`, which
/// is no coprocessor space [DDI0553 rB.z §E2.1.243 p.2026], with `hw2[11:9]` 101.
pub(crate) const fn is_fp(hw1: u16, hw2: u16) -> bool {
    let coprocessor = hw1 & 0xEE00 == 0xEC00 || hw1 & 0xEF00 == 0xEE00;
    coprocessor && hw2 & 0x0E00 == 0x0A00
}

/// An FPU a chip can pick: a constant of this type. Its logic is the crate's own.
#[derive(Clone, Copy)]
pub struct Fpu(&'static dyn Unit);

impl Fpu {
    /// No FPU: every FP instruction raises NOCP, and the FPU's registers are bus faults.
    pub const NONE: Self = Self(&NoFpu);
    /// The single-precision `FPv5` of the Cortex-M33 [100230 r1p0-08 §1.3 p.11], whose double-precision arithmetic is
    /// UNDEFINED.
    pub const FPV5_SINGLE: Self = Self(&Fpv5Single);

    /// Its logic.
    pub(crate) const fn unit(self) -> &'static dyn Unit {
        self.0
    }
}

impl core::fmt::Debug for Fpu {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.0.name())
    }
}

impl PartialEq for Fpu {
    /// By name: the addresses of two units, which hold nothing, may be equal.
    fn eq(&self, other: &Self) -> bool {
        self.0.name() == other.0.name()
    }
}

impl Eq for Fpu {}

/// The logic of an FPU, which works on the translator's internals.
pub(crate) trait Unit: Sync {
    /// Its name, by which two states compare it.
    fn name(&self) -> &'static str;
    /// The instruction of a word of CP10 or CP11.
    fn decode(&self, hw1: u16, hw2: u16) -> Decoded<Instance>;
    /// The bits of CONTROL that MRS reads and MSR writes.
    fn control_bits(&self) -> u32;
    /// Writes the code after a change of the mode or of CONTROL: the FP check runs again.
    fn check_again(&self, x: &mut Emitter<'_>);
    /// The class of the most expensive entry.
    fn entry_class(&self) -> CostClass;
    /// Writes the jump of an entry that stacks an FP context to `fp`, where [`Self::fp_entry`] writes its code.
    fn choose_frame(&self, x: &mut Emitter<'_>, fp: DynamicLabel);
    /// Writes the code of an entry that stacks an FP context, behind the exception block's.
    fn fp_entry(&self, x: &mut Emitter<'_>, entry: FpEntry);
    /// The frame that `exc_return` names.
    fn frame(&self, exc_return: u32) -> Frame;
    /// Writes the end of the returning handler's FP context: CLRONRET.
    fn clear_on_return(&self, x: &mut Emitter<'_>);
    /// The word of the FPU's register at `addr`, a multiple of 4, `None` where it has none.
    fn read(&self, state: &Armv8mState, addr: u32) -> Option<u32>;
    /// Writes the lanes `lanes` of `word` to it; `None` is a bus fault.
    fn write(&self, state: &mut Armv8mState, addr: u32, word: u32, lanes: u32) -> Option<()>;
}

/// No FPU.
#[derive(Debug)]
struct NoFpu;

impl Unit for NoFpu {
    fn name(&self) -> &'static str {
        "NoFpu"
    }

    /// The core's NOCP.
    fn decode(&self, hw1: u16, hw2: u16) -> Decoded<Instance> {
        translate::decode(
            hw1,
            // #[gamma::skip(expr.increment, reason = "the core's NOCP is the same for every coprocessor")]
            // #[gamma::skip(expr.decrement, reason = "the core's NOCP is the same for every coprocessor")]
            hw2,
        )
    }

    /// nPRIV and SPSEL.
    fn control_bits(&self) -> u32 {
        0b011
    }

    fn check_again(&self, _: &mut Emitter<'_>) {}

    fn entry_class(&self) -> CostClass {
        CostClass::ExceptionEntry
    }

    fn choose_frame(&self, _: &mut Emitter<'_>, _: DynamicLabel) {}

    fn fp_entry(&self, _: &mut Emitter<'_>, _: FpEntry) {}

    /// The basic one: `FType` 0 is UNPREDICTABLE without an FPU [DDI0553 rB.z §E2.1.420 p.2089 lines 8-15], ignored,
    /// the simulator's choice (specs/hardware/cortex-m33/ref/tzen0.md, section 2).
    fn frame(&self, _: u32) -> Frame {
        Frame::Basic
    }

    fn clear_on_return(&self, _: &mut Emitter<'_>) {}

    fn read(&self, _: &Armv8mState, _: u32) -> Option<u32> {
        None
    }

    fn write(&self, _: &mut Armv8mState, _: u32, _: u32, _: u32) -> Option<()> {
        None
    }
}

/// The single-precision `FPv5`.
#[derive(Debug)]
struct Fpv5Single;

impl Unit for Fpv5Single {
    fn name(&self) -> &'static str {
        "Fpv5Single"
    }

    fn decode(&self, hw1: u16, hw2: u16) -> Decoded<Instance> {
        fp::decode(hw1, hw2)
    }

    /// nPRIV, SPSEL, and FPCA [DDI0553 rB.z §C2.4.125 p.758, §C2.4.126 p.763].
    fn control_bits(&self) -> u32 {
        0b111
    }

    fn check_again(&self, x: &mut Emitter<'_>) {
        x.clear_ready();
    }

    fn entry_class(&self) -> CostClass {
        CostClass::ExceptionEntryFp
    }

    fn choose_frame(&self, x: &mut Emitter<'_>, fp: DynamicLabel) {
        x.if_fp_context(fp);
    }

    fn fp_entry(&self, x: &mut Emitter<'_>, entry: FpEntry) {
        x.write_fp_entry(entry);
    }

    fn frame(&self, exc_return: u32) -> Frame {
        Frame::named(exc_return)
    }

    fn clear_on_return(&self, x: &mut Emitter<'_>) {
        x.write_clear_on_return();
    }

    fn read(&self, state: &Armv8mState, addr: u32) -> Option<u32> {
        let fp = &state.fp;
        // #[gamma::skip(return_value.default, reason = "None is the default")]
        Some(match addr {
            CPACR => fp.cpacr,
            FPCCR => fp.fpccr,
            FPCAR => fp.fpcar,
            FPDSCR => fp.fpdscr,
            // Single precision, 16 doubleword registers, square root and divide [§D1.2.178].
            MVFR0 => 0x1011_0021,
            // Fused multiply-accumulate, half-precision conversions, NaN propagation, and flush to zero [§D1.2.179].
            MVFR1 => 0x1100_0011,
            // VSEL, VMAXNM, VMINNM, and the directed roundings and conversions [§D1.2.180].
            MVFR2 => 0x0000_0040,
            _ => return None,
        })
    }

    /// A store to MVFR0 to MVFR2, which are read-only, changes nothing. A byte or a halfword is UNPREDICTABLE [DDI0553
    /// rB.z §D1.2.99 p.1632, §D1.2.100 p.1633]; the board (`sweep-fp` and `fp-choices/narrow-fpccr` of
    /// tests/vectors/programs) writes its bytes, but any store writes FPCAR whole, 0 outside its bytes, and SPLIMVIOL, in
    /// FPCCR's second byte, goes with the first.
    fn write(&self, state: &mut Armv8mState, addr: u32, word: u32, lanes: u32) -> Option<()> {
        let old = self.read(state, addr)?;
        let (fp, stored) = (&mut state.fp, word & lanes);
        let over = |lanes: u32| old & !lanes | stored & lanes;
        // #[gamma::skip(literal.int_decrement, reason = "an access writes all of a byte's bits or none")]
        // #[gamma::skip(literal.int_to_one, reason = "an access writes all of a byte's bits or none")]
        let first = lanes & 0xFF != 0;
        match addr {
            CPACR => fp.set_cpacr(over(lanes)),
            FPCCR if first => fp.set_fpccr(over(lanes | SPLIMVIOL)),
            FPCCR => fp.set_fpccr(over(lanes & !SPLIMVIOL)),
            FPCAR => fp.fpcar = stored & FPCAR_BITS,
            FPDSCR => fp.set_fpdscr(over(lanes)),
            _ => {}
        }
        Some(())
    }
}

seam_or_crate! {
/// The FPU of the core and its registers, the last field of [`Armv8mState`].
///
/// Its fields are private: in Rust its setters clear the check's word where they change what it mirrors, but for the
/// end of a lazy save, whose word is 0; the generated code writes the registers and that word only in `translate::fp`,
/// the one module that reads their offsets, as `field!` refuses them (the invariant `fp-ready`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FpState {
    /// S0 to S31; `D[n]` is `S[2n + 1]:S[2n]` [DDI0553 rB.z §B3.3 p.72].
    s: [u32; 32],
    /// FPSCR.
    fpscr: u32,
    /// CPACR: CP10 and CP11, which are equal.
    cpacr: u32,
    /// FPCCR.
    fpccr: u32,
    /// FPCAR.
    fpcar: u32,
    /// FPDSCR.
    fpdscr: u32,
    /// Whether the FP check holds, 0 or 1: CP10 lets the current privilege run FP instructions, no context is to be
    /// saved, and none is to be made. 0 makes the next FP instruction run the check.
    ready: u32,
    /// The FPU.
    fpu: Fpu,
}
}

#[cfg(feature = "testing")]
impl Default for FpState {
    /// The state of a core without an FPU.
    fn default() -> Self {
        Self::new(Fpu::NONE)
    }
}

impl FpState {
    /// The offsets in [`Armv8mState`] of S0, FPSCR, CPACR, FPCCR, FPCAR, and the check's word: the generated code's,
    /// which only `translate::fp` reads (the invariant `fp-ready`).
    pub(crate) const S_AT: usize = offset_of!(Armv8mState, fp.s);
    pub(crate) const FPSCR_AT: usize = offset_of!(Armv8mState, fp.fpscr);
    pub(crate) const CPACR_AT: usize = offset_of!(Armv8mState, fp.cpacr);
    pub(crate) const FPCCR_AT: usize = offset_of!(Armv8mState, fp.fpccr);
    pub(crate) const FPCAR_AT: usize = offset_of!(Armv8mState, fp.fpcar);
    pub(crate) const READY_AT: usize = offset_of!(Armv8mState, fp.ready);

    seam_or_crate! {
        /// The state of `fpu` after a reset: the registers at their reset values, S0 to S31, FPSCR, and FPCAR, which
        /// are UNKNOWN, 0, the simulator's choice.
        #[must_use]
        const fn new(fpu: Fpu) -> Self {
            Self {
                s: [0; 32],
                fpscr: 0,
                cpacr: 0,
                fpccr: FPCCR_RESET,
                fpcar: 0,
                fpdscr: 0,
                ready: 0,
                fpu,
            }
        }
    }

    /// The FPU.
    pub(crate) const fn fpu(&self) -> Fpu {
        self.fpu
    }

    /// Makes the next FP instruction run the check, after a change of the mode.
    pub(crate) const fn check_again(&mut self) {
        self.ready = 0;
    }

    /// Whether CP10 lets code of the privilege `privileged` run FP instructions (`IsCPEnabled` [DDI0553 rB.z §E2.1.242
    /// p.2025]); CP10 10, which is UNPREDICTABLE, refuses as 00.
    const fn cp10_lets(&self, privileged: bool) -> bool {
        match self.cpacr >> CP10 & 0b11 {
            0b01 => privileged,
            0b11 => true,
            _ => false,
        }
    }

    /// Whether the code of the context whose words an entry reserved could take `fault`, `HardFault`, `BusFault`, or
    /// `UsageFault`, those a fault of the save takes: FPCCR's *RDY bit, which counts with HFRDY alone. One without it is
    /// UNPREDICTABLE [DDI0553 rB.z §E2.1.401 p.2079 lines 15-19], and the board escalates its fault
    /// (`fp-choices/bfrdy-alone` and `ufrdy-alone` of tests/vectors/programs).
    pub(crate) const fn was_ready(&self, fault: u32) -> bool {
        let bit = match fault {
            HARD_FAULT => HFRDY,
            BUS_FAULT => BFRDY,
            _ => UFRDY,
        } | HFRDY;
        self.fpccr & bit == bit
    }

    /// The end of the lazy save, LSPACT 0. The check's word stays 0: the instruction runs the check again.
    pub(crate) const fn saved(&mut self) {
        self.fpccr &= !LSPACT;
    }

    seam_or_crate! {
        /// Sets CPACR to `value`: CP10, which CP11 follows where they differ, an UNPREDICTABLE value; the other fields
        /// are RAZ/WI [DDI0553 rB.z §D1.2.14 p.1483].
        const fn set_cpacr(&mut self, value: u32) {
            self.cpacr = (value >> CP10 & 0b11) * (0b101 << CP10);
            self.ready = 0;
        }
    }

    seam_or_crate! {
        /// Sets FPCCR to `value`, its writable bits.
        const fn set_fpccr(&mut self, value: u32) {
            self.fpccr = value & FPCCR_BITS;
            self.ready = 0;
        }
    }

    seam_or_crate! {
        /// Sets FPDSCR to `value`, its writable bits.
        const fn set_fpdscr(&mut self, value: u32) {
            self.fpdscr = value & FPDSCR_BITS;
        }
    }

    #[cfg(feature = "testing")]
    /// S0 to S31.
    #[must_use]
    pub const fn s(&self) -> [u32; 32] {
        self.s
    }

    #[cfg(feature = "testing")]
    /// Sets S0 to S31.
    pub const fn set_s(&mut self, s: [u32; 32]) {
        self.s = s;
    }

    #[cfg(any(test, feature = "testing"))]
    /// FPSCR.
    #[must_use]
    pub const fn fpscr(&self) -> u32 {
        self.fpscr
    }

    #[cfg(any(test, feature = "testing"))]
    /// Sets FPSCR.
    pub const fn set_fpscr(&mut self, fpscr: u32) {
        self.fpscr = fpscr;
    }

    #[cfg(feature = "testing")]
    /// FPCCR.
    #[must_use]
    pub const fn fpccr(&self) -> u32 {
        self.fpccr
    }

    #[cfg(feature = "testing")]
    /// FPCAR.
    #[must_use]
    pub const fn fpcar(&self) -> u32 {
        self.fpcar
    }

    #[cfg(feature = "testing")]
    /// Sets FPCAR to `fpcar`, its writable bits.
    pub const fn set_fpcar(&mut self, fpcar: u32) {
        self.fpcar = fpcar & FPCAR_BITS;
    }

    #[cfg(test)]
    /// Whether the check holds, for the unit test of [`execute_fp_check`].
    pub(crate) const fn ready(&self) -> bool {
        self.ready != 0
    }
}

/// The FP check: whether CP10 lets the current privilege run FP instructions (`IsCPEnabled` [DDI0553 rB.z §E2.1.242
/// p.2025]), and `ExecuteFPCheck` [§E2.1.127 p.1977-1978]: with ASPEN 1 and no context active, a new one, FPCA 1 and
/// FPSCR FPDSCR, its condition flags and cumulative bits 0. Where CP10 refuses, it changes nothing, and the code that
/// called it raises NOCP. With a context to save, LSPACT 1, `PreserveFPState` [§E2.1.331 p.2058-2060] comes before the
/// new one: its save block's work, which [`SAVING`] in the state's `exception` asks for, with NOCP in `derived` where
/// CP10 refuses the context's privilege, which wins over SPLIMVIOL; but SPLIMVIOL, which stores nothing, needs no
/// block. The generated code calls it, by `Emitter::fp_check`.
pub(crate) extern "C" fn execute_fp_check(state: &mut Armv8mState, _: u32) {
    if !state.fp.cp10_lets(privileged(state)) {
        return;
    }
    if state.fp.fpccr & LSPACT != 0 {
        if !state.fp.cp10_lets(state.fp.fpccr & USER == 0) {
            (state.exception, state.derived) = (SAVING, Exception::NoCp.into());
            return;
        }
        if state.fp.fpccr & SPLIMVIOL == 0 {
            state.exception = SAVING;
            return;
        }
        state.fp.saved();
    }
    if state.fp.fpccr & ASPEN != 0 && state.control & FPCA == 0 {
        state.control |= FPCA;
        state.fp.fpscr = state.fp.fpdscr;
    }
    // #[gamma::skip(literal.int_increment, reason = "the check tests it against 0")]
    state.fp.ready = 1;
}

/// What an entry with an FP context, CONTROL.FPCA 1, does before its frame's stores, SP still the interrupted code's:
/// it ends the context for the handler, whose first FP instruction runs the check. With LSPEN 1 `UpdateFPCCR` [DDI0553
/// rB.z §E2.1.418 p.2086-2087], which a fault of a store doesn't skip [§E2.1.335 p.2061-2062]: FPCAR the FP words'
/// address, LSPACT 1, and what the save needs of the context, over an earlier record, if any; SPLIMVIOL where the words
/// start below the active stack's limit, so not where the limit lies in the frame at or below their first one, as the
/// pseudocode has it and rule RVBHY reads otherwise [§B3.19 p.109]; MONRDY 0, since `DEMCR.MON_EN` is 0. With LSPEN 0
/// nothing is reserved: the block checks CP10 and stores the words, but for a frame below the limit, whose STKOF alone it
/// records. The pseudocode checks CP10 there too [§E2.1.335 p.2062 lines 55-57]; an entry may abandon the rest of its
/// stacking [§B3.19 RVNSK p.108], as the board does (`fp-entry/refused-below` of tests/vectors/programs). The exception
/// block's code calls it, with an argument it has no use for.
pub(crate) extern "C" fn reserve_fp_frame(state: &mut Armv8mState, _: u32) {
    // Bit 2 of the frame's address, which `PushStack` clears, is in no bit of FPCAR, nor in the limit.
    let frame = state.sp.wrapping_sub(Frame::Fp.size());
    let process = state.ipsr == 0 && state.control & SPSEL != 0;
    let limit = state.limits.of(process);
    state.fp.check_again();
    if state.fp.fpccr & LSPEN == 0 {
        return;
    }
    let words = frame.wrapping_add(Frame::Basic.size());
    // #[gamma::skip(literal.int_increment, reason = "bit 0 is LSPACT, which is set beside it")]
    let now = LSPACT | reserved(state) | if words < limit { SPLIMVIOL } else { 0 };
    state.fp.fpcar = words & FPCAR_BITS;
    state.fp.fpccr = state.fp.fpccr & !RECORD | now;
}

/// What `UpdateFPCCR` records of the code that an entry interrupts, beside LSPACT.
fn reserved(state: &Armv8mState) -> u32 {
    // #[gamma::skip(literal.int_increment, reason = "bit 0 is LSPACT, which the caller sets")]
    let bit = |set: bool, bit: u32| if set { bit } else { 0 };
    let could_take = could_take(state);
    // #[gamma::skip(expr.increment, reason = "bit 0 is LSPACT, which the caller sets")]
    bit(!privileged(state), USER)
        | bit(state.ipsr == 0, THREAD)
        | bit(could_take(HARD_FAULT), HFRDY)
        | bit(could_take(MEM_MANAGE), MMRDY)
        | bit(could_take(BUS_FAULT), BFRDY)
        | bit(could_take(USAGE_FAULT), UFRDY)
}
