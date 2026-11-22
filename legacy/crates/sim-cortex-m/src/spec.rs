//! `CortexMSpec`: the static configuration of a Cortex-M core (specs/architecture/core-model.md,
//! core-model.md "Concepts"), validated per architecture.

use serde::{Deserialize, Serialize};

/// The architecture of a core, which decides the limits of its configuration. Each variant names the core
/// whose configuration options it validates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Arch {
    /// Armv8-M Mainline with the Main Extension, no Security Extension, as the Cortex-M33 implements it
    /// (configuration options of [100230 r1p0-08 §1.3 p.10-11]).
    V8MMainline,
}

/// The fields of a core configuration before validation (and the serialized form of a [`CortexMSpec`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CortexMConfig {
    /// The architecture (the limits of the other fields).
    pub arch: Arch,
    /// Number of external interrupt lines.
    pub irqs: u16,
    /// Implemented bits of an 8-bit priority field.
    pub priority_bits: u8,
    /// Whether the Floating-point Extension is present.
    pub fpu: bool,
    /// The `CPUID` register value.
    pub cpuid: u32,
    /// The reset value of `VTOR` (the boot address of the vector table; on the M33 a configuration input of
    /// the core, crates/sim-cortex-m/spec/ref/tzen0.md §2).
    pub vtor: u32,
    /// Number of MPU regions (`MPU_TYPE.DREGION`).
    pub mpu_regions: u8,
    /// Number of FPB instruction comparators (`FP_CTRL.NUM_CODE`).
    pub fpb_comparators: u8,
    /// Number of DWT comparators (`DWT_CTRL.NUMCOMP`).
    pub dwt_comparators: u8,
}

/// A validated core configuration.
///
/// Only constructible through [`CortexMSpec::new`] (or the presets), so every
/// `CortexMSpec` in the simulator is within the limits of its architecture. Snapshots go through
/// [`CortexMSpec::new`] as well (`try_from` its [`CortexMConfig`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "CortexMConfig", into = "CortexMConfig")]
pub struct CortexMSpec(CortexMConfig);

impl TryFrom<CortexMConfig> for CortexMSpec {
    type Error = SpecError;

    fn try_from(config: CortexMConfig) -> Result<Self, SpecError> {
        Self::new(config)
    }
}

impl From<CortexMSpec> for CortexMConfig {
    fn from(spec: CortexMSpec) -> Self {
        spec.0
    }
}

/// Why a core configuration is invalid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SpecError {
    /// The M33 implements 1 to 480 external interrupts [100230 r1p0-08 §1.3 p.11].
    #[error("{0} external interrupts: the core supports 1 to 480")]
    Irqs(u16),
    /// The M33 implements 3 to 8 priority bits [100230 r1p0-08 §1.3 p.11].
    #[error("{0} priority bits: the core supports 3 to 8")]
    PriorityBits(u8),
    /// The M33 MPU has 0, 4, 8, 12 or 16 regions [100230 r1p0-08 §1.3 p.10]; a core without MPU regions is
    /// not modeled.
    #[error("{0} MPU regions: the model supports 4, 8, 12 or 16")]
    MpuRegions(u8),
    /// The M33 with Halting debug has the reduced (4) or the full (8) set of FPB comparators
    /// [100230 r1p0-08 §1.3 p.11] (the minimal debug option has no Halting debug, which the model always has).
    #[error("{0} FPB comparators: the core supports 4 or 8")]
    FpbComparators(u8),
    /// The M33 with Halting debug has 2 or 4 DWT comparators [100230 r1p0-08 §1.3 p.11].
    #[error("{0} DWT comparators: the core supports 2 or 4")]
    DwtComparators(u8),
    /// `VTOR.TBLOFF` is bits [31:7] [DDI0553 rB.z §D1.2.272 p.1902]: the reset value must be 128-byte aligned.
    #[error("vector table at {0:#010x}: VTOR needs 128-byte alignment")]
    Vtor(u32),
}

/// The number of external interrupt lines of an M33, valid by construction: 1 to 480 [100230 r1p0-08 §1.3 p.11]
/// (the range of [`SpecError::Irqs`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IrqLines(u16);

impl IrqLines {
    /// `N` interrupt lines; a literal outside 1 to 480 does not compile.
    ///
    /// ```
    /// assert_eq!(sim_cortex_m::IrqLines::of::<126>().get(), 126);
    /// ```
    #[must_use]
    pub const fn of<const N: u16>() -> Self {
        const {
            // compile-time: the line count is a literal of the machine description, checked where it is written
            assert!(N >= 1 && N <= 480, "an M33 has 1 to 480 interrupt lines");
        }
        Self(N)
    }

    /// The number of lines.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl From<IrqLines> for u16 {
    fn from(lines: IrqLines) -> Self {
        lines.get()
    }
}

/// The implemented bits of an 8-bit priority field of an M33, valid by construction: 3 to 8 [100230 r1p0-08 §1.3
/// p.11] (the range of [`SpecError::PriorityBits`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PriorityBits(u8);

impl PriorityBits {
    /// `N` priority bits; a literal outside 3 to 8 does not compile.
    ///
    /// ```
    /// assert_eq!(sim_cortex_m::PriorityBits::of::<4>().get(), 4);
    /// ```
    #[must_use]
    pub const fn of<const N: u8>() -> Self {
        const {
            // compile-time: the bit count is a literal of the machine description, checked where it is written
            assert!(N >= 3 && N <= 8, "an M33 has 3 to 8 priority bits");
        }
        Self(N)
    }

    /// The number of bits.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl From<PriorityBits> for u8 {
    fn from(bits: PriorityBits) -> Self {
        bits.get()
    }
}

/// The boot address of the vector table (the reset value of `VTOR`), valid by construction: 128-byte aligned, as
/// `VTOR.TBLOFF` is bits [31:7] [DDI0553 rB.z §D1.2.272 p.1902] (the rule of [`SpecError::Vtor`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VectorTable(u32);

impl VectorTable {
    /// The vector table at `A`; an address that is not 128-byte aligned does not compile.
    ///
    /// ```
    /// assert_eq!(sim_cortex_m::VectorTable::of::<0x0800_0000>().addr(), 0x0800_0000);
    /// ```
    #[must_use]
    pub const fn of<const A: u32>() -> Self {
        const {
            // compile-time: the boot address is a literal of the machine description, checked where it is written
            assert!(A.trailing_zeros() >= 7, "VTOR needs 128-byte alignment");
        }
        Self(A)
    }

    /// The address.
    #[must_use]
    pub const fn addr(self) -> u32 {
        self.0
    }
}

impl From<VectorTable> for u32 {
    fn from(table: VectorTable) -> Self {
        table.addr()
    }
}

impl CortexMSpec {
    /// The Cortex-M33 as configured in the STM32U585: interrupts 0..=125 (LSECSS = 125 is the highest line
    /// on the U585; GPU2D 132/133 are SVD artifacts, crates/sim-board-stm32u585/spec/ref/inventory.md "Caveats"),
    /// 4 priority bits [SVD STM32U585 v2.1: cpu.nvicPrioBits], boot from flash at `0x0800_0000` (the default boot
    /// address, tzen0.md §2), and the fixed fields of [`CortexMSpec::m33`].
    pub const CORTEX_M33: Self = Self::m33(
        IrqLines::of::<126>(),
        PriorityBits::of::<4>(),
        VectorTable::of::<0x0800_0000>(),
    );

    /// The Cortex-M33 with `irqs` interrupt lines, `priority_bits`, and its vector table at `boot`: FPU present
    /// [SVD STM32U585 v2.1: cpu.fpuPresent], CPUID of the r1p0 TRM [100230 r1p0-08 §3.5 p.41] (UNCLEAR: the SVD
    /// says r0p1, crates/sim-cortex-m/spec/ref/system-registers.md §0), 8 MPU regions, 8 FPB and 4 DWT comparators
    /// (u585-core-config.md §5, §8). No check runs: each argument is valid by its type, and the fixed fields are
    /// within the M33's limits.
    ///
    /// ```
    /// use sim_cortex_m::{CortexMSpec, IrqLines, PriorityBits, VectorTable};
    ///
    /// let spec = CortexMSpec::m33(IrqLines::of::<32>(), PriorityBits::of::<3>(), VectorTable::of::<0>());
    /// assert_eq!((spec.irqs(), spec.priority_mask(), spec.vtor()), (32, 0xE0, 0));
    /// ```
    #[must_use]
    pub const fn m33(irqs: IrqLines, priority_bits: PriorityBits, boot: VectorTable) -> Self {
        Self(CortexMConfig {
            arch: Arch::V8MMainline,
            irqs: irqs.get(),
            priority_bits: priority_bits.get(),
            fpu: true,
            cpuid: 0x411F_D210,
            vtor: boot.addr(),
            mpu_regions: 8,
            fpb_comparators: 8,
            dwt_comparators: 4,
        })
    }

    /// The configuration `config`, checked against the limits of its architecture.
    ///
    /// # Errors
    /// The first field outside its range.
    pub const fn new(config: CortexMConfig) -> Result<Self, SpecError> {
        match config.arch {
            Arch::V8MMainline => match check_v8m_mainline(&config) {
                Ok(()) => Ok(Self(config)),
                Err(e) => Err(e),
            },
        }
    }

    /// The configuration.
    #[must_use]
    pub const fn config(&self) -> CortexMConfig {
        self.0
    }

    /// Number of external interrupt lines.
    #[must_use]
    pub const fn irqs(&self) -> u16 {
        self.0.irqs
    }

    /// Mask of the implemented bits of an 8-bit priority field; the low bits are RAZ/WI
    /// [DDI0553 rB.z §D1.2.185 p.1769].
    #[must_use]
    pub const fn priority_mask(&self) -> u8 {
        0xFF << (8 - self.0.priority_bits)
    }

    /// Whether the Floating-point Extension is present.
    #[must_use]
    pub const fn fpu(&self) -> bool {
        self.0.fpu
    }

    /// The `CPUID` register value.
    #[must_use]
    pub const fn cpuid(&self) -> u32 {
        self.0.cpuid
    }

    /// The reset value of `VTOR`.
    #[must_use]
    pub const fn vtor(&self) -> u32 {
        self.0.vtor
    }

    /// Number of MPU regions.
    #[must_use]
    pub const fn mpu_regions(&self) -> u8 {
        self.0.mpu_regions
    }

    /// Number of FPB instruction comparators.
    #[must_use]
    pub const fn fpb_comparators(&self) -> u8 {
        self.0.fpb_comparators
    }

    /// Number of DWT comparators.
    #[must_use]
    pub const fn dwt_comparators(&self) -> u8 {
        self.0.dwt_comparators
    }

    /// The identification and feature registers of this configuration.
    pub(crate) const fn features(&self) -> FeatureRegisters {
        let fpu = self.0.fpu;
        FeatureRegisters {
            pfr: [0x0000_0030, 0x0000_0200],
            dfr0: 0x0020_0000,
            afr0: 0,
            mmfr: [0x0010_1F40, 0, 0x0100_0000, 0],
            isar: [
                0x0110_1110,
                0x0221_2000,
                0x2023_2232,
                0x0111_1131,
                0x0131_0132,
                0,
            ],
            mvfr: if fpu {
                [0x1011_0021, 0x1100_0011, 0x0000_0040]
            } else {
                [0; 3]
            },
            syst_calib: 0x0000_03E8,
        }
    }
}

/// The read-only identification and feature registers of a configured core: the one source of their values, which
/// the core's read methods of these registers return (`core.rs`), so the register list holds none. The M33 values
/// without the Security Extension, DSP present, full debug [100230 r1p0-08 §3.1 p.31-33] [100230 r1p0-08 §3.2 p.34-38]
/// (crates/sim-cortex-m/spec/ref/u585-core-config.md §6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FeatureRegisters {
    /// `ID_PFR0`, `ID_PFR1`.
    pub(crate) pfr: [u32; 2],
    /// `ID_DFR0`.
    pub(crate) dfr0: u32,
    /// `ID_AFR0`: UNCLEAR, depends on CDE; the documented assumption 0 [100230 r1p0-08 §3.6 p.42].
    pub(crate) afr0: u32,
    /// `ID_MMFR0-3`.
    pub(crate) mmfr: [u32; 4],
    /// `ID_ISAR0-5`; `ID_ISAR0` without the external coprocessor interface (UNCLEAR, the documented choice).
    pub(crate) isar: [u32; 6],
    /// `MVFR0-2`: the single-precision FPU [100230 r1p0-08 §3.2 p.36]; all zero without an FPU.
    pub(crate) mvfr: [u32; 3],
    /// `SYST_CALIB`: NOREF, SKEW, TENMS are IMPLEMENTATION DEFINED [DDI0553 rB.z §D1.2.240 p.1852-1853]; the
    /// STM32U585 value is UNCLEAR (u585-core-config.md §2): the documented interim reading (a), NOREF = 0,
    /// SKEW = 0, TENMS = 1000 (STCALIB 0x3E8 [RM0456 r7 §22.2 p.912]).
    pub(crate) syst_calib: u32,
}

/// The Cortex-M33 limits of Armv8-M Mainline.
const fn check_v8m_mainline(c: &CortexMConfig) -> Result<(), SpecError> {
    if c.irqs == 0 || c.irqs > 480 {
        Err(SpecError::Irqs(c.irqs))
    } else if c.priority_bits < 3 || c.priority_bits > 8 {
        Err(SpecError::PriorityBits(c.priority_bits))
    } else if !matches!(c.mpu_regions, 4 | 8 | 12 | 16) {
        Err(SpecError::MpuRegions(c.mpu_regions))
    } else if !matches!(c.fpb_comparators, 4 | 8) {
        Err(SpecError::FpbComparators(c.fpb_comparators))
    } else if !matches!(c.dwt_comparators, 2 | 4) {
        Err(SpecError::DwtComparators(c.dwt_comparators))
    } else if c.vtor & 0x7F != 0 {
        Err(SpecError::Vtor(c.vtor))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(change: impl FnOnce(&mut CortexMConfig)) -> Result<CortexMSpec, SpecError> {
        let mut config = CortexMSpec::CORTEX_M33.config();
        change(&mut config);
        CortexMSpec::new(config)
    }

    #[test]
    fn the_m33_preset_matches_the_u585() {
        let s = CortexMSpec::CORTEX_M33;
        assert_eq!(
            (s.irqs(), s.priority_mask(), s.fpu(), s.cpuid(), s.vtor()),
            (126, 0xF0, true, 0x411F_D210, 0x0800_0000)
        );
        assert_eq!(
            (s.mpu_regions(), s.fpb_comparators(), s.dwt_comparators()),
            (8, 8, 4)
        );
        assert_eq!(CortexMSpec::new(s.config()), Ok(s));
    }

    #[test]
    fn the_bounds_of_each_range_type_build() {
        assert_eq!(
            (IrqLines::of::<1>().get(), IrqLines::of::<480>().get()),
            (1, 480)
        );
        assert_eq!(
            (PriorityBits::of::<3>().get(), PriorityBits::of::<8>().get()),
            (3, 8)
        );
        let tables = (VectorTable::of::<0>(), VectorTable::of::<0xFFFF_FF80>());
        assert_eq!((tables.0.addr(), tables.1.addr()), (0, 0xFFFF_FF80));
        let raw: (u16, u8, u32) = (
            IrqLines::of::<7>().into(),
            PriorityBits::of::<5>().into(),
            VectorTable::of::<0x80>().into(),
        );
        assert_eq!(raw, (7, 5, 0x80));
    }

    #[test]
    fn the_m33_spec_is_the_checked_spec_of_the_same_fields() {
        let bounds = [
            (
                IrqLines::of::<1>(),
                PriorityBits::of::<3>(),
                VectorTable::of::<0>(),
            ),
            (
                IrqLines::of::<480>(),
                PriorityBits::of::<8>(),
                VectorTable::of::<0xFFFF_FF80>(),
            ),
        ];
        for (irqs, bits, boot) in bounds {
            let spec = CortexMSpec::m33(irqs, bits, boot);
            assert_eq!(CortexMSpec::new(spec.config()), Ok(spec));
            let c = spec.config();
            assert_eq!(
                (c.irqs, c.priority_bits, c.vtor),
                (irqs.get(), bits.get(), boot.addr())
            );
        }
    }

    #[test]
    fn out_of_range_configurations_are_rejected() {
        let cases = [
            (with(|c| c.irqs = 0), SpecError::Irqs(0)),
            (with(|c| c.irqs = 481), SpecError::Irqs(481)),
            (with(|c| c.priority_bits = 2), SpecError::PriorityBits(2)),
            (with(|c| c.priority_bits = 9), SpecError::PriorityBits(9)),
            (with(|c| c.mpu_regions = 0), SpecError::MpuRegions(0)),
            (
                with(|c| c.fpb_comparators = 2),
                SpecError::FpbComparators(2),
            ),
            (
                with(|c| c.dwt_comparators = 1),
                SpecError::DwtComparators(1),
            ),
            (with(|c| c.vtor = 0x40), SpecError::Vtor(0x40)),
        ];
        for (spec, error) in cases {
            assert_eq!(spec, Err(error));
            assert_ne!(error.to_string(), "");
        }
        let full = with(|c| (c.irqs, c.priority_bits) = (480, 8)).map(|s| s.priority_mask());
        assert_eq!(full, Ok(0xFF));
        assert!(SpecError::Irqs(0).to_string().contains("480"));
        assert!(SpecError::Vtor(0x40).to_string().contains("0x00000040"));
    }

    #[test]
    fn snapshots_are_validated_too() {
        let json = serde_json::to_string(&CortexMSpec::CORTEX_M33).unwrap();
        let back: CortexMSpec = serde_json::from_str(&json).unwrap();
        assert_eq!(back, CortexMSpec::CORTEX_M33);
        let bad = json.replace("\"irqs\":126", "\"irqs\":0");
        let err = serde_json::from_str::<CortexMSpec>(&bad).unwrap_err();
        assert!(err.to_string().contains("1 to 480"), "{err}");
    }
}
