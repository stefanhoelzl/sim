//! The system instructions: MRS, MSR (register), CPS, SVC, and the hints that wait or signal (WFE, WFI, SEV). The
//! privilege and register rules: privileged in Handler mode or with CONTROL.nPRIV 0
//! (`CurrentModeIsPrivileged` [DDI0553 rB.z §E2.1.67 p.1949]); the active stack pointer the process one in Thread
//! mode with CONTROL.SPSEL 1, else the main one, `Sp` the active and `OtherSp` the other [DDI0553 rB.z §B3.8 p.78];
//! the execution priority -1 or below in NMI and `HardFault` (IPSR 2 and 3) [DDI0553 rB.z §B3.9 p.80], until the
//! exception model gives the real one. The tests run in the flag-clobbering scope.
//!
//! An instruction that can unmask an interrupt or change whether the core runs leaves for the engine at the next
//! instruction by the exit of a changed state, where the engine asks where the core goes on: MSR of PRIMASK, BASEPRI,
//! `BASEPRI_MAX`, or FAULTMASK; CPSIE; SEV, WFE, WFI. SVC raises its exception at the next instruction. Their effects
//! end their block, so the flags are live before them.

#![expect(
    clippy::many_single_char_names,
    reason = "the registers are the pseudocode's d, n; the emitter is x"
)]

use sim::__private::enc::Alu;
use sim::desc::{Decode, Decoded, RegNotPc, encoding, instruction, x86};

use crate::facts::{Facts, State};
use crate::fields::{Dst, Flag, Imm, MsrMask, Opaque, Register, ShouldBe, Src, SysM};
use crate::translate::field;
use crate::translate::{
    Effects, Emitter, FlagScope, FlagWord, Flags, Mark, Rd, Writes, read_limit, write_limit,
};
use crate::{Armv8m, CostClass, Exception, ExecutionState, Unpredictable};

/// The state field offsets the system instructions use.
#[derive(Clone, Copy, Debug)]
struct Words {
    ipsr: i32,
    control: i32,
    other_sp: i32,
}

/// The offsets of [`Words`].
const WORDS: Words = Words {
    ipsr: field!(ipsr),
    control: field!(control),
    other_sp: field!(other_sp),
};

/// Jumps to `>unprivileged` in Thread mode with CONTROL.nPRIV 1.
macro_rules! unless_privileged {
    ($f:expr, $w:expr) => {
        x86!($f
            ; cmp DWORD [r14 + $w.ipsr], 0 ; jne >privileged
            ; test DWORD [r14 + $w.control], 1 ; jnz >unprivileged
            ; privileged:
        )
    };
}

/// Jumps to `>main` unless the process stack is the active one: Thread mode with CONTROL.SPSEL 1.
macro_rules! unless_process {
    ($f:expr, $w:expr) => {
        x86!($f
            ; cmp DWORD [r14 + $w.ipsr], 0 ; jne >main
            ; test DWORD [r14 + $w.control], 2 ; jz >main
        )
    };
}

/// A special register of MRS and MSR, by `SYSm` [DDI0553 rB.z §C2.4.125 p.755]: the Security Extension's `_NS`
/// registers and the PACBTI extension's keys are absent, reserved as the other values it names no register by, the case
/// [`Unpredictable::ReservedSpecialRegister`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Special {
    /// A view of the xPSR, `SYSm` 0 to 3 and 5 to 7: bit 0 adds IPSR, bit 1 EPSR (0 to MRS), bit 2 leaves out APSR.
    Xpsr(u32),
    Msp,
    Psp,
    Msplim,
    Psplim,
    Primask,
    Basepri,
    BasepriMax,
    Faultmask,
    Control,
    /// None: a reserved `SYSm`, which reads as zero and takes no write.
    Reserved,
}

impl Special {
    fn new(sysm: SysM) -> Self {
        let sysm = sysm.value();
        match sysm {
            0..=3 | 5..=7 => Self::Xpsr(sysm),
            8 => Self::Msp,
            9 => Self::Psp,
            10 => Self::Msplim,
            11 => Self::Psplim,
            16 => Self::Primask,
            17 => Self::Basepri,
            18 => Self::BasepriMax,
            19 => Self::Faultmask,
            20 => Self::Control,
            _ => Self::Reserved,
        }
    }

    /// The case of a reserved register, none of another.
    fn case(self) -> Option<Unpredictable> {
        (self == Self::Reserved).then_some(Unpredictable::ReservedSpecialRegister)
    }

    /// Whether the view holds the APSR.
    const fn apsr(self) -> bool {
        matches!(self, Self::Xpsr(sysm) if sysm & 4 == 0)
    }

    /// The facts of MRS of it: the state it reads, privileged but a view of the xPSR, whose IPSR privilege hides only
    /// in Thread mode, where it is 0. CONTROL holds nPRIV and SPSEL; MSP and PSP are banked by name, not by SPSEL.
    const fn read(self) -> Facts {
        let reads = match self {
            Self::Xpsr(_) if self.apsr() => State::N
                .or(State::Z)
                .or(State::C)
                .or(State::V)
                .or(State::Q)
                .or(State::GE),
            Self::Basepri | Self::BasepriMax => State::BASEPRI,
            Self::Primask | Self::Faultmask => State::MASKS,
            Self::Control => State::SPSEL,
            _ => State::NONE,
        };
        Facts {
            privileged: !matches!(self, Self::Xpsr(_) | Self::Reserved),
            ..Facts::reading(reads)
        }
    }

    /// The facts of MSR of it: privileged but the APSR and the views it doesn't write; `BASEPRI_MAX` reads BASEPRI.
    const fn write(self) -> Facts {
        let reads = match self {
            Self::BasepriMax => State::BASEPRI,
            _ => State::NONE,
        };
        Facts {
            privileged: !matches!(self, Self::Xpsr(_) | Self::Reserved),
            ..Facts::reading(reads)
        }
    }
}

/// MRS.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mrs {
    d: RegNotPc,
    reg: Special,
}

/// MRS [DDI0553 rB.z §C2.4.125 p.755]
#[instruction(isa = Armv8m)]
impl Mrs {
    /// The register's value, 0 where privilege hides it [DDI0553 rB.z §C2.4.125 p.756-758], and of a reserved one,
    /// which the Cortex-M33 reads as zero [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`,
    /// tests/vectors/results/mrs.txt].
    fn emit(&self, x: &mut Emitter<'_>) {
        let (s, t) = (x.scratch(), x.scratch());
        match self.reg {
            Special::Xpsr(sysm) => read_xpsr(x, sysm, (s, t)),
            Special::Msp | Special::Psp => read_stack_pointer(x, self.reg == Special::Msp, s),
            Special::Control => {
                let (control, bits) = (field!(control), x.control_bits());
                x.clobbers_flags(|f| {
                    x86!(f ; mov Rd(s.id()), DWORD [r14 + control]);
                    f.op_imm(Alu::And, s, bits);
                });
            }
            Special::Reserved => x86!(x ; mov Rd(s.id()), 0),
            reg => read_privileged(x, reg, s),
        }
        x.free(t);
        x.write(self.d, s);
    }

    fn effects(&self) -> Effects {
        Effects {
            reads: if self.reg.apsr() {
                Flags::ALL
            } else {
                Flags::NONE
            },
            case: self.reg.case(),
            ..Effects::default()
        }
    }

    fn facts(&self) -> Facts {
        self.reg.read()
    }

    fn cost(&self) -> CostClass {
        CostClass::System
    }

    /// `d IN {13,15}` UNPREDICTABLE; a reserved `SYSm` the case [`Unpredictable::ReservedSpecialRegister`].
    #[encoding(0b11110011111, z1: ShouldBe<0>[1], z2: ShouldBe<0b1111>[4], 0b10, z3: ShouldBe<0>[1], 0b0, Rd: Dst<4>[4], SYSm: SysM[8])]
    fn t1(
        z1: ShouldBe<0>,
        z2: ShouldBe<0b1111>,
        z3: ShouldBe<0>,
        Rd: Dst<4>,
        SYSm: SysM,
    ) -> Decoded<Self> {
        let _ = (z1, z2);
        z3.fixed(1)?;
        Ok(Self {
            d: Rd.not_sp_or_pc()?,
            reg: Special::new(SYSm),
        })
    }
}

/// MRS of a view of the xPSR into `s`: the APSR's N, Z, C, V, Q, and GE with the DSP extension (bit 2 clear), IPSR
/// privileged (bit 0), EPSR as 0.
fn read_xpsr(x: &mut Emitter, sysm: u32, (s, t): (Rd, Rd)) {
    let (i, k) = (s.id(), t.id());
    x86!(x; mov Rd(i), 0);
    if sysm & 4 == 0 {
        x.flags_into_words();
        let ge = x.dsp().then_some(FlagWord::GE);
        let flags = [
            (FlagWord::N, 31),
            (FlagWord::Z, 30),
            (FlagWord::C, 29),
            (FlagWord::V, 28),
            (FlagWord::Q, 27),
        ];
        x.clobbers_flags(|f| {
            for (word, bit) in flags.into_iter().chain(ge.map(|ge| (ge, 16))) {
                word.load(f, t);
                x86!(f ; shl Rd(k), bit ; or Rd(i), Rd(k));
            }
        });
    }
    if sysm & 1 == 1 {
        let w = WORDS;
        x.clobbers_flags(|f| {
            unless_privileged!(f, w);
            x86!(f ; or Rd(i), DWORD [r14 + w.ipsr] ; unprivileged:);
        });
    }
}

/// MRS of MSP (`main`) or PSP into `s`, privileged only.
fn read_stack_pointer(x: &mut Emitter, main: bool, s: Rd) {
    let sp = x.reg(super::helpers::SP.into());
    let (i, p, w) = (s.id(), sp.id(), WORDS);
    x.clobbers_flags(|f| {
        if main {
            x86!(f ; mov Rd(i), Rd(p));
            unless_process!(f, w);
            x86!(f ; mov Rd(i), DWORD [r14 + w.other_sp] ; main:);
        } else {
            x86!(f ; mov Rd(i), DWORD [r14 + w.other_sp]);
            unless_process!(f, w);
            x86!(f ; mov Rd(i), Rd(p) ; main:);
        }
        unless_privileged!(f, w);
        x86!(f ; jmp >done ; unprivileged: ; mov Rd(i), 0 ; done:);
    });
}

/// MRS of a limit or a mask into `s`, privileged only; `BASEPRI_MAX` reads BASEPRI.
fn read_privileged(x: &mut Emitter, reg: Special, s: Rd) {
    let at = match reg {
        Special::Primask => field!(primask),
        Special::Faultmask => field!(faultmask),
        _ => field!(basepri),
    };
    let limit = match reg {
        Special::Msplim => Some(false),
        Special::Psplim => Some(true),
        _ => None,
    };
    let (i, w) = (s.id(), WORDS);
    x.clobbers_flags(|f| {
        x86!(f; mov Rd(i), 0);
        unless_privileged!(f, w);
        if let Some(process) = limit {
            read_limit(f, process, s);
        } else {
            x86!(f ; mov Rd(i), DWORD [r14 + at]);
        }
        x86!(f; unprivileged:);
    });
}

/// MSR of MSPLIM, or of PSPLIM where `process`, from `v`, privileged only, by the generated code's one writer of the
/// limits, which keeps the larger of them with `t` ([`write_limit`]).
fn write_limit_privileged(x: &mut Emitter, process: bool, (v, t): (Rd, Rd)) {
    let w = WORDS;
    x.clobbers_flags(|f| {
        unless_privileged!(f, w);
        write_limit(f, process, (v, t));
        x86!(f; unprivileged:);
    });
}

/// MSR (register).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Msr {
    n: RegNotPc,
    reg: Special,
    mask: u32,
    /// Its UNPREDICTABLE case: a reserved register, or a `mask` 00 or other than 10 above the APSR's views.
    case: Option<Unpredictable>,
}

/// MSR (register) [DDI0553 rB.z §C2.4.126 p.760]
#[instruction(isa = Armv8m)]
impl Msr {
    /// The register written from `R[n]` [DDI0553 rB.z §C2.4.126 p.762-763], then the stop where it can unmask an
    /// interrupt, whatever the privilege.
    fn emit(&self, x: &mut Emitter<'_>) {
        let v = x.scratch();
        x.read_into(self.n.into(), v);
        let t = x.scratch();
        match self.reg {
            Special::Xpsr(sysm) if sysm & 4 == 0 => write_apsr(x, self.mask, (v, t)),
            Special::Xpsr(_) | Special::Reserved => {}
            Special::Msp | Special::Psp => write_stack_pointer(x, self.reg == Special::Msp, v),
            Special::Control => write_control(x, (v, t)),
            Special::BasepriMax => write_basepri_max(x, (v, t)),
            Special::Faultmask => write_faultmask(x, v),
            Special::Msplim | Special::Psplim => {
                write_limit_privileged(x, self.reg == Special::Psplim, (v, t));
            }
            reg => write_privileged(x, reg, v),
        }
        x.free(t);
        x.free(v);
        if self.stops() {
            x.stop();
        }
    }

    fn effects(&self) -> Effects {
        Effects {
            writes: if self.reg.apsr() && self.mask & 2 != 0 {
                (Flags::ALL, Writes::Always)
            } else {
                (Flags::NONE, Writes::Never)
            },
            mark: if self.stops() {
                Some(Mark::EndsBlock)
            } else {
                (self.reg.apsr() && self.mask & 1 == 1).then_some(Mark::Ge)
            },
            case: self.case,
            ..Effects::default()
        }
    }

    fn facts(&self) -> Facts {
        self.reg.write()
    }

    fn cost(&self) -> CostClass {
        CostClass::System
    }

    /// `n IN {13,15}` UNPREDICTABLE; `mask` 00, or other than 10 with `SYSm` above 3, the case
    /// [`Unpredictable::MsrMask`], and a reserved `SYSm` [`Unpredictable::ReservedSpecialRegister`]. The Cortex-M33
    /// writes nothing to a reserved register; it writes another register whatever the `mask`, 00 among them, and the APSR
    /// the fields `mask` selects, none of 00 [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`,
    /// tests/vectors/results/msr-register.txt, T1 unpredictable-mask-0 and unpredictable-SYSm-8, privileged].
    #[encoding(0b11110011100, z1: ShouldBe<0>[1], Rn: Src<4>[4], 0b10, z2: ShouldBe<0>[1], 0b0, mask: MsrMask[2], z3: ShouldBe<0b00>[2], SYSm: SysM[8])]
    fn t1(
        z1: ShouldBe<0>,
        Rn: Src<4>,
        z2: ShouldBe<0>,
        mask: MsrMask,
        z3: ShouldBe<0b00>,
        SYSm: SysM,
    ) -> Decoded<Self> {
        let _ = (z1, z3);
        z2.fixed(1)?;
        let n = Rn.not_sp_or_pc()?;
        let reg = Special::new(SYSm);
        let mask = mask.value();
        let masked = mask == 0 || (mask != 0b10 && SYSm.value() > 3);
        Ok(Self {
            n,
            reg,
            mask,
            case: reg.case().or(masked.then_some(Unpredictable::MsrMask)),
        })
    }
}

impl Msr {
    /// Whether the write can unmask an interrupt: PRIMASK, BASEPRI, `BASEPRI_MAX`, FAULTMASK.
    const fn stops(self) -> bool {
        matches!(
            self.reg,
            Special::Primask | Special::Basepri | Special::BasepriMax | Special::Faultmask
        )
    }
}

/// MSR of the APSR from `v`: `mask` bit 1 N, Z, C, V, Q from bits 31:27, bit 0 GE from bits 19:16 with the DSP
/// extension; without it the case [`Unpredictable::GeWithoutDsp`], which the effects' mark reports and which the
/// core executes here with GE left [DDI0553 rB.z §C2.4.126 p.762].
fn write_apsr(x: &mut Emitter, mask: u32, (v, t): (Rd, Rd)) {
    let (i, k) = (v.id(), t.id());
    if mask & 1 == 1 && x.dsp() {
        x86!(x ; rorx Rd(k), Rd(i), 16);
        x.clobbers_flags(|f| x86!(f; and Rd(k), 0xF));
        FlagWord::GE.store_low(x, t);
    }
    if mask & 2 == 2 {
        // N, Z, C, V only where a later instruction reads them: else the block writes them again before it ends.
        let live = x.flags_read() != Flags::NONE;
        let words = [
            (FlagWord::N, 31),
            (FlagWord::Z, 30),
            (FlagWord::C, 29),
            (FlagWord::V, 28),
            (FlagWord::Q, 27),
        ];
        let written = if live { &words[..] } else { &words[4..] };
        x.clobbers_flags(|f| {
            for &(word, bit) in written {
                x86!(f ; mov Rd(k), Rd(i) ; shr Rd(k), bit ; and Rd(k), 1);
                word.store_low(f, t);
            }
        });
        if live {
            x.flags_from_words();
        }
    }
}

/// MSR of MSP (`main`) or PSP from `v`, privileged only: `R[n][31:2]:'00'` into the active stack pointer or the
/// other.
fn write_stack_pointer(x: &mut Emitter, main: bool, v: Rd) {
    let sp = x.reg(super::helpers::SP.into());
    let (i, p, w) = (v.id(), sp.id(), WORDS);
    x.clobbers_flags(|f| {
        unless_privileged!(f, w);
        x86!(f; and Rd(i), -4);
        unless_process!(f, w);
        if main {
            x86!(f ; mov DWORD [r14 + w.other_sp], Rd(i) ; jmp >unprivileged ; main: ; mov Rd(p), Rd(i));
        } else {
            x86!(f ; mov Rd(p), Rd(i) ; jmp >unprivileged ; main: ; mov DWORD [r14 + w.other_sp], Rd(i));
        }
        x86!(f; unprivileged:);
    });
}

/// MSR of CONTROL from `v`, privileged only: nPRIV, SPSEL, and with an FPU FPCA; a change of SPSEL in Thread mode swaps
/// the stack pointers, at once (a permitted outcome before the ISB Armv8-M asks for [DDI0553 rB.z §B3.4 p.73]). The
/// next FP instruction runs the check, which nPRIV and FPCA decide.
fn write_control(x: &mut Emitter, (v, t): (Rd, Rd)) {
    let sp = x.reg(super::helpers::SP.into());
    let (i, k, p, w) = (v.id(), t.id(), sp.id(), WORDS);
    let bits = x.control_bits();
    x.clobbers_flags(|f| {
        unless_privileged!(f, w);
        f.op_imm(Alu::And, v, bits);
        x86!(f
            ; mov Rd(k), DWORD [r14 + w.control]
            ; mov DWORD [r14 + w.control], Rd(i)
            ; xor Rd(k), Rd(i)
            ; test Rd(k), 2 ; jz >unprivileged
            ; cmp DWORD [r14 + w.ipsr], 0 ; jne >unprivileged
            ; mov Rd(k), DWORD [r14 + w.other_sp]
            ; mov DWORD [r14 + w.other_sp], Rd(p)
            ; mov Rd(p), Rd(k)
            ; unprivileged:
        );
    });
    x.check_again();
}

/// MSR of `BASEPRI_MAX` from `v`, privileged only: a nonzero byte below BASEPRI, or any nonzero one while BASEPRI is
/// 0, its implemented bits kept [DDI0553 rB.z §C2.4.126 p.763, lines 91-97].
fn write_basepri_max(x: &mut Emitter, (v, t): (Rd, Rd)) {
    let (i, k, w) = (v.id(), t.id(), WORDS);
    let (basepri, mask) = (field!(basepri), x.basepri_mask().cast_signed());
    x.clobbers_flags(|f| {
        unless_privileged!(f, w);
        x86!(f
            ; movzx Rd(i), Rb(i) ; test Rd(i), Rd(i) ; jz >unprivileged
            ; mov Rd(k), DWORD [r14 + basepri]
            ; test Rd(k), Rd(k) ; jz >write
            ; cmp Rd(i), Rd(k) ; jae >unprivileged
            ; write: ; and Rd(i), mask ; mov DWORD [r14 + basepri], Rd(i)
            ; unprivileged:
        );
    });
}

/// MSR of FAULTMASK from `v`, privileged only: set only above priority -1, cleared at any [DDI0553 rB.z §C2.4.126
/// p.763, lines 100-104].
fn write_faultmask(x: &mut Emitter, v: Rd) {
    let (i, w, faultmask) = (v.id(), WORDS, field!(faultmask));
    x.clobbers_flags(|f| {
        unless_privileged!(f, w);
        x86!(f ; and Rd(i), 1 ; jz >write);
        negative_priority(f, w.ipsr);
        x86!(f ; write: ; mov DWORD [r14 + faultmask], Rd(i) ; unprivileged:);
    });
}

/// Jumps to `>unprivileged` at an execution priority of -1 or below: IPSR 2 (NMI) or 3 (`HardFault`).
fn negative_priority(f: &mut FlagScope<'_, '_>, ipsr: i32) {
    x86!(f
        ; cmp DWORD [r14 + ipsr], 2 ; je >negative
        ; cmp DWORD [r14 + ipsr], 3 ; jne >above
        ; negative: ; jmp >unprivileged
        ; above:
    );
}

/// MSR of PRIMASK or BASEPRI from `v`, privileged only: PRIMASK bit 0, BASEPRI its implemented bits.
fn write_privileged(x: &mut Emitter, reg: Special, v: Rd) {
    let (at, mask) = match reg {
        Special::Primask => (field!(primask), 1),
        _ => (field!(basepri), x.basepri_mask().cast_signed()),
    };
    let (i, w) = (v.id(), WORDS);
    x.clobbers_flags(|f| {
        unless_privileged!(f, w);
        x86!(f ; and Rd(i), mask ; mov DWORD [r14 + at], Rd(i) ; unprivileged:);
    });
}

/// CPS.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cps {
    disable: bool,
    i: bool,
    f: bool,
}

/// CPS [DDI0553 rB.z §C2.4.43 p.606]
#[instruction(isa = Armv8m)]
impl Cps {
    /// Privileged only: PRIMASK if `I`, FAULTMASK if `F`, set (CPSID; FAULTMASK only above priority -1) or cleared
    /// (CPSIE) [DDI0553 rB.z §C2.4.43 p.607]; CPSIE can unmask an interrupt: a stop, whatever the privilege.
    fn emit(&self, x: &mut Emitter<'_>) {
        let (w, primask, faultmask) = (WORDS, field!(primask), field!(faultmask));
        let (disable, i, fm) = (self.disable, self.i, self.f);
        let value = i32::from(disable);
        x.clobbers_flags(|f| {
            unless_privileged!(f, w);
            if i {
                x86!(f; mov DWORD [r14 + primask], value);
            }
            if fm && disable {
                negative_priority(f, w.ipsr);
            }
            if fm {
                x86!(f; mov DWORD [r14 + faultmask], value);
            }
            x86!(f; unprivileged:);
        });
        if !disable {
            x.stop();
        }
    }

    fn effects(&self) -> Effects {
        Effects {
            in_it_block: Some(Unpredictable::CpsInItBlock),
            case: (!self.i && !self.f).then_some(Unpredictable::CpsNoMask),
            mark: (!self.disable).then_some(Mark::EndsBlock),
            ..Effects::default()
        }
    }

    /// Privileged only; it writes the masks but reads neither.
    fn facts(&self) -> Facts {
        Facts {
            privileged: true,
            ..Facts::default()
        }
    }

    fn cost(&self) -> CostClass {
        CostClass::System
    }

    /// Neither I nor F is CONSTRAINED UNPREDICTABLE [DDI0553 rB.z §C2.4.43 p.606], the case
    /// [`Unpredictable::CpsNoMask`].
    #[encoding(0b10110110011, im: Flag[1], z: ShouldBe<0b00>[2], I: Flag[1], F: Flag[1])]
    fn t1(im: Flag, z: ShouldBe<0b00>, I: Flag, F: Flag) -> Decoded<Self> {
        let _ = z;
        Ok(Self {
            disable: im.is_set(),
            i: I.is_set(),
            f: F.is_set(),
        })
    }
}

/// The effects of a stop at the next instruction.
fn stop() -> Effects {
    Effects {
        mark: Some(Mark::EndsBlock),
        ..Effects::default()
    }
}

/// SVC.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Svc;

/// SVC [DDI0553 rB.z §C2.4.242 p.947]
#[instruction(isa = Armv8m)]
impl Svc {
    /// `CallSupervisor` [DDI0553 rB.z §E2.1.38 p.1939]: `SVCall`, its return address the next instruction's, ITSTATE
    /// advanced [DDI0553 rB.z §C1.3.7 p.465].
    fn emit(&self, x: &mut Emitter<'_>) {
        x.raise_after(Exception::Svc);
    }

    fn effects(&self) -> Effects {
        stop()
    }

    fn cost(&self) -> CostClass {
        CostClass::Exception
    }

    #[encoding(0b11011111, imm8: Imm<8>[8])]
    fn t1(imm8: Imm<8>) -> Decoded<Self> {
        let _ = imm8;
        Ok(Self)
    }
}

/// SEV.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sev;

/// SEV [DDI0553 rB.z §C2.4.179 p.843]
#[instruction(isa = Armv8m)]
impl Sev {
    /// The event register set [DDI0553 rB.z §B2.1 p.63], a single core's own.
    fn emit(&self, x: &mut Emitter<'_>) {
        let event = field!(event);
        x86!(x; mov DWORD [r14 + event], 1);
        x.stop();
    }

    fn effects(&self) -> Effects {
        stop()
    }

    fn cost(&self) -> CostClass {
        CostClass::Hint
    }

    #[encoding(0b1011111101000000)]
    fn t1() -> Decoded<Self> {
        Ok(Self)
    }

    #[encoding(0b111100111010, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0>[1], 0b000, 0b00000100)]
    fn t2(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0>) -> Decoded<Self> {
        let _ = (z1, z3);
        z2.fixed(1)?;
        Ok(Self)
    }
}

/// WFE.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wfe;

/// WFE [DDI0553 rB.z §C2.4.490 p.1435]
#[instruction(isa = Armv8m)]
impl Wfe {
    /// With the event register set, it is cleared and the PE runs on; else it sleeps until an exception that would
    /// preempt under every mask [DDI0553 rB.z §B2.1 p.63-64], which the engine's next ask tests.
    fn emit(&self, x: &mut Emitter<'_>) {
        let (event, state, wfe) = (field!(event), field!(execution_state), field!(wfe));
        let sleeping = u32::from(ExecutionState::Sleeping).cast_signed();
        let running = u32::from(ExecutionState::Running).cast_signed();
        x.clobbers_flags(|f| {
            x86!(f
                ; cmp DWORD [r14 + event], 0 ; je >sleep
                ; mov DWORD [r14 + event], 0 ; mov DWORD [r14 + state], running ; jmp >done
                ; sleep: ; mov DWORD [r14 + state], sleeping ; mov DWORD [r14 + wfe], 1
                ; done:
            );
        });
        x.stop();
    }

    fn effects(&self) -> Effects {
        stop()
    }

    fn cost(&self) -> CostClass {
        CostClass::Wait
    }

    #[encoding(0b1011111100100000)]
    fn t1() -> Decoded<Self> {
        Ok(Self)
    }

    #[encoding(0b111100111010, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0>[1], 0b000, 0b00000010)]
    fn t2(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0>) -> Decoded<Self> {
        let _ = (z1, z3);
        z2.fixed(1)?;
        Ok(Self)
    }
}

/// WFI.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wfi;

/// WFI [DDI0553 rB.z §C2.4.491 p.1436]
#[instruction(isa = Armv8m)]
impl Wfi {
    /// The PE sleeps until an exception that would preempt with PRIMASK 0 [DDI0553 rB.z §B2.1 p.64], which the engine's
    /// next ask tests.
    fn emit(&self, x: &mut Emitter<'_>) {
        let (state, wfe) = (field!(execution_state), field!(wfe));
        let sleeping = u32::from(ExecutionState::Sleeping).cast_signed();
        x86!(x; mov DWORD [r14 + state], sleeping ; mov DWORD [r14 + wfe], 0);
        x.stop();
    }

    fn effects(&self) -> Effects {
        stop()
    }

    fn cost(&self) -> CostClass {
        CostClass::Wait
    }

    #[encoding(0b1011111100110000)]
    fn t1() -> Decoded<Self> {
        Ok(Self)
    }

    #[encoding(0b111100111010, z1: ShouldBe<0b1111>[4], 0b10, z2: ShouldBe<0>[1], 0b0, z3: ShouldBe<0>[1], 0b000, 0b00000011)]
    fn t2(z1: ShouldBe<0b1111>, z2: ShouldBe<0>, z3: ShouldBe<0>) -> Decoded<Self> {
        let _ = (z1, z2, z3);
        Ok(Self)
    }
}

/// NOCP: the coprocessor space, `hw1[12:8]` of `x11xx` but `x1111` [DDI0553 rB.z §C2.3.1 p.489].
#[derive(Clone, Copy, Debug)]
pub(crate) struct Nocp;

/// NOCP [DDI0553 rB.z §C2.3.1 p.489]
#[instruction(isa = Armv8m)]
impl Nocp {
    /// No coprocessor is present, CP10 and CP11 only with an FPU, whose tables answer their words ([`crate::fpu`]):
    /// `UsageFault` NOCP after the condition test.
    fn emit(&self, x: &mut Emitter<'_>) {
        x.raise(Exception::NoCp);
    }

    fn effects(&self) -> Effects {
        stop()
    }

    fn cost(&self) -> CostClass {
        CostClass::Exception
    }

    /// `hw1[9:8]` 00 or 01. Its op1 `00000x` (P, U, D, and W 0, an STC or LDC with P, U, and W 0) is UNDEFINED before
    /// any coprocessor check, as the board raises it: the 8 `nocp` inputs [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE`
    /// `0x2001_6482`, specs/planned/hw-oracle/spikes/runner.md at 983c36404]. The board deviates from DDI0553's order, whose decode
    /// of these words runs `CheckCPDecodeFaults` (a NOCP without a coprocessor) before its UNDEFINED [DDI0553 rB.z
    /// §C2.3.1 p.489, §C2.4.215 p.893].
    #[encoding(0b111, o: Opaque<1>[1], 0b110, b: Opaque<1>[1], rest: Opaque<8>[8], hw2: Opaque<16>[16])]
    fn t1(o: Opaque<1>, b: Opaque<1>, rest: Opaque<8>, hw2: Opaque<16>) -> Decoded<Self> {
        let _ = (o, hw2);
        if b.value() == 0 && rest.value() & 0xE0 == 0 {
            return Err(Decode::Undefined);
        }
        Ok(Self)
    }

    /// `hw1[9:8]` 10.
    #[encoding(0b111, o: Opaque<1>[1], 0b1110, rest: Opaque<8>[8], hw2: Opaque<16>[16])]
    fn t2(o: Opaque<1>, rest: Opaque<8>, hw2: Opaque<16>) -> Decoded<Self> {
        let _ = (o, rest, hw2);
        Ok(Self)
    }
}
