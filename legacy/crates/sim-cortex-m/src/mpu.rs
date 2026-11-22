//! The MPU registers without enforcement (core-model.md "MPU"): `MPU_TYPE` with the configured number
//! of regions (8 on the U585, crates/sim-cortex-m/spec/ref/u585-core-config.md §5), the region registers as
//! storage reached through `MPU_RNR` and `MPU_RBAR`/`MPU_RLAR` and their aliases. Setting `MPU_CTRL.ENABLE` warns
//! `CoreWarning::MpuNotEnforced`, from the core's write method of the field (`core.rs`).

use serde::{Deserialize, Serialize};

use super::Model;

/// The most regions a configuration has [100230 r1p0-08 §1.3 p.10].
const MAX_REGIONS: usize = 16;
/// `MPU_RBAR`: BASE [31:5], SH [4:3], AP [2:1], XN [0] [DDI0553 rB.z §D1.2.171 p.1747-1748].
const RBAR_BITS: u32 = u32::MAX;
/// `MPU_RLAR`: LIMIT [31:5], `AttrIndx` [3:1], EN [0]; PXN [4] is RES0 before Armv8.1-M
/// [DDI0553 rB.z §D1.2.173 p.1751-1752].
pub(crate) const RLAR_BITS: u32 = 0xFFFF_FFEF;

/// Which of a region's registers an access reaches (the index into its pair of registers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RegionReg {
    /// `MPU_RBAR`.
    Base = 0,
    /// `MPU_RLAR`.
    Limit = 1,
}

impl RegionReg {
    const fn bits(self) -> u32 {
        match self {
            Self::Base => RBAR_BITS,
            Self::Limit => RLAR_BITS,
        }
    }
}

/// A bus write of a region register: the byte lanes it writes and its value there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LaneWrite {
    pub(crate) lanes: u32,
    pub(crate) value: u32,
}

/// The region registers (`MPU_RBAR`, `MPU_RLAR` per region); reset UNKNOWN [PM0264 r8 §4.5.9 Table 97
/// p.213]: 0.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Regions {
    regions: [[u32; 2]; MAX_REGIONS],
}

impl Regions {
    /// The region element `n` of `MPU_RBAR`/`MPU_RLAR` reaches with `MPU_RNR` = `rnr` on a core with `count`
    /// regions: element 0 is the register (region `RNR.REGION`), element n of 1-3 the alias An (region
    /// `RNR.REGION[7:2]:n`) [DDI0553 rB.z §D1.2.172 p.1749] [DDI0553 rB.z §D1.2.174 p.1753]. `None` for a
    /// region that is not implemented.
    fn region(rnr: u32, n: usize, count: usize) -> Option<usize> {
        let region = (rnr & 0xFF) as usize;
        let region = if n == 0 { region } else { region & !3 | n };
        (region < count).then_some(region)
    }

    /// The value of `reg` through element `n` with `MPU_RNR` = `rnr`. A region that is not implemented is
    /// CONSTRAINED UNPREDICTABLE, reads UNKNOWN [DDI0553 rB.z §B10.1 p.282-283]: 0 (simulator choice).
    fn read(&self, reg: RegionReg, (rnr, count): (u32, usize), n: usize) -> u32 {
        Self::region(rnr, n, count).map_or(0, |i| self.regions[i][reg as usize])
    }

    /// The bus write `write` of `reg` through element `n` with `MPU_RNR` = `rnr`: its lanes change. A write to a
    /// region that is not implemented makes the indirected state UNKNOWN [DDI0553 rB.z §B10.1 p.282-283]: ignored
    /// (simulator choice).
    fn write(&mut self, reg: RegionReg, (rnr, count): (u32, usize), n: usize, write: LaneWrite) {
        if let Some(i) = Self::region(rnr, n, count) {
            let word = &mut self.regions[i][reg as usize];
            *word = *word & !write.lanes | write.value & reg.bits();
        }
    }
}

impl Model {
    /// `MPU_RNR` and the configured number of regions: what selects a region.
    fn selection(&self) -> (u32, usize) {
        let count = usize::from(self.spec.mpu_regions());
        (self.mpu_rnr(), count)
    }

    /// `reg` of the region element `n` selects.
    pub(crate) fn region_register(&self, reg: RegionReg, n: usize) -> u32 {
        self.regions.read(reg, self.selection(), n)
    }

    /// The bus write `write` of `reg` of the region element `n` selects.
    pub(crate) fn region_register_written(&mut self, reg: RegionReg, n: usize, write: LaneWrite) {
        let selection = self.selection();
        self.regions.write(reg, selection, n, write);
    }
}

#[cfg(test)]
#[path = "mpu/tests.rs"]
mod tests;
