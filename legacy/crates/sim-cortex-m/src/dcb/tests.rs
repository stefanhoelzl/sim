//! The Debug Control Block registers on the core bench: `DHCSR` key and bits, `DEMCR`, the
//! Security Extension registers, resets. Transfers and debug events need the core running: debug/tests.rs.

use sim_periph::{Power, Reset, Size};
use sim_types::{CoreModel, RunMode};

use crate::CortexMSpec;
use crate::core::cortex_m::tests::{Bench, System, bench};

const DHCSR: u32 = 0xE000_EDF0;
const DCRDR: u32 = 0xE000_EDF8;
const DEMCR: u32 = 0xE000_EDFC;
const KEY: u32 = 0xA05F_0000;
const S_REGRDY: u32 = 1 << 16;
const S_RESET_ST: u32 = 1 << 25;

fn dcb() -> System {
    bench(CortexMSpec::CORTEX_M33)
}

#[test]
fn the_security_extension_registers_read_zero() {
    let mut sys = dcb();
    sys.debug_store(0xE000_EE04, u32::MAX);
    sys.debug_store(0xE000_EE08, u32::MAX);
    assert_eq!((sys.load(0xE000_EE04), sys.load(0xE000_EE08)), (0, 0));
    assert!(sys.warnings().is_empty(), "DAUTHCTRL and DSCSR exist");
}

#[test]
fn dhcsr_writes_need_the_key_and_set_the_control_bits() {
    let mut sys = dcb();
    assert_eq!(sys.load(DHCSR), S_RESET_ST | S_REGRDY, "after power-on");
    assert_eq!(sys.load(DHCSR), S_REGRDY, "S_RESET_ST cleared by the read");
    sys.debug_store(DHCSR, 0x1234_000F);
    assert_eq!(sys.load(DHCSR), S_REGRDY, "no DBGKEY");
    sys.debug_store(DHCSR, KEY | 0b1111);
    assert_eq!(
        sys.load(DHCSR),
        S_REGRDY | 0b1111,
        "C_MASKINTS, C_STEP, C_HALT, C_DEBUGEN"
    );
    assert_eq!(
        sys.core().run_mode(),
        RunMode::Stepping,
        "halts at the next exit"
    );
}

/// A `DHCSR` write whose `DBGKEY` [31:16] isn't 0xA05F changes no control field [DDI0553 rB.z §D1.2.39
/// p.1531-1532], whichever key byte differs.
#[test]
fn a_dhcsr_write_with_a_wrong_key_changes_no_field() {
    let mut sys = dcb();
    sys.debug_store(DHCSR, KEY | 0b1001);
    let set = sys.load(DHCSR) & 0b1111;
    assert_eq!(set, 0b1001, "C_MASKINTS and C_DEBUGEN with the key");
    for key in [0xA05E_0000, 0xA15F_0000] {
        sys.debug_store(DHCSR, key | 0b0110);
        assert_eq!(sys.load(DHCSR) & 0b1111, set, "{key:#X}");
        assert_eq!(sys.core().run_mode(), RunMode::Running, "{key:#X}");
    }
}

#[test]
fn demcr_configures_trace_monitor_and_vector_catch() {
    let mut sys = dcb();
    sys.store(DEMCR, u32::MAX);
    assert_eq!(
        sys.load(DEMCR),
        0x010F_07F1,
        "TRCENA, MON_REQ, MON_STEP, MON_PEND (the DebugMonitor pended), MON_EN, VC_*"
    );
    assert_eq!(sys.core().run_mode(), RunMode::Stepping, "MON_EN, MON_STEP");
    sys.store_sized(DEMCR, Size::Byte, 0x01);
    assert_eq!(
        sys.load(DEMCR) >> 17 & 1,
        1,
        "a byte write without MON_PEND leaves it"
    );
    sys.store_sized(DEMCR + 2, Size::Byte, 0);
    assert_eq!(
        sys.load(DEMCR) >> 16 & 0b111,
        0,
        "MON_PEND written 0: unpended"
    );
}

#[test]
fn warm_resets_keep_the_debugger_settings() {
    let mut sys = dcb();
    sys.debug_store(DHCSR, KEY | 0b1101);
    sys.store(DEMCR, u32::MAX);
    sys.store(DCRDR, 7);
    sys.set_reset(Reset::Asserted);
    assert_eq!(
        sys.load(DEMCR),
        0x0100_07F1,
        "TRCENA and VC_* kept, monitor bits reset"
    );
    assert_eq!(sys.load(DCRDR), 0);
    assert_eq!(
        sys.load(DHCSR),
        S_RESET_ST | S_REGRDY | 0b1101,
        "C_MASKINTS, C_STEP, C_DEBUGEN kept"
    );
    sys.set_power(Power::Off);
    sys.set_power(Power::On);
    assert_eq!(sys.load(DEMCR), 0);
    assert_eq!(sys.load(DHCSR), S_RESET_ST | S_REGRDY);
}
