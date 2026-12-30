//! The plan's hints: per encoding, by instruction and encoding name, what only test design decides: the irregular
//! values of the registers it reads and the chosen values of a value column, the corners of its operands, a fix of the
//! registers for bits the board keeps and the cases don't hold, the register read as a shift's amount, the state
//! columns besides the facts', the state each value MSR writes takes effect by, and the encoding whose rows hold every
//! condition and ITSTATE. An encoding without a hint has the general values and nothing else. Some hints still state
//! rules of Armv8-M (specs/architecture/isa-vectors.md, "Limits").

use super::Column;
use super::fp::{Fixed, NUMBERS, Singles};
use super::fp_hints::FP_HINTS;
use super::values::{
    BITS, BOUNDED, DIVISION, GENERAL, HALVES, IMMEDIATE, LANES, Listed, SATURATING, STATUS,
};
use sim::desc::Field as _;
use sim_arch_armv8m::Unpredictable;
use sim_arch_armv8m::descriptions::SRType;
use sim_arch_armv8m::fields::{FieldKind, ModImm, ShiftAmount, ShiftType};

use super::typed::Fields;

/// A chosen value of a value column, given every field.
pub(crate) type Pick = fn(Fields) -> u32;

/// A corner: three operands with a value each, which only together show a fault; a row of its own has it.
pub(crate) type Corner = [(&'static str, u32); 3];

/// A fix of the registers of a case after the other roles.
pub(crate) type Fix = fn(Fields, &mut [u32; 16]);

/// The values a special register field and a value column write, by the state their effect depends on: of each
/// special register the column of that state.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Writes {
    /// The special register's field.
    pub(crate) register: &'static str,
    /// The register field of the value written.
    pub(crate) value: &'static str,
    /// The special registers' values, each with the column of the state its write's effect depends on.
    pub(crate) states: &'static [(&'static [u32], Column)],
}

/// The hint of one encoding.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hint {
    /// The instruction's name in the decode tables.
    instruction: &'static str,
    /// The encoding's name there.
    encoding: &'static str,
    /// The irregular values of the registers it reads, of a list.
    pub(crate) values: &'static [Listed],
    /// The chosen values of the value column of a register field, given every field: its first operand's at the bounds
    /// of its operation with the immediate.
    pub(crate) chosen: Option<(&'static str, &'static [Pick])>,
    /// The corners of its operands.
    pub(crate) corners: &'static [Corner],
    /// Changes the registers after the other roles: a value whose bits the board keeps and the cases don't hold.
    pub(crate) fix: Option<Fix>,
    /// The register field read as a shift's amount, whose value column has the amounts' edges and list.
    pub(crate) amounts: Option<&'static str>,
    /// The state columns besides the facts': state whose value a write's effect depends on.
    pub(crate) state: &'static [Column],
    /// The state the values it writes take effect by.
    pub(crate) writes: Option<&'static Writes>,
    /// Whether its rows hold every condition with each NZCV and every ITSTATE an IT instruction makes.
    pub(crate) conditions: bool,
    /// The UNPREDICTABLE cases, each with its name, of which a class of an UNPREDICTABLE field gets a row where its first
    /// row hasn't the case: a case whose resolution the class's first row doesn't show.
    pub(crate) cases: &'static [(Unpredictable, &'static str)],
    /// The values of the S registers it reads, of `Vd`, `Vn`, and `Vm`.
    pub(crate) singles: Singles,
    /// A field with test values besides its type's: a list's count, whose type's values pass 32 registers.
    more: Option<(&'static str, &'static [u32])>,
    /// Words with a row of their own, which the plan's rows don't show.
    pub(crate) fixed: &'static [Fixed],
}

/// The hint of `instruction`'s `encoding` of nothing but the general values.
pub(super) const fn h(instruction: &'static str, encoding: &'static str) -> Hint {
    Hint {
        instruction,
        encoding,
        values: GENERAL,
        chosen: None,
        corners: &[],
        fix: None,
        amounts: None,
        state: &[],
        writes: None,
        conditions: false,
        cases: &[],
        singles: NUMBERS,
        more: None,
        fixed: &[],
    }
}

impl Hint {
    /// The hint, its operands' irregular values those of `values`.
    pub(super) const fn values(self, values: &'static [Listed]) -> Self {
        Self { values, ..self }
    }

    /// The hint, the value column of the register field `name` with the chosen values `picks`.
    const fn chosen(self, name: &'static str, picks: &'static [Pick]) -> Self {
        Self {
            chosen: Some((name, picks)),
            ..self
        }
    }

    /// The hint, with a row for each of `corners`.
    pub(super) const fn corners(self, corners: &'static [Corner]) -> Self {
        Self { corners, ..self }
    }

    /// The hint, fixing the registers by `fix`.
    const fn fix(self, fix: Fix) -> Self {
        Self {
            fix: Some(fix),
            ..self
        }
    }

    /// The hint, the register field `name` read as a shift's amount.
    const fn amounts(self, name: &'static str) -> Self {
        Self {
            amounts: Some(name),
            ..self
        }
    }

    /// The hint, with the state columns `state`.
    const fn state(self, state: &'static [Column]) -> Self {
        Self { state, ..self }
    }

    /// The hint, its writes taking effect by `writes`.
    const fn writes(self, writes: &'static Writes) -> Self {
        Self {
            writes: Some(writes),
            ..self
        }
    }

    /// The hint, its UNPREDICTABLE rows showing the cases `cases` too.
    const fn cases(self, cases: &'static [(Unpredictable, &'static str)]) -> Self {
        Self { cases, ..self }
    }

    /// The hint, the S registers it reads with the values `singles`.
    pub(super) const fn singles(self, singles: Singles) -> Self {
        Self { singles, ..self }
    }

    /// The hint, the field `name` with the test values `values` too.
    pub(super) const fn more(self, name: &'static str, values: &'static [u32]) -> Self {
        Self {
            more: Some((name, values)),
            ..self
        }
    }

    /// The hint, with a row for each of `fixed`.
    pub(super) const fn fixed(self, fixed: &'static [Fixed]) -> Self {
        Self { fixed, ..self }
    }

    /// The test values of the field `name` besides its type's.
    pub(crate) fn more_of(&self, name: &str) -> impl Iterator<Item = (u32, u32)> + use<> {
        let more = self.more.filter(|(n, _)| *n == name);
        let values = more.map_or(&[][..], |(_, values)| values);
        values.iter().map(|&v| (v, 0))
    }

    /// The hint, its rows holding every condition and ITSTATE.
    const fn conditions(self) -> Self {
        Self {
            conditions: true,
            ..self
        }
    }
}

/// The hint of the encoding `encoding` of `instruction`: its entry of [`HINTS`] or, of the FPU's, of [`FP_HINTS`], or the
/// general values alone.
pub(crate) fn of(instruction: &str, encoding: &str) -> &'static Hint {
    const PLAIN: Hint = h("", "");
    let found = HINTS
        .iter()
        .chain(&FP_HINTS)
        .find(|h| (h.instruction, h.encoding) == (instruction, encoding));
    found.unwrap_or(&PLAIN)
}

/// The values of an operand at the bounds of its operation with the plain immediate (the field of the kind `Imm`): equal to it (a comparison's
/// Z, a subtraction's 0), one below it (the borrow), its negative (an addition's 0 and carry), and its complement (an
/// AND's 0, an EOR's ones, an addition's -1).
const AROUND_PLAIN: &[Pick] = &[
    plain,
    |f| plain(f).wrapping_sub(1),
    |f| plain(f).wrapping_neg(),
    |f| !plain(f),
];

/// The plain immediate of the word of `f`.
fn plain(f: Fields) -> u32 {
    f.of_kind(FieldKind::Imm)
}

/// The modified immediate `i:imm3:imm8`, the decoder's `T32ExpandImm` ([`ModImm::expand`]); 0 of an UNPREDICTABLE
/// constant, which no word that stands has.
fn expanded(f: Fields) -> u32 {
    ModImm::from_bits(f.of_kind(FieldKind::ModImm))
        .expand()
        .unwrap_or(0)
}

/// [`AROUND_PLAIN`]'s values around the modified immediate, [`expanded`].
const AROUND_MODIFIED: &[Pick] = &[
    expanded,
    |f| expanded(f).wrapping_sub(1),
    |f| expanded(f).wrapping_neg(),
    |f| !expanded(f),
];

/// A value whose shift by the word of `f` is `v`, as far as 32 bits hold it: the decoder's `DecodeImmShift(sh:'0',
/// imm5)` [DDI0553 rB.z §C2.4.209 p.887], an LSL or an ASR, undone.
fn unshifted(f: Fields, v: i64) -> u32 {
    let shift = ShiftType::from_bits(f.get("sh") << 1);
    let shifted = match shift.decode(ShiftAmount::from_bits(f.get("imm5"))) {
        (SRType::Asr, n) => v << n,
        (_, n) => v >> n,
    };
    u32::try_from(shifted & 0xFFFF_FFFF).unwrap_or(0)
}

/// The bound of an unsigned saturation to `sat_imm` bits, or of a signed one to `sat_imm` + 1.
fn bound(f: Fields) -> i64 {
    1i64 << f.get("sat_imm")
}

/// SSAT's operand at the bounds of a signed saturation to `sat_imm` + 1 bits: the largest and one more, the smallest and one
/// less.
const SIGNED_BOUNDS: &[Pick] = &[
    |f| unshifted(f, bound(f) - 1),
    |f| unshifted(f, bound(f)),
    |f| unshifted(f, -bound(f)),
    |f| unshifted(f, -bound(f) - 1),
];

/// USAT's at the bounds of an unsigned saturation to `sat_imm` bits: the largest and one more, 0 and one less.
const UNSIGNED_BOUNDS: &[Pick] = &[
    |f| unshifted(f, bound(f) - 1),
    |f| unshifted(f, bound(f)),
    |f| unshifted(f, 0),
    |f| unshifted(f, -1),
];

/// The halfwords `low` and `high`, each its 16 low bits.
fn halves(low: i64, high: i64) -> u32 {
    let half = |v: i64| u32::try_from(v & 0xFFFF).unwrap_or(0);
    half(high) << 16 | half(low)
}

/// SSAT16's operand: the low halfword at one bound of a signed saturation to `sat_imm` + 1 bits, the high one at the other.
const SIGNED_HALVES: &[Pick] = &[
    |f| halves(bound(f) - 1, -bound(f)),
    |f| halves(bound(f), -bound(f) - 1),
    |f| halves(-bound(f), bound(f) - 1),
    |f| halves(-bound(f) - 1, bound(f)),
];

/// USAT16's, of an unsigned saturation to `sat_imm` bits.
const UNSIGNED_HALVES: &[Pick] = &[
    |f| halves(bound(f) - 1, 0),
    |f| halves(bound(f), -1),
    |f| halves(0, bound(f) - 1),
    |f| halves(-1, bound(f)),
];

/// SMLAD's and SMLADX's products of 2^30 each, whose sum doesn't fit 32 bits but does with an Ra of -2^31: no Q [DDI0553 rB.z
/// §C2.4.188 p.854].
const CANCELLED: Corner = [
    ("Rn", 0x8000_8000),
    ("Rm", 0x8000_8000),
    ("Ra", 0x8000_0000),
];

/// The value MSR writes, without the bits the cases' special registers don't hold: CONTROL's (`SYSm` 20) FPCA and
/// SFPA, bits 2 and 3, the FPU's and the Security Extension's; the low 4 bits of BASEPRI and `BASEPRI_MAX` (17 and
/// 18), of which the cases hold 4 priority bits [DDI0553 rB.z §B3.13]; bits 1:0 of MSP and PSP (8 and 9), which the M33
/// ignores [100230 r1p0-08 §C.3 p.121].
fn msr_value(f: Fields, regs: &mut [u32; 16]) {
    let clear = match f.get("SYSm") {
        8 | 9 => 0b11,
        17 | 18 => 0b1111,
        20 => 0b1100,
        _ => 0,
    };
    regs[f.get("Rn") as usize] &= !clear;
}

/// MSR's `SYSm` with each special register, the value, and the column of the state whose value the write's effect
/// depends on [DDI0553 rB.z §C2.4.126]: SPSEL for MSP, PSP, and CONTROL, BASEPRI for BASEPRI and `BASEPRI_MAX`, the
/// masks for PRIMASK and FAULTMASK.
const MSR_WRITES: Writes = Writes {
    register: "SYSm",
    value: "Rn",
    states: &[
        (&[8, 9, 20], Column::Spsel),
        (&[17, 18], Column::Basepri),
        (&[16, 19], Column::Masks),
    ],
};

/// Every hint, in the tables' order.
#[rustfmt::skip]
static HINTS: [Hint; 112] = [
    // A PLDW of Rm 15 executes, a PLD of Rm 15 raises (pld-pldw-register.txt): the first row of the class shows a PLD's.
    h("PLD, PLDW (register)", "T1").cases(&[(Unpredictable::Preload, "preload")]),
    h("ADD (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_PLAIN),
    h("ADD (immediate)", "T2").values(IMMEDIATE).chosen("Rdn", AROUND_PLAIN),
    h("ADD (immediate)", "T3").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("ADD (immediate)", "T4").values(IMMEDIATE).chosen("Rn", AROUND_PLAIN),
    h("CMN (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("CMP (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_PLAIN),
    h("CMP (immediate)", "T2").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("MOV (immediate)", "T1").conditions(),
    h("AND (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("BIC (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("ORR (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("ORN (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("EOR (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("TST (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("TEQ (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("ADC (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("SBC (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("SUB (immediate)", "T1").values(IMMEDIATE).chosen("Rn", AROUND_PLAIN),
    h("SUB (immediate)", "T2").values(IMMEDIATE).chosen("Rdn", AROUND_PLAIN),
    h("SUB (immediate)", "T3").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("SUB (immediate)", "T4").values(IMMEDIATE).chosen("Rn", AROUND_PLAIN),
    h("RSB (immediate)", "T2").values(IMMEDIATE).chosen("Rn", AROUND_MODIFIED),
    h("MOV, MOVS (register-shifted register)", "T1").amounts("Rs"),
    h("MOV, MOVS (register-shifted register)", "T2").amounts("Rs"),
    h("UDIV", "T1").values(DIVISION),
    h("SDIV", "T1").values(DIVISION),
    h("CLZ", "T1").values(BITS),
    h("RBIT", "T1").values(BITS),
    h("REV", "T1").values(BITS),
    h("REV", "T2").values(BITS),
    h("REV16", "T1").values(BITS),
    h("REV16", "T2").values(BITS),
    h("REVSH", "T1").values(BITS),
    h("REVSH", "T2").values(BITS),
    h("UXTB", "T1").values(LANES),
    h("UXTB", "T2").values(LANES),
    h("UXTH", "T1").values(LANES),
    h("UXTH", "T2").values(LANES),
    h("SXTB", "T1").values(LANES),
    h("SXTB", "T2").values(LANES),
    h("SXTH", "T1").values(LANES),
    h("SXTH", "T2").values(LANES),
    h("SMULBB, SMULBT, SMULTB, SMULTT", "T1").values(HALVES),
    h("SMLABB, SMLABT, SMLATB, SMLATT", "T1").values(HALVES),
    h("UXTAB", "T1").values(LANES),
    h("UXTAH", "T1").values(LANES),
    h("SXTAB", "T1").values(LANES),
    h("SXTAH", "T1").values(LANES),
    h("SMULWB, SMULWT", "T1").values(HALVES),
    h("SMLAWB, SMLAWT", "T1").values(HALVES),
    h("SMUAD, SMUADX", "T1").values(HALVES),
    h("SMUSD, SMUSDX", "T1").values(HALVES),
    h("SMLAD, SMLADX", "T1").values(HALVES).corners(&[CANCELLED]),
    h("SMLSD, SMLSDX", "T1").values(HALVES),
    h("SMLALBB, SMLALBT, SMLALTB, SMLALTT", "T1").values(HALVES),
    h("SMLALD, SMLALDX", "T1").values(HALVES),
    h("SMLSLD, SMLSLDX", "T1").values(HALVES),
    h("USAD8", "T1").values(LANES),
    h("USADA8", "T1").values(LANES),
    h("SSAT16", "T1").values(BOUNDED).chosen("Rn", SIGNED_HALVES),
    h("USAT16", "T1").values(BOUNDED).chosen("Rn", UNSIGNED_HALVES),
    h("QADD", "T1").values(SATURATING),
    h("QSUB", "T1").values(SATURATING),
    h("QDADD", "T1").values(SATURATING),
    h("QDSUB", "T1").values(SATURATING),
    h("SADD8", "T1").values(LANES),
    h("SADD16", "T1").values(LANES),
    h("SSUB8", "T1").values(LANES),
    h("SSUB16", "T1").values(LANES),
    h("SASX", "T1").values(LANES),
    h("SSAX", "T1").values(LANES),
    h("QADD8", "T1").values(LANES),
    h("QADD16", "T1").values(LANES),
    h("QSUB8", "T1").values(LANES),
    h("QSUB16", "T1").values(LANES),
    h("QASX", "T1").values(LANES),
    h("QSAX", "T1").values(LANES),
    h("SHADD8", "T1").values(LANES),
    h("SHADD16", "T1").values(LANES),
    h("SHSUB8", "T1").values(LANES),
    h("SHSUB16", "T1").values(LANES),
    h("SHASX", "T1").values(LANES),
    h("SHSAX", "T1").values(LANES),
    h("UADD8", "T1").values(LANES),
    h("UADD16", "T1").values(LANES),
    h("USUB8", "T1").values(LANES),
    h("USUB16", "T1").values(LANES),
    h("UASX", "T1").values(LANES),
    h("USAX", "T1").values(LANES),
    h("UQADD8", "T1").values(LANES),
    h("UQADD16", "T1").values(LANES),
    h("UQSUB8", "T1").values(LANES),
    h("UQSUB16", "T1").values(LANES),
    h("UQASX", "T1").values(LANES),
    h("UQSAX", "T1").values(LANES),
    h("UHADD8", "T1").values(LANES),
    h("UHADD16", "T1").values(LANES),
    h("UHSUB8", "T1").values(LANES),
    h("UHSUB16", "T1").values(LANES),
    h("UHASX", "T1").values(LANES),
    h("UHSAX", "T1").values(LANES),
    h("SEL", "T1").values(LANES),
    h("PKHBT, PKHTB", "T1").values(LANES),
    h("SXTB16", "T1").values(LANES),
    h("UXTB16", "T1").values(LANES),
    h("SXTAB16", "T1").values(LANES),
    h("UXTAB16", "T1").values(LANES),
    h("SSAT", "T1").values(BOUNDED).chosen("Rn", SIGNED_BOUNDS),
    h("USAT", "T1").values(BOUNDED).chosen("Rn", UNSIGNED_BOUNDS),
    h("MSR (register)", "T1").values(STATUS).fix(msr_value).state(&[Column::Spsel, Column::Masks]).writes(&MSR_WRITES),
    h("CPS", "T1").state(&[Column::Masks]),
];

#[cfg(test)]
mod tests;
