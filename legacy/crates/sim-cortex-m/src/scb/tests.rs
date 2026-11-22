//! The SCB registers on the core bench: identification, the configuration registers, the exception state
//! through ICSR, SHCSR, SHPR and AIRCR, and the reset request.

use sim_isa_thumb::Trap;
use sim_periph::{Reset, Size, Warning};
use sim_types::CoreEvent;

use crate::core::cortex_m::exception::FaultStatus;
use crate::core::cortex_m::tests::{Bench, System, bench, setup};
use crate::{CortexM, CortexMConfig, CortexMSpec};

const VTOR_RESET: u32 = 0x0800_0000;

fn scb() -> System {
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
fn identification_and_fixed_registers() {
    let mut h = scb();
    assert_eq!(read(&mut h, 0xED00), 0x411F_D210, "CPUID");
    assert_eq!(
        read(&mut h, 0xED08),
        VTOR_RESET,
        "VTOR resets to the boot address"
    );
    assert_eq!(read(&mut h, 0xED8C), 0xCFF, "NSACR");
    assert_eq!(read(&mut h, 0xED14), 0x201, "CCR");
    assert_eq!(read(&mut h, 0xED0C), 0xFA05_2000, "AIRCR");
    write(&mut h, 0xED00, 0);
    write(&mut h, 0xED14, 0);
    assert_eq!(read(&mut h, 0xED14), 0x201, "RES1 bits");
    assert_eq!(h.peek(CortexM::BASE + 0xED00), Some(0x411F_D210));
}

#[test]
fn offsets_between_the_registers_are_unmapped() {
    let mut h = scb();
    assert_eq!(read(&mut h, 0xED78), 0, "unmapped");
    assert_eq!(h.warnings(), [Warning::Unmapped { offset: 0xED78 }]);
}

#[test]
fn id_registers_read_the_u585_values() {
    let mut h = scb();
    let ids = [
        (0xED40, 0x0000_0030),
        (0xED44, 0x0000_0200),
        (0xED48, 0x0020_0000),
        (0xED4C, 0),
        (0xED50, 0x0010_1F40),
        (0xED54, 0),
        (0xED58, 0x0100_0000),
        (0xED5C, 0),
        (0xED60, 0x0110_1110),
        (0xED64, 0x0221_2000),
        (0xED68, 0x2023_2232),
        (0xED6C, 0x0111_1131),
        (0xED70, 0x0131_0132),
        (0xED74, 0),
        (0xED3C, 0),
    ];
    for (offset, value) in ids {
        write(&mut h, offset, !value);
        assert_eq!(read(&mut h, offset), value, "{offset:#X}");
    }
    assert!(h.warnings().is_empty(), "all mapped");
}

#[test]
fn fp_feature_registers_and_fpdscr() {
    let mut h = scb();
    for (offset, value) in [
        (0xEF40, 0x1011_0021),
        (0xEF44, 0x1100_0011),
        (0xEF48, 0x0000_0040),
    ] {
        write(&mut h, offset, !value);
        assert_eq!(read(&mut h, offset), value, "MVFR at {offset:#X}");
    }
    write(&mut h, 0xEF3C, u32::MAX);
    assert_eq!(
        read(&mut h, 0xEF3C),
        0x07C0_0000,
        "FPDSCR keeps AHP, DN, FZ, RMode"
    );
    h.reset_system();
    assert_eq!(read(&mut h, 0xEF3C), 0, "FPDSCR resets to 0");
    assert!(h.warnings().is_empty(), "all mapped");
}

#[test]
fn icsr_and_shcsr_show_and_change_the_exception_state() {
    let mut h = scb();
    write(&mut h, 0xED04, 1 << 31 | 1 << 28 | 1 << 26);
    let icsr = 1 << 31 | 1 << 28 | 1 << 26 | 1 << 23 | 2 << 12;
    assert_eq!(read(&mut h, 0xED04), icsr, "NMI pending first, preempts");
    write(&mut h, 0xED24, 1 << 7 | 1 << 14 | 1 << 18);
    assert_eq!(
        read(&mut h, 0xED24),
        1 << 7 | 1 << 14 | 1 << 18,
        "SVCALLACT, BUSFAULTPENDED, USGFAULTENA"
    );
    assert_eq!(read(&mut h, 0xED04) >> 11 & 1, 1, "RETTOBASE: one active");
    write_sized(&mut h, 0xED26, Size::Byte, 0);
    assert_eq!(
        read(&mut h, 0xED24),
        1 << 7 | 1 << 14,
        "a byte keeps the other lanes"
    );
    assert!(h.warnings().is_empty(), "sub-word accesses are silent");
}

#[test]
fn aircr_sets_prigroup_and_requests_a_system_reset_with_its_key() {
    let mut h = scb();
    write(&mut h, 0xED0C, 0x05FA_0300);
    assert_eq!(read(&mut h, 0xED0C), 0xFA05_2300, "PRIGROUP");
    write(&mut h, 0xED0C, 0x1234_0500);
    assert_eq!(read(&mut h, 0xED0C) >> 8 & 7, 3, "no VECTKEY: ignored");
    assert_eq!(h.pulses().1, 0);
    write(&mut h, 0xED0C, 0x05FA_0004);
    assert_eq!(h.pulses().1, 1);
}

#[test]
fn shpr_holds_the_configurable_system_priorities() {
    let mut h = scb();
    write_sized(&mut h, 0xED1A, Size::Half, 0xC0D0);
    assert_eq!(
        read(&mut h, 0xED18),
        0x00D0_0000,
        "PRI_6; PRI_7 is reserved"
    );
    write(&mut h, 0xED20, u32::MAX);
    assert_eq!(
        read(&mut h, 0xED20),
        0xF0F0_00F0,
        "PRI_12, PRI_14, PRI_15; PRI_13 reserved"
    );
}

#[test]
fn the_configuration_follows_vtor_ccr_scr_and_cpacr() {
    let mut h = scb();
    write(&mut h, 0xED08, 0x2000_00FF);
    write(&mut h, 0xED10, 0xFF);
    write(&mut h, 0xED14, 0x18);
    write(&mut h, 0xED88, u32::MAX);
    let config = [0xED08, 0xED10, 0xED14, 0xED88].map(|o| read(&mut h, o));
    assert_eq!(config, [0x2000_0080, 0x16, 0x219, 0x00F0_0000]);
    h.set_reset(Reset::Asserted);
    assert_eq!(
        read(&mut h, 0xED08),
        VTOR_RESET,
        "VTOR back at the boot address"
    );
}

#[test]
fn fault_status_registers_clear_by_writing_ones() {
    let mut h = scb();
    for offset in [0xED28, 0xED2C, 0xED30] {
        write(&mut h, offset, u32::MAX);
        assert_eq!(read(&mut h, offset), 0, "{offset:#X}: software only clears");
    }
    write(&mut h, 0xED34, 0x1234);
    write(&mut h, 0xED38, 0x5678);
    assert_eq!(
        (read(&mut h, 0xED34), read(&mut h, 0xED38)),
        (0x1234, 0x5678)
    );
    assert_eq!(h.warnings(), []);
}

/// A core without an FPU shows no FP feature registers and has no CP10/CP11 (CPACR RAZ/WI); the identification
/// registers still read the M33 values (`CortexMSpec::features` is their one source).
#[test]
fn a_core_without_an_fpu_has_no_mvfr_and_a_fixed_cpacr() {
    let config = CortexMConfig {
        fpu: false,
        ..CortexMSpec::CORTEX_M33.config()
    };
    let spec = CortexMSpec::new(config).unwrap();
    let mut h = bench(spec);
    for offset in [0xEF40, 0xEF44, 0xEF48] {
        assert_eq!(read(&mut h, offset), 0, "MVFR at {offset:#X}");
    }
    write(&mut h, 0xED88, u32::MAX);
    assert_eq!(read(&mut h, 0xED88), 0, "CPACR");
    assert_eq!(read(&mut h, 0xED60), 0x0110_1110, "ID_ISAR0");
    assert_eq!(read(&mut h, 0xE01C), 0x3E8, "SYST_CALIB");
}

/// Without an FPU `FPCCR`, `FPCAR` and `FPDSCR` are RAZ/WI [DDI0553 rB.z §D1.2.99, §D1.2.100, §D1.2.102]; with
/// one `FPCCR` resets to ASPEN | LSPEN.
#[test]
fn a_core_without_an_fpu_has_raz_wi_fp_control_registers() {
    let config = CortexMConfig {
        fpu: false,
        ..CortexMSpec::CORTEX_M33.config()
    };
    let mut h = bench(CortexMSpec::new(config).unwrap());
    for offset in [0xEF34, 0xEF38, 0xEF3C] {
        assert_eq!(read(&mut h, offset), 0, "reset {offset:#X}");
        write(&mut h, offset, u32::MAX);
        assert_eq!(read(&mut h, offset), 0, "after write {offset:#X}");
    }
    let mut with_fpu = scb();
    assert_eq!(
        read(&mut with_fpu, 0xEF34),
        0xC000_0000,
        "FPCCR resets to ASPEN | LSPEN"
    );
}

/// `VTOR` resets to the configured boot address, at the build and at every reset [DDI0553 rB.z §D1.2.272
/// p.1902].
#[test]
fn the_vtor_reset_method_follows_the_spec() {
    for vtor in [VTOR_RESET, 0x0C00_0080] {
        let config = CortexMConfig {
            vtor,
            ..CortexMSpec::CORTEX_M33.config()
        };
        let mut h = bench(CortexMSpec::new(config).unwrap());
        assert_eq!(read(&mut h, 0xED08), vtor, "at the build, {vtor:#X}");
        write(&mut h, 0xED08, 0x2000_0000);
        h.reset_system();
        assert_eq!(read(&mut h, 0xED08), vtor, "at a Warm reset, {vtor:#X}");
        write(&mut h, 0xED08, 0x2000_0000);
        h.cycle_power();
        assert_eq!(read(&mut h, 0xED08), vtor, "at a Cold reset, {vtor:#X}");
    }
}

/// With an FPU a guest write reaches each `FPCCR` field: ASPEN, LSPEN, CLRONRET, UFRDY, SPLIMVIOL, MONRDY, BFRDY,
/// MMRDY, HFRDY, THREAD, USER, and LSPACT; the Security Extension bits read 0 [DDI0553 rB.z §D1.2.100
/// p.1633-1638].
#[test]
fn a_guest_fpccr_write_reaches_every_field() {
    let mut h = scb();
    write(&mut h, 0xEF34, u32::MAX);
    assert_eq!(read(&mut h, 0xEF34), 0xD000_077B, "every field set");
    write(&mut h, 0xEF34, 0);
    assert_eq!(read(&mut h, 0xEF34), 0, "every field clear");
}

/// `FPCCR` resets to ASPEN | LSPEN with an FPU, at the build and at a reset; without one it reads 0 and a write
/// leaves it 0 [DDI0553 rB.z §D1.2.100 p.1633-1638] [100230 r1p0-08 §6.3.1 p.52].
#[test]
fn fpccr_reset_with_and_without_an_fpu() {
    let mut h = scb();
    assert_eq!(read(&mut h, 0xEF34), 0xC000_0000, "at the build");
    write(&mut h, 0xEF34, 0);
    assert_eq!(read(&mut h, 0xEF34), 0, "written");
    h.reset_system();
    assert_eq!(read(&mut h, 0xEF34), 0xC000_0000, "at a Warm reset");
    let config = CortexMConfig {
        fpu: false,
        ..CortexMSpec::CORTEX_M33.config()
    };
    let mut h = bench(CortexMSpec::new(config).unwrap());
    write(&mut h, 0xEF34, u32::MAX);
    assert_eq!(read(&mut h, 0xEF34), 0, "without an FPU a write leaves 0");
    h.reset_system();
    assert_eq!(read(&mut h, 0xEF34), 0, "and so does a reset");
}

/// A byte write changes only its lane of `VTOR`, `FPCCR`, `FPCAR`, and `FP_COMP0`; the other lanes keep their
/// values (system-registers.md §1).
#[test]
fn byte_writes_keep_the_other_lanes() {
    let mut h = scb();
    let cases = [
        (0xED08, 0x2000_0080, 2, 0x12, 0x2012_0080, "VTOR"),
        (0xEF34, 0xC000_0000, 0, 0x01, 0xC000_0001, "FPCCR"),
        (0xEF38, 0x2000_1008, 1, 0x34, 0x2000_3408, "FPCAR"),
        (0x2008, 0x0800_0101, 3, 0x10, 0x1000_0101, "FP_COMP0"),
    ];
    for (offset, word, lane, byte, after, name) in cases {
        write(&mut h, offset, word);
        assert_eq!(read(&mut h, offset), word, "{name} written");
        write_sized(&mut h, offset + lane, Size::Byte, byte);
        assert_eq!(read(&mut h, offset), after, "{name} after the byte write");
    }
}

/// A fault sets a `CFSR` flag; a write of 1 clears it, a write of 0 keeps it, and so does a 1 to another flag
/// [DDI0553 rB.z §D1.2.11 p.1477].
#[test]
fn a_cfsr_flag_is_write_one_to_clear() {
    let mut sys = setup();
    sys.event(CoreEvent::Trap(Trap::Undefined));
    assert_eq!(
        read(&mut sys, 0xED28),
        1 << 16,
        "UNDEFINSTR set by the fault"
    );
    write(&mut sys, 0xED28, 0);
    assert_eq!(read(&mut sys, 0xED28), 1 << 16, "a 0 keeps it");
    write(&mut sys, 0xED28, 1 << 17);
    assert_eq!(read(&mut sys, 0xED28), 1 << 16, "a 1 to INVSTATE keeps it");
    write(&mut sys, 0xED28, 1 << 16);
    assert_eq!(read(&mut sys, 0xED28), 0, "a 1 clears it");
}

/// A core with a flag set in each of `MMFSR` (IACCVIOL), `BFSR` (STKERR), and `UFSR` (UNDEFINSTR).
fn with_a_flag_per_part() -> System {
    let mut h = scb();
    h.pe(|c| {
        c.set_iaccviol();
        c.set_fault_status(FaultStatus::StkErr);
        c.set_fault_status(FaultStatus::UndefInstr);
    });
    assert_eq!(read(&mut h, 0xED28), 1 | 1 << 12 | 1 << 16);
    h
}

/// `BFSR` is byte accessible at `0xE000_ED29` [DDI0553 rB.z §D1.2.7 p.1467]: a byte write of 0xFF clears its flags
/// only, the `MMFSR` and `UFSR` flags stay.
#[test]
fn a_bfsr_byte_write_clears_only_bfsr() {
    let mut h = with_a_flag_per_part();
    write_sized(&mut h, 0xED29, Size::Byte, 0xFF);
    assert_eq!(read(&mut h, 0xED28), 1 | 1 << 16);
}

/// `UFSR` is halfword accessible at `0xE000_ED2A` [DDI0553 rB.z §D1.2.270 p.1897]: a halfword write of 0xFFFF clears
/// its flags only, the `MMFSR` and `BFSR` flags stay.
#[test]
fn a_ufsr_halfword_write_clears_only_ufsr() {
    let mut h = with_a_flag_per_part();
    write_sized(&mut h, 0xED2A, Size::Half, 0xFFFF);
    assert_eq!(read(&mut h, 0xED28), 1 | 1 << 12);
}
