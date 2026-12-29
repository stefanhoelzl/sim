//! The FPU of a core, and its state (specs/planned/floating-point/fp-state.md): the FPUs a chip can pick ([`Fpu`]),
//! what each does ([`Unit`]), the registers S0 to S31, FPSCR, and those of the System Control Space ([`FpState`]), and
//! the FP check ([`execute_fp_check`]), whose result the state's word `ready` holds until something it depends on
//! changes.
//!
//! ```text
//!  a word of CP10 or CP11 ──► the FPU's decode ──► NoFpu: the core's tables, NOCP
//!                                                  Fpv5Single: its own tables; the check, then the instruction
//!  a load or a store in the System Control Space ──► the core's registers ──► else the FPU's
//! ```

use core::mem::offset_of;

use sim::desc::Decoded;

use crate::Armv8mState;
use crate::descriptions::fp;
use crate::scs::privileged;
use crate::translate::{self, Emitter, Instance};

/// CONTROL.FPCA: an FP context is active [DDI0553 rB.z §D1.2.29 p.1517].
const FPCA: u32 = 1 << 2;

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
/// FPCCR.ASPEN, which makes the check create a context, and its reset value, ASPEN and LSPEN.
const ASPEN: u32 = 1 << 31;
const FPCCR_RESET: u32 = 0xC000_0000;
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
    /// The single-precision `FPv5` of the Cortex-M33 [100230 r1p0-08 §1.3 p.11]. Its instructions that only move bits
    /// are built, no arithmetic yet, whose words are UNDEFINED.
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
    /// The word of the FPU's register at `addr`, `None` where it has none.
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
        translate::decode(hw1, hw2)
    }

    /// nPRIV and SPSEL.
    fn control_bits(&self) -> u32 {
        0b011
    }

    fn check_again(&self, _: &mut Emitter<'_>) {}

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

    fn read(&self, state: &Armv8mState, addr: u32) -> Option<u32> {
        let fp = &state.fp;
        Some(match addr & !3 {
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

    /// A store to MVFR0 to MVFR2, which are read-only, changes nothing.
    fn write(&self, state: &mut Armv8mState, addr: u32, word: u32, lanes: u32) -> Option<()> {
        let old = self.read(state, addr)?;
        let (fp, value) = (&mut state.fp, old & !lanes | word & lanes);
        match addr & !3 {
            CPACR => fp.set_cpacr(value),
            FPCCR => fp.set_fpccr(value),
            FPCAR => fp.fpcar = value & FPCAR_BITS,
            FPDSCR => fp.set_fpdscr(value),
            _ => {}
        }
        Some(())
    }
}

seam_or_crate! {
/// The FPU of the core and its registers, the last field of [`Armv8mState`].
///
/// Its fields are private: in Rust its setters clear the check's word where they change what it mirrors; the generated
/// code writes the registers and that word only in `translate::fp`, the one module that reads their offsets, as
/// `field!` refuses them (the invariant `fp-ready`).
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
    /// Whether the FP check holds, 0 or 1: CP10 lets the current privilege run FP instructions, and no context is to be
    /// made. 0 makes the next FP instruction run the check.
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
    /// The offsets in [`Armv8mState`] of S0, FPSCR, and the check's word: the generated code's, which only
    /// `translate::fp` reads (the invariant `fp-ready`).
    pub(crate) const S_AT: usize = offset_of!(Armv8mState, fp.s);
    pub(crate) const FPSCR_AT: usize = offset_of!(Armv8mState, fp.fpscr);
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

    seam_or_crate! {
        /// Sets CPACR to `value`: CP10, which CP11 follows where they differ, an UNPREDICTABLE value; the other fields
        /// are RAZ/WI [DDI0553 rB.z §D1.2.14 p.1483].
        const fn set_cpacr(&mut self, value: u32) {
            self.cpacr = (value >> CP10 & 0b11) * (0b101 << CP10);
            self.ready = 0;
        }
    }

    seam_or_crate! {
        /// Sets FPCCR to `value`, its writable bits. LSPACT has no effect until the lazy save is built.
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

    #[cfg(test)]
    /// Whether the check holds, for the unit test of [`execute_fp_check`].
    pub(crate) const fn ready(&self) -> bool {
        self.ready != 0
    }
}

/// The FP check: whether CP10 lets the current privilege run FP instructions (`IsCPEnabled` [DDI0553 rB.z §E2.1.242
/// p.2025]), and `ExecuteFPCheck` [§E2.1.127 p.1977-1978]: with ASPEN 1 and no context active, a new one, FPCA 1 and
/// FPSCR FPDSCR, its condition flags and cumulative bits 0. CP10 10, which is UNPREDICTABLE, refuses as 00. Where CP10
/// refuses, it changes nothing, and the code that called it raises NOCP. The generated code calls it, by
/// `Emitter::fp_check`.
pub(crate) extern "C" fn execute_fp_check(state: &mut Armv8mState, _: u32) {
    let enabled = match state.fp.cpacr >> CP10 & 0b11 {
        0b01 => privileged(state),
        0b11 => true,
        _ => false,
    };
    if !enabled {
        return;
    }
    if state.fp.fpccr & ASPEN != 0 && state.control & FPCA == 0 {
        state.control |= FPCA;
        state.fp.fpscr = state.fp.fpdscr;
    }
    state.fp.ready = 1;
}
