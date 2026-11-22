//! The MPU registers: region selection and aliases, the configured number of regions, the enable warning.

use sim_periph::{Reset, Size, Warning};

use super::*;
use crate::core::cortex_m::tests::{Bench, System, bench};
use crate::{CoreWarning, CortexM, CortexMConfig, CortexMSpec};

const TYPE: u32 = 0xED90;
const CTRL: u32 = 0xED94;
const RNR: u32 = 0xED98;
const RBAR: u32 = 0xED9C;
const RLAR: u32 = 0xEDA0;

fn mpu() -> System {
    bench(CortexMSpec::CORTEX_M33)
}

/// The word at `offset` in the core's window.
fn read(h: &mut System, offset: u32) -> u32 {
    h.load(CortexM::BASE + offset)
}

/// A word write at `offset` in the core's window.
fn write(h: &mut System, offset: u32, v: u32) {
    h.store(CortexM::BASE + offset, v);
}

/// A write of `size` at `offset` in the core's window.
fn write_sized(h: &mut System, offset: u32, size: Size, v: u32) {
    h.store_sized(CortexM::BASE + offset, size, v);
}

#[test]
fn aliases_reach_the_regions_of_the_selected_group_of_four() {
    assert_eq!(Regions::region(5, 0, 8), Some(5));
    assert_eq!(Regions::region(5, 1, 8), Some(5));
    assert_eq!(Regions::region(5, 2, 8), Some(6));
    assert_eq!(Regions::region(2, 3, 8), Some(3));
    assert_eq!(Regions::region(8, 0, 8), None, "8 regions");
    assert_eq!(Regions::region(8, 0, 16), Some(8), "16 regions");
    assert_eq!(Regions::region(0x105, 0, 8), Some(5), "REGION is [7:0]");
}

#[test]
fn writes_read_back_per_region_and_lane() {
    let mut m = Regions::default();
    let all = u32::MAX;
    m.write(
        RegionReg::Base,
        (6, 8),
        0,
        LaneWrite {
            lanes: all,
            value: 0x2000_0013,
        },
    );
    m.write(
        RegionReg::Limit,
        (4, 8),
        3,
        LaneWrite {
            lanes: all,
            value: 0x2000_FFFF,
        },
    );
    assert_eq!(m.read(RegionReg::Base, (6, 8), 0), 0x2000_0013);
    assert_eq!(m.read(RegionReg::Base, (4, 8), 2), 0x2000_0013, "alias A2");
    assert_eq!(
        m.read(RegionReg::Limit, (7, 8), 0),
        0x2000_FFEF,
        "PXN is RES0"
    );
    m.write(
        RegionReg::Limit,
        (7, 8),
        0,
        LaneWrite {
            lanes: 0xFF00,
            value: 0x0000_AB00,
        },
    );
    assert_eq!(m.read(RegionReg::Limit, (7, 8), 0), 0x2000_ABEF);
    m.write(
        RegionReg::Base,
        (9, 8),
        0,
        LaneWrite {
            lanes: all,
            value: 1,
        },
    );
    assert_eq!(m.read(RegionReg::Base, (9, 8), 0), 0, "not implemented");
    assert_eq!(m.read(RegionReg::Base, (0, 8), 0), 0);
}

#[test]
fn regions_are_reached_through_rnr_and_the_aliases() {
    let mut h = mpu();
    assert_eq!(read(&mut h, TYPE), 0x800, "MPU_TYPE: 8 regions");
    write(&mut h, RNR, 4);
    write(&mut h, RBAR, 0x2000_0001);
    write(&mut h, RLAR, 0x2000_7FFF);
    write(&mut h, RBAR + 0x10, 0x0800_0004);
    assert_eq!(read(&mut h, RBAR + 0x8), 0, "A1 with RNR 4: region 5");
    write(&mut h, RNR, 6);
    assert_eq!(read(&mut h, RBAR), 0x0800_0004, "written through A2");
    assert_eq!(read(&mut h, RLAR), 0);
    write(&mut h, RNR, 4);
    assert_eq!(read(&mut h, RLAR), 0x2000_7FEF, "PXN is RES0");
    write_sized(&mut h, RLAR + 1, Size::Byte, 0x12);
    assert_eq!(read(&mut h, RLAR), 0x2000_12EF, "byte lane");
    assert_eq!(h.peek(CortexM::BASE + RBAR), Some(0x2000_0001));
}

/// `MPU_RNR` feeds the cached `MPU_RBAR`/`MPU_RLAR` views: every bus write to it, of any size, re-selects
/// the region the views show (the CMSIS `CV_MPU` pattern: select, read back, select the next region).
#[test]
fn the_region_views_follow_every_rnr_write() {
    let mut h = mpu();
    let base = |r: u32| 0x2000_0000 | r << 8;
    for r in 0..8 {
        write(&mut h, RNR, r);
        write(&mut h, RBAR, base(r));
        write(&mut h, RLAR, base(r) | 0xE1);
    }
    for r in 0..8 {
        write(&mut h, RNR, r);
        let polled = [read(&mut h, RBAR), read(&mut h, RBAR), read(&mut h, RLAR)];
        assert_eq!(polled, [base(r), base(r), base(r) | 0xE1], "region {r}");
    }
    write_sized(&mut h, RNR, Size::Byte, 2);
    assert_eq!(read(&mut h, RBAR), base(2), "byte write");
    write_sized(&mut h, RNR, Size::Half, 5);
    assert_eq!(read(&mut h, RBAR), base(5), "halfword write");
    assert_eq!(h.peek(CortexM::BASE + RBAR + 0x8), Some(base(5)), "A1");
}

#[test]
fn regions_out_of_range_read_zero_and_reset_clears_regions() {
    let mut h = mpu();
    write(&mut h, RNR, 4);
    write(&mut h, RBAR, 0x2000_0001);
    write(&mut h, RNR, 8);
    assert_eq!(read(&mut h, RNR), 8, "RNR reads back");
    write(&mut h, RBAR, 0xFFFF_FFFF);
    assert_eq!(read(&mut h, RBAR), 0, "region 8 does not exist");
    write(&mut h, 0xEDC4, 0xAABB_CCDD);
    assert_eq!(read(&mut h, 0xEDC4), 0xAABB_CCDD, "MAIR1");
    h.set_reset(Reset::Asserted);
    write(&mut h, RNR, 4);
    assert_eq!(read(&mut h, RBAR), 0, "regions reset");
}

#[test]
fn the_region_count_is_configuration() {
    let config = CortexMConfig {
        mpu_regions: 16,
        ..CortexMSpec::CORTEX_M33.config()
    };
    let mut h = bench(CortexMSpec::new(config).unwrap());
    assert_eq!(read(&mut h, TYPE), 0x1000, "MPU_TYPE: 16 regions");
    write(&mut h, RNR, 15);
    write(&mut h, RBAR, 0x3000_0000);
    assert_eq!(read(&mut h, RBAR), 0x3000_0000);
}

#[test]
fn enabling_the_mpu_warns_once_and_reads_back() {
    let mut h = mpu();
    write(&mut h, CTRL, 0b110);
    assert!(h.warnings().is_empty(), "ENABLE clear");
    write(&mut h, CTRL, 0b111);
    write(&mut h, CTRL, 0b101);
    assert_eq!(read(&mut h, CTRL), 0b101);
    assert_eq!(h.warnings(), [Warning::from(CoreWarning::MpuNotEnforced)]);
}

const MAIR0: u32 = 0xEDC0;
const MAIR1: u32 = 0xEDC4;

/// `MPU_TYPE` is read-only: DREGION [15:8] is the region count, SEPARATE [0] reads 0 (unified), the other
/// bits are RES0 [DDI0553 rB.z §D1.2.176 p.1756].
#[test]
fn mpu_type_is_read_only_with_separate_clear() {
    let mut h = mpu();
    assert_eq!(read(&mut h, TYPE), 0x800);
    write(&mut h, TYPE, u32::MAX);
    assert_eq!(read(&mut h, TYPE), 0x800, "writes are ignored");
}

/// `MPU_CTRL` holds ENABLE, HFNMIENA and PRIVDEFENA only [DDI0553 rB.z §D1.2.168 p.1743-1744] and `MPU_RNR`
/// only REGION [7:0] [DDI0553 rB.z §D1.2.175 p.1755]: the reserved bits read zero.
#[test]
fn ctrl_and_rnr_reserved_bits_read_zero() {
    let mut h = mpu();
    write(&mut h, CTRL, u32::MAX);
    assert_eq!(read(&mut h, CTRL), 0b111);
    write(&mut h, RNR, u32::MAX);
    assert_eq!(read(&mut h, RNR), 0xFF);
}

/// `MPU_MAIR0` and `MPU_MAIR1` hold eight attribute bytes; every bit and byte lane stores
/// [DDI0553 rB.z §D1.2.169 p.1745] [DDI0553 rB.z §D1.2.170 p.1746].
#[test]
fn mair_registers_hold_every_attribute_byte() {
    let mut h = mpu();
    write(&mut h, MAIR0, 0x4433_2211);
    write(&mut h, MAIR1, 0x8877_6655);
    write_sized(&mut h, MAIR0 + 2, Size::Byte, 0xAA);
    assert_eq!(read(&mut h, MAIR0), 0x44AA_2211, "byte lane");
    assert_eq!(
        read(&mut h, MAIR1),
        0x8877_6655,
        "the other register is unchanged"
    );
}

/// Every MPU register returns to its reset value on a Warm reset: ENABLE and the other control bits 0
/// [DDI0553 rB.z §D1.2.168 p.1743], so is `RLAR.EN` [DDI0553 rB.z §D1.2.173 p.1751-1752]; the UNKNOWN ones
/// (RNR, RBAR, MAIR) read 0 (simulator choice).
#[test]
fn a_reset_returns_every_mpu_register_to_its_reset_value() {
    let mut h = mpu();
    write(&mut h, CTRL, 0b111);
    write(&mut h, RNR, 3);
    write(&mut h, RBAR, 0x2000_0000);
    write(&mut h, RLAR, 0x2000_1FE1);
    write(&mut h, MAIR0, u32::MAX);
    write(&mut h, MAIR1, u32::MAX);
    h.reset_system();
    assert_eq!(
        [CTRL, RNR, RBAR, RLAR, MAIR0, MAIR1].map(|r| read(&mut h, r)),
        [0; 6]
    );
}
