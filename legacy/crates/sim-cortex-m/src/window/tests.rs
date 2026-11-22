//! The core's window on the core bench: the access check, the NVIC, ICTR and STIR registers, the DWT cycle
//! counter, and the unmodeled parts (unmapped policy with a warning).

use sim_periph::time::Timeline;
use sim_periph::time::check::check_timeline;
use sim_periph::{Freq, Reset, Size, Warning};

use super::*;
use crate::CortexMSpec;
use crate::core::cortex_m::tests::{Bench, PROCESSOR, System, bench};

/// The base of the core's window: the tests name its registers by their offsets.
const BASE: u32 = 0xE000_0000;

/// A U585-configured core after power-on, its reset sequence pending.
fn core() -> System {
    bench(CortexMSpec::CORTEX_M33)
}

fn read(h: &mut System, offset: u32) -> u32 {
    h.load(BASE + offset)
}

fn write(h: &mut System, offset: u32, v: u32) {
    h.store(BASE + offset, v);
}

/// A word read at `offset` with `attrs`.
fn read_as(h: &mut System, offset: u32, attrs: Attrs) -> Result<u32, BusError> {
    h.access(BASE + offset, Size::Word, None, attrs)
}

/// A word write of `v` at `offset` with `attrs`.
fn write_as(h: &mut System, offset: u32, v: u32, attrs: Attrs) -> Result<(), BusError> {
    h.access(BASE + offset, Size::Word, Some(v), attrs)
        .map(drop)
}

/// A word at `offset` through the read views only.
fn peek(h: &System, offset: u32) -> Option<u32> {
    h.peek(BASE + offset)
}

// ---------------------------------------------------------------- access check

/// The window is privileged-only, also where no register is [DDI0553 rB.z §B8.2 p.267]; the debugger
/// reaches everything.
#[test]
fn unprivileged_software_is_refused_everywhere() {
    let mut h = core();
    let user = Attrs::UNPRIVILEGED;
    for offset in [
        0x1004, 0x2000, 0xE010, 0xE100, 0xED04, 0xEDF0, 0xEF34, 0x0000,
    ] {
        assert_eq!(
            read_as(&mut h, offset, user),
            Err(BusError::Denied),
            "{offset:#X}"
        );
        assert_eq!(
            write_as(&mut h, offset, 0, user),
            Err(BusError::Denied),
            "{offset:#X}"
        );
    }
    assert!(
        h.warnings().is_empty(),
        "refused before the unmapped policy"
    );
    assert_eq!(read_as(&mut h, 0xED00, Attrs::DEBUG), Ok(0x411F_D210));
}

/// Every register of the window refuses unprivileged software, a read and a write of each, so a register the
/// access rules miss fails here; `STIR`'s write refuses while `CCR.USERSETMPEND` is clear, as after reset
/// [DDI0553 rB.z §B8.2 p.267, §D1.2.239 p.1851].
#[test]
fn every_register_refuses_unprivileged_software() {
    use sim_periph::model::{Description, ModelDef};
    let model = CortexM::builder()
        .spec(CortexMSpec::CORTEX_M33)
        .build()
        .create();
    let table =
        <<CortexM as Description>::Model as ModelDef>::REGISTERS.expect("the core has registers");
    let mut h = core();
    let user = Attrs::UNPRIVILEGED;
    let descs = (table.descs)(&model);
    // 58 registers and 10 arrays (FP_COMP 8, ISER to IABR 5 x 16, IPR 124, SHPR 3, MPU_RBAR and MPU_RLAR 4 each).
    assert_eq!(descs.len(), 58 + 223, "every element of every register");
    for desc in descs {
        let offset = desc.offset;
        assert_eq!(
            read_as(&mut h, offset, user),
            Err(BusError::Denied),
            "{}",
            desc.name
        );
        assert_eq!(
            write_as(&mut h, offset, 0, user),
            Err(BusError::Denied),
            "{}",
            desc.name
        );
    }
}

/// `STIR` is writable unprivileged when `CCR.USERSETMPEND` is set [DDI0553 rB.z §D1.2.239 p.1851].
#[test]
fn stir_opens_to_unprivileged_software_with_usersetmpend() {
    let mut h = core();
    let user = Attrs::UNPRIVILEGED;
    write(&mut h, 0xE100, 1 << 5);
    assert_eq!(write_as(&mut h, 0xEF00, 5, user), Err(BusError::Denied));
    write(&mut h, 0xED14, 0x201 | 1 << 1);
    assert_eq!(write_as(&mut h, 0xEF00, 5, user), Ok(()));
    assert_eq!(
        read_as(&mut h, 0xEF00, user),
        Err(BusError::Denied),
        "writes only"
    );
    assert_eq!(read(&mut h, 0xE200), 1 << 5, "interrupt 5 pending");
}

// ---------------------------------------------------------------- NVIC, ICTR, STIR

#[test]
fn nvic_writes_change_the_exception_state() {
    let mut h = core();
    write(&mut h, 0xE104, 0b1010);
    assert_eq!(read(&mut h, 0xE184), 0b1010, "ICER1 reads the enables");
    write(&mut h, 0xE184, 0b10);
    assert_eq!(read(&mut h, 0xE104), 0b1000);
    write(&mut h, 0xE200, 3);
    assert_eq!(read(&mut h, 0xE280), 3, "ICPR0 reads the pending bits");
    write(&mut h, 0xE280, 1);
    assert_eq!(read(&mut h, 0xE200), 2);
}

#[test]
fn nvic_priorities_and_active_bits() {
    let mut h = core();
    h.store_sized(BASE + 0xE405, Size::Byte, 0xAB);
    assert_eq!(read(&mut h, 0xE404), 0xA000, "IPR1: four implemented bits");
    write(&mut h, 0xE300, 1);
    assert_eq!(read(&mut h, 0xE300), 0, "IABR is read-only");
    assert!(h.warnings().is_empty(), "sub-word accesses are silent");
    write(&mut h, 0xE10C, u32::MAX);
    assert_eq!(read(&mut h, 0xE10C), 0x3FFF_FFFF, "lines 96..125 exist");
    write(&mut h, 0xE13C, u32::MAX);
    assert_eq!(
        read(&mut h, 0xE13C),
        0,
        "beyond the configured lines: RAZ/WI"
    );
}

#[test]
fn interrupt_lines_and_stir_pend_interrupts() {
    let mut h = core();
    h.irq(2, true);
    write(&mut h, 0xEF00, 0x27D);
    assert_eq!(read(&mut h, 0xEF00), 0, "STIR is write-only");
    assert_eq!(read(&mut h, 0xE200), 1 << 2);
    assert_eq!(
        read(&mut h, 0xE20C),
        1 << 29,
        "STIR: INTID 0x7D, the last line"
    );
    assert_eq!(read(&mut h, 0xE004), 3, "ICTR: 126 lines in 4 groups");
    write(&mut h, 0xE004, 0);
    assert_eq!(peek(&h, 0xE004), Some(3), "read-only");
    assert!(
        *h.core().reset_pending,
        "the reset sequence is still pending"
    );
}

// ---------------------------------------------------------------- DWT

fn t_ns(n: u64) -> sim_periph::Instant {
    sim_periph::Instant::from_ps(n * 1_000)
}

#[test]
fn dwt_ctrl_reports_the_configured_comparators() {
    let mut h = core();
    assert_eq!(read(&mut h, 0x1000), 0x4000_0000);
    write(&mut h, 0x1000, u32::MAX);
    assert_eq!(read(&mut h, 0x1000), 0x4000_0001, "NUMCOMP is read-only");
}

#[test]
fn cyccnt_counts_processor_cycles_when_enabled_by_trcena() {
    let mut h = core();
    h.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    write(&mut h, 0x1000, 1);
    h.advance_to(t_ns(3_000));
    assert_eq!(read(&mut h, 0x1004), 0, "TRCENA clear");
    write(&mut h, 0xEDFC, 1 << 24);
    h.advance_to(t_ns(6_000));
    assert_eq!(read(&mut h, 0x1004), 3);
    write(&mut h, 0x1004, 100);
    h.advance_to(t_ns(8_000));
    assert_eq!(read(&mut h, 0x1004), 102);
    write(&mut h, 0x1000, 0);
    h.advance_to(t_ns(10_000));
    assert_eq!(peek(&h, 0x1004), Some(102));
    h.set_reset(Reset::Asserted);
    assert_eq!(read(&mut h, 0x1004), 0);
}

/// `CYCCNT` wraps at 2^32 [DDI0553 rB.z §D1.2.59 p.1566].
#[test]
fn cyccnt_wraps_at_2_to_the_32() {
    let mut h = core();
    h.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    write(&mut h, 0xEDFC, 1 << 24);
    write(&mut h, 0x1000, 1);
    write(&mut h, 0x1004, u32::MAX - 1);
    h.advance_to(t_ns(3_000));
    assert_eq!(read(&mut h, 0x1004), 1);
}

/// `CYCCNT` is a counter on the processor clock, read by a pure read method: it keeps its count across frequency
/// changes and stands still while the clock is off.
#[test]
fn cyccnt_is_a_counter_on_the_processor_clock() {
    let mut h = core();
    assert!(
        peek(&h, 0x1004).is_some(),
        "a pure read method: a peek serves it"
    );
    h.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    write(&mut h, 0xEDFC, 1 << 24);
    write(&mut h, 0x1000, 1);
    h.advance_to(t_ns(3_500));
    h.clock(PROCESSOR, Freq::hz(2_000_000).ok());
    h.advance_to(t_ns(5_500));
    assert_eq!(read(&mut h, 0x1004), 3 + 4);
    let counter = h.core().cyccnt();
    check_timeline(&counter);
    assert_eq!(counter.value_at(t_ns(6_000)), 8);
    h.advance_to(t_ns(6_000));
    h.clock(PROCESSOR, None);
    h.advance_to(t_ns(100_000));
    assert_eq!(read(&mut h, 0x1004), 8, "off: stands still");
}

// ---------------------------------------------------------------- unmodeled parts

#[test]
fn unmodeled_parts_read_zero_with_a_warning() {
    let mut h = core();
    for offset in [
        0x0000, 0x0E00, 0x1008, 0x1020, 0x2FD0, 0xE008, 0xEDD0, 0xEFD0,
    ] {
        write(&mut h, offset, u32::MAX);
        assert_eq!(read(&mut h, offset), 0, "{offset:#X}");
    }
    let unmapped = h
        .warnings()
        .iter()
        .filter(|w| matches!(w, Warning::Unmapped { .. }))
        .count();
    assert_eq!(
        unmapped, 16,
        "ITM, DWT comparators, PIDR, ACTLR, SAU, SCS ID: one per access"
    );
}

/// A peek of `SYST_CVR` reads at the harness's instant, the instant the framework sets for it: it equals the bus
/// read at the same instant. (`SYST_CSR`'s read method clears `COUNTFLAG`, a `&mut self` method, which a peek
/// doesn't call.)
#[test]
fn a_peek_of_syst_cvr_equals_the_read_at_the_same_instant() {
    let mut h = core();
    h.clock(PROCESSOR, Freq::hz(1_000_000).ok());
    write(&mut h, 0xE014, 9);
    write(&mut h, 0xE010, 0b101);
    h.advance_to(t_ns(4_000));
    let peeked = peek(&h, 0xE018);
    assert_eq!(peeked, Some(read(&mut h, 0xE018)));
    assert_ne!(peeked, Some(9), "the count moved since the write");
}
