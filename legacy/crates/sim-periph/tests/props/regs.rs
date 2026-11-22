//! Register field modes: `RegDesc::after_write`/`after_read`/`read_value` against a per-bit reference.

use sim_periph::regs::{FieldModes, RegDesc};

fn desc(implemented: u32, modes: FieldModes) -> RegDesc {
    RegDesc {
        implemented,
        modes,
        plain: false,
        ..RegDesc::TEMPLATE
    }
}

/// Builds masks from one write behavior per bit: 0 rw, 1 ro, 2 wo, 3 w1c, 4 w0c, 5 w1s, 6 w1t,
/// 7 write-once; read action per bit: 0 none, 1 rc, 2 rs.
fn modes_from(write: &[u8], read: &[u8]) -> FieldModes {
    let mut m = FieldModes::NONE;
    for (bit, (&w, &r)) in write.iter().zip(read).enumerate() {
        let b = 1u32 << bit;
        match w {
            1 => m.ro |= b,
            2 => m.wo |= b,
            3 => m.w1c |= b,
            4 => m.w0c |= b,
            5 => m.w1s |= b,
            6 => m.w1t |= b,
            7 => m.wonce |= b,
            _ => {}
        }
        match r {
            1 => m.rc |= b,
            2 => m.rs |= b,
            _ => {}
        }
    }
    m
}

fn lanes_of(sel: u8) -> u32 {
    [
        0xFFFF_FFFF,
        0x0000_FFFF,
        0xFFFF_0000,
        0x0000_00FF,
        0x0000_FF00,
        0x00FF_0000,
        0xFF00_0000,
    ][usize::from(sel % 7)]
}

proptest::proptest! {
    #[test]
    fn writes_and_reads_match_a_per_bit_reference(
        write in proptest::collection::vec(0u8..8, 32),
        read in proptest::collection::vec(0u8..3, 32),
        implemented: u32, old: u32, data: u32, locked: u32, sel: u8,
    ) {
        let d = desc(implemented, modes_from(&write, &read));
        let lanes = lanes_of(sel);
        let new = d.after_write(old, data, lanes, locked);
        let after_read = d.after_read(old, lanes);
        for bit in 0..32 {
            let b = 1u32 << bit;
            let (o, w) = (old & b != 0, data & b != 0);
            let addressed = lanes & implemented & b != 0;
            let expect = if !addressed || (write[bit] == 7 && locked & b != 0) {
                o
            } else {
                match write[bit] {
                    1 => o,
                    3 => o && !w,
                    4 => o && w,
                    5 => o || w,
                    6 => o != w,
                    _ => w,
                }
            };
            proptest::prop_assert_eq!(new & b != 0, expect, "write bit {}", bit);
            let expect_read = match (addressed, read[bit]) {
                (true, 1) => false,
                (true, 2) => true,
                _ => o,
            };
            proptest::prop_assert_eq!(after_read & b != 0, expect_read, "read bit {}", bit);
        }
        proptest::prop_assert_eq!(d.read_value(old) & !implemented, 0);
        proptest::prop_assert_eq!(d.read_value(old) & d.modes.wo, 0);
    }
}
