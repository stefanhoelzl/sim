//! Register descriptors and the per-bit access semantics of the field modes.

use super::{ReadClass, ReadValue};

/// Per-bit field-mode masks of one register. A bit of `implemented` in none of the masks is plain
/// read-write; a write-modifier mask (`w1c`, `w0c`, `w1s`, `w1t`) replaces "store the written bit".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FieldModes {
    /// Read-only: bus writes keep the old value.
    pub ro: u32,
    /// Write-only: stored, but reads return 0.
    pub wo: u32,
    /// Write 1 to clear: `old & !written`.
    pub w1c: u32,
    /// Write 0 to clear: `old & written`.
    pub w0c: u32,
    /// Write 1 to set: `old | written`.
    pub w1s: u32,
    /// Write 1 to toggle: `old ^ written`.
    pub w1t: u32,
    /// Read clears the bit (after the read value is taken).
    pub rc: u32,
    /// Read sets the bit (after the read value is taken).
    pub rs: u32,
    /// Writable once after reset; read-only from the first write on.
    pub wonce: u32,
}

impl FieldModes {
    /// No special modes: every implemented bit is plain read-write.
    pub const NONE: Self = Self {
        ro: 0,
        wo: 0,
        w1c: 0,
        w0c: 0,
        w1s: 0,
        w1t: 0,
        rc: 0,
        rs: 0,
        wonce: 0,
    };
}

/// Static description of one 32-bit register: generated from the SVD and its overrides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegDesc {
    /// Register name (SVD name after overrides).
    pub name: &'static str,
    /// Byte offset within the peripheral window (word aligned).
    pub offset: u32,
    /// Width in bits (always 32).
    pub width: u8,
    /// Reset value (only implemented bits set).
    pub reset: u32,
    /// Mask of the existing bits; the others are reserved (read 0, writes ignored).
    pub implemented: u32,
    /// Field modes.
    pub modes: FieldModes,
    /// Only read-write, read-only and reserved bits: storage is the register (the JIT may access it directly
    /// unless the model gives the register a read or write method or checks its accesses).
    /// A register with write modes, write-only or write-once bits is never plain: `RegDesc::after_write` stores a
    /// plain register's write without looking at the modes.
    pub plain: bool,
}

impl RegDesc {
    /// The base of a register block's entry, which fills in `name` and `offset`: 32 bits, reset 0, no
    /// implemented bits, no field modes, plain (`RegDesc { reset, implemented, ..RegDesc::TEMPLATE }`).
    pub const TEMPLATE: Self = Self {
        name: "",
        offset: 0,
        width: 32,
        reset: 0,
        implemented: 0,
        modes: FieldModes::NONE,
        plain: true,
    };

    /// Bits a bus read can return.
    #[must_use]
    pub const fn readable(&self) -> u32 {
        self.implemented & !self.modes.wo
    }

    /// Bits a bus write can change (before write-once locks).
    #[must_use]
    pub const fn writable(&self) -> u32 {
        self.implemented & !self.modes.ro
    }

    /// How a bus read of the register is served without attributes: storage, mutating if it has read
    /// actions (`rc`/`rs` bits).
    #[must_use]
    pub const fn storage_read_class(&self) -> ReadClass {
        ReadClass {
            value: ReadValue::Plain,
            mutates: self.modes.rc | self.modes.rs != 0,
        }
    }

    /// The bus-visible value of `stored`.
    #[must_use]
    pub const fn read_value(&self, stored: u32) -> u32 {
        stored & self.readable()
    }

    /// The stored value after a bus read of the byte lanes `lanes` (read-clear and read-set bits).
    #[must_use]
    pub const fn after_read(&self, stored: u32, lanes: u32) -> u32 {
        let lanes = lanes & self.implemented;
        (stored & !(self.modes.rc & lanes)) | (self.modes.rs & lanes)
    }

    /// The stored value after a bus write of `data` (already shifted into register position) to the byte
    /// lanes `lanes`. Bits in `locked` (write-once bits already written) keep their value.
    /// A plain register has no write modes and no write-once bits: its writable bits take the data (measured:
    /// -7 Ir per store on `s2_const_mmio` against the general formula).
    #[must_use]
    pub const fn after_write(&self, old: u32, data: u32, lanes: u32, locked: u32) -> u32 {
        if self.plain {
            let target = lanes & self.writable();
            return (old & !target) | (data & target);
        }
        let m = &self.modes;
        let target = lanes & self.writable() & !(locked & m.wonce);
        let stores = target & !(m.w1c | m.w0c | m.w1s | m.w1t);
        let new = (data & stores)
            | (old & !data & m.w1c & target)
            | (old & data & m.w0c & target)
            | ((old | data) & m.w1s & target)
            | ((old ^ data) & m.w1t & target);
        (old & !target) | new
    }

    /// The write-once locks after a bus write to the byte lanes `lanes`.
    #[must_use]
    pub const fn lock_after_write(&self, locked: u32, lanes: u32) -> u32 {
        locked | (self.modes.wonce & lanes & self.implemented)
    }
}

/// Handle of one register of a generated block, for read and write methods and model code.
///
/// It holds the register's index into the block's descriptor table and its offset. `writable` is true if any
/// instance has a bus-writable bit in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegId {
    /// Index into the block's descriptor table (a register served by read methods has one, but no storage word).
    pub index: usize,
    /// Byte offset within the peripheral window.
    pub offset: u32,
    /// Whether a bus write can change any bit (in any instance).
    pub writable: bool,
}
/// Handle of a register array of a block (`NVIC_ISER0-15`; a per-channel register such as GPDMA `CxCR`).
///
/// `len` registers at `offset + n * stride`, at the consecutive indices `first + n` of the block's descriptor
/// table. A block of per-channel register groups is one array per register, all with the group's stride. A read
/// method of an array receives the element number `n` (`#[read(ISER[n])]`), as a write method does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegArray {
    /// The index of element 0 in the block's descriptor table.
    pub first: usize,
    /// Number of elements.
    pub len: usize,
    /// Byte offset of element 0 within the peripheral window.
    pub offset: u32,
    /// Byte distance between consecutive elements.
    pub stride: u32,
    /// Whether a bus write can change any bit of any element.
    pub writable: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(implemented: u32, modes: FieldModes) -> RegDesc {
        RegDesc {
            name: "T",
            offset: 0,
            width: 32,
            reset: 0,
            implemented,
            modes,
            plain: false,
        }
    }

    const ALL: u32 = 0xFFFF_FFFF;

    /// A plain register (read-write, read-only and reserved bits) stores through the shortcut of `after_write`
    /// exactly as the field-mode formula does for the same bits.
    #[test]
    fn a_plain_write_stores_what_the_field_mode_formula_stores() {
        let modes = FieldModes {
            ro: 0x0000_FF00,
            wo: 0x0F00_0000,
            ..FieldModes::NONE
        };
        let general = desc(0x0FFF_FFFF, modes);
        let plain = RegDesc {
            plain: true,
            ..general
        };
        for (old, data, lanes) in [
            (0, ALL, ALL),
            (ALL, 0, ALL),
            (0x1234_5678, 0xFFFF_0000, 0x0000_FFFF),
            (0x0F0F_0F0F, 0xF0F0_F0F0, 0xFF00_FF00),
        ] {
            for locked in [0, ALL] {
                assert_eq!(
                    plain.after_write(old, data, lanes, locked),
                    general.after_write(old, data, lanes, locked)
                );
            }
        }
        assert_eq!(
            plain.after_write(0, ALL, ALL, 0),
            0x0FFF_00FF,
            "writable bits only"
        );
    }

    #[test]
    fn the_template_is_an_empty_plain_register() {
        let t = RegDesc::TEMPLATE;
        assert_eq!(
            (t.width, t.reset, t.readable(), t.writable()),
            (32, 0, 0, 0)
        );
        assert!(t.plain);
    }

    #[test]
    fn storage_reads_mutate_only_with_read_actions() {
        let read_set = FieldModes {
            rs: 1,
            ..FieldModes::NONE
        };
        let read_clear = FieldModes {
            rc: 1,
            ..FieldModes::NONE
        };
        let w1c = FieldModes {
            w1c: 1,
            ..FieldModes::NONE
        };
        let mutates = |modes| desc(ALL, modes).storage_read_class().mutates;
        assert!(!mutates(w1c));
        assert!(mutates(read_set));
        assert!(mutates(read_clear));
        assert_eq!(desc(ALL, w1c).storage_read_class().value, ReadValue::Plain);
    }

    #[test]
    fn plain_bits_store_the_written_value_in_the_addressed_lanes() {
        let d = desc(ALL, FieldModes::NONE);
        assert_eq!(d.after_write(0x1122_3344, 0xAABB_CCDD, ALL, 0), 0xAABB_CCDD);
        assert_eq!(
            d.after_write(0x1122_3344, 0x0000_CC00, 0xFF00, 0),
            0x1122_CC44
        );
        assert_eq!(
            d.after_write(0x1122_3344, 0xAABB_0000, 0xFFFF_0000, 0),
            0xAABB_3344
        );
    }

    #[test]
    fn reserved_and_read_only_bits_keep_their_value() {
        let d = desc(
            0x0000_FFFF,
            FieldModes {
                ro: 0x0000_00FF,
                ..FieldModes::NONE
            },
        );
        assert_eq!(d.after_write(0x0000_0012, ALL, ALL, 0), 0x0000_FF12);
        assert_eq!(d.readable(), 0x0000_FFFF);
        assert_eq!(d.writable(), 0x0000_FF00);
        assert_eq!(d.read_value(0xFFFF_FFFF), 0x0000_FFFF);
    }

    #[test]
    fn write_modifiers_combine_old_and_written_bits() {
        let modes = FieldModes {
            w1c: 0x0000_000F,
            w0c: 0x0000_00F0,
            w1s: 0x0000_0F00,
            w1t: 0x0000_F000,
            ..FieldModes::NONE
        };
        let d = desc(0x0000_FFFF, modes);
        // old: every nibble 0b1010; written: every nibble 0b0110.
        let new = d.after_write(0x0000_AAAA, 0x0000_6666, ALL, 0);
        assert_eq!(new & 0xF, 0b1000, "w1c: old & !written");
        assert_eq!((new >> 4) & 0xF, 0b0010, "w0c: old & written");
        assert_eq!((new >> 8) & 0xF, 0b1110, "w1s: old | written");
        assert_eq!((new >> 12) & 0xF, 0b1100, "w1t: old ^ written");
        assert_eq!(
            d.after_write(0x0000_AAAA, 0x0000_6666, 0xFF00, 0),
            (new & 0xFF00) | 0x00AA,
            "untouched lanes keep the old value, also for w0c"
        );
    }

    #[test]
    fn write_only_bits_are_stored_but_read_zero() {
        let d = desc(
            0x0000_00FF,
            FieldModes {
                wo: 0x0000_000F,
                ..FieldModes::NONE
            },
        );
        assert_eq!(d.after_write(0, 0x0000_00FF, ALL, 0), 0x0000_00FF);
        assert_eq!(d.read_value(0x0000_00FF), 0x0000_00F0);
    }

    #[test]
    fn read_actions_apply_to_the_read_lanes_only() {
        let d = desc(
            0x0000_FFFF,
            FieldModes {
                rc: 0x0000_0F0F,
                rs: 0x0000_F0F0,
                ..FieldModes::NONE
            },
        );
        assert_eq!(d.after_read(0x0000_0F0F, ALL), 0x0000_F0F0);
        assert_eq!(d.after_read(0x0000_0F0F, 0xFF), 0x0000_0FF0);
        assert_eq!(
            d.after_read(0, 0xFFFF_0000),
            0,
            "reserved bits never change"
        );
    }

    #[test]
    fn write_once_bits_lock_after_the_first_write() {
        let d = desc(
            0x0000_00FF,
            FieldModes {
                wonce: 0x0000_000F,
                ..FieldModes::NONE
            },
        );
        let locked = d.lock_after_write(0, ALL);
        assert_eq!(locked, 0x0000_000F);
        assert_eq!(
            d.after_write(0x0000_0005, 0x0000_00FA, ALL, locked),
            0x0000_00F5
        );
        assert_eq!(d.lock_after_write(0, 0xFF00), 0, "other lanes do not lock");
    }

    #[test]
    fn the_default_modes_are_none() {
        assert_eq!(FieldModes::default(), FieldModes::NONE);
    }
}
