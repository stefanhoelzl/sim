//! Unit tests of the PWR: every branch of the model (requirement tests: `tests/pwr/`, `tests/pwr_backup_reset.rs`;
//! the requirement IDs are crates/sim-periph-stm32/spec/pwr/spec.md).

use super::{MONITORS, Pwr, PwrWarning, settled};
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::time::{Stamp, Timeline};
use sim_periph::{
    Clock, Freq, InputHandle, Instant, Level, OutputHandle, Reset, SimDuration, Warning,
};

const CR3: u32 = 0x08;
const VOSR: u32 = 0x0C;
const SVMCR: u32 = 0x10;
const BDCR1: u32 = 0x20;
const DBPR: u32 = 0x28;
const SR: u32 = 0x38;
const SVMSR: u32 = 0x3C;
const PDCRI: u32 = 0x94;
const REGSEL: u32 = 1 << 1;
const FSTEN: u32 = 1 << 2;
const BOOSTRDY: u32 = 1 << 14;
const VOSRDY: u32 = 1 << 15;
const VOS: u32 = 0b11 << 16;
const BOOSTEN: u32 = 1 << 18;
const REGS: u32 = 1 << 1;
const ACTVOSRDY: u32 = 1 << 15;
const RANGE_SHIFT: u32 = 16;
/// The enables of `SVMCR` in the order of `MONITORS`: `UVMEN`, `IO2VMEN`, `AVM1EN`, `AVM2EN`, `PVDE`.
const ENABLES: [u32; 5] = [1 << 24, 1 << 25, 1 << 26, 1 << 27, 1 << 4];
/// One cycle of the 4 MHz bus clock.
const HC: SimDuration = SimDuration::from_ps(250_000);
/// Half a cycle of it.
const HALF_HC: SimDuration = SimDuration::from_ps(125_000);

/// A PWR in a harness with the handles of its ports.
struct Fx {
    h: Harness,
    clock: InputHandle<Pwr, Clock>,
    reset: InputHandle<Pwr, Reset>,
    backup_reset: InputHandle<Pwr, Reset>,
    dbp: OutputHandle<Pwr, Level>,
}

/// A fresh PWR with its bus clock at 4 MHz.
fn running() -> Fx {
    let pwr = Pwr::default();
    let (clock, reset, backup_reset, dbp) =
        (pwr.bus_clock(), pwr.reset(), pwr.backup_reset(), pwr.dbp());
    let mut h = Harness::of(pwr).unwrap();
    h.clock(&clock, Freq::hz(4_000_000).ok());
    Fx {
        h,
        clock,
        reset,
        backup_reset,
        dbp,
    }
}

impl Fx {
    fn w(&mut self, offset: u32, value: u32) {
        assert_eq!(
            self.h.access(Request::write(offset, value)),
            Reply::ok(0),
            "write {offset:#x}"
        );
    }

    fn r(&mut self, offset: u32) -> u32 {
        self.h.access(Request::read(offset)).into_result().unwrap()
    }

    /// `line` asserted for one cycle, then released.
    fn pulse(&mut self, line: &InputHandle<Pwr, Reset>) {
        self.h.drive(line, Reset::Asserted);
        self.h.advance(HC);
        self.h.drive(line, Reset::Released);
    }
}

#[test]
fn a_settled_value_holds_at_every_instant() {
    let t = Instant::from_ps;
    let value = settled((1, 1), &Stamp::default());
    assert_eq!((value.value_at(t(0)), value.value_at(t(99))), (1, 1));
}

#[test]
fn a_change_takes_effect_at_the_next_edge_and_a_pending_change_is_replaced() {
    let mut p = running();
    p.w(CR3, REGSEL);
    p.h.advance(HALF_HC);
    assert_eq!(p.r(SVMSR) & REGS, 0, "pending");
    // A second change before the first took effect starts from what the logic holds then: the pending 1 is
    // dropped, and the new change falls on the next edge of the clock.
    p.w(CR3, 0);
    p.h.advance(HALF_HC);
    assert_eq!(p.r(SVMSR) & REGS, 0, "the pending 1 is dropped");
    p.w(CR3, REGSEL);
    p.h.advance(HC);
    assert_eq!(p.r(SVMSR) & REGS, REGS);
    p.w(CR3, 0);
    assert_eq!(p.r(SVMSR) & REGS, REGS, "from the settled value");
    p.h.advance(HC);
    assert_eq!(p.r(SVMSR) & REGS, 0);
}

#[test]
fn a_change_falls_on_the_clock_as_it_ran_at_the_write() {
    // The change falls on the next edge of the clock at the write, also when the clock stops before that edge
    // and starts again later (a restart: its next edge is a full period after the switch-on).
    let mut p = running();
    p.w(CR3, REGSEL);
    p.h.advance(HALF_HC);
    p.h.clock(&p.clock, None);
    p.h.advance(HALF_HC);
    p.h.clock(&p.clock, Freq::hz(4_000_000).ok());
    assert_eq!(p.r(SVMSR) & REGS, REGS, "at the write's next edge");
}

#[test]
fn regsel_changes_regs_one_cycle_later_and_a_rewrite_changes_nothing() {
    let mut p = running();
    p.h.advance(HC);
    p.w(CR3, REGSEL);
    assert_eq!(p.r(SVMSR) & REGS, 0);
    p.h.advance(HC);
    assert_eq!(p.r(SVMSR) & REGS, REGS);
    p.w(CR3, REGSEL | FSTEN);
    assert_eq!(p.r(CR3), REGSEL | FSTEN, "both fields stored");
    p.w(CR3, 0);
    p.h.advance(HC);
    assert_eq!(p.r(SVMSR) & REGS, 0);
}

#[test]
fn vos_and_boosten_changes_settle_one_cycle_later() {
    let mut p = running();
    p.w(VOSR, VOS | BOOSTEN);
    assert_eq!(p.r(VOSR), VOS | BOOSTEN | VOSRDY);
    assert_eq!(p.r(SVMSR), ACTVOSRDY);
    p.h.advance(HC);
    assert_eq!(p.r(VOSR), VOS | BOOSTEN | VOSRDY | BOOSTRDY);
    assert_eq!(p.r(SVMSR), ACTVOSRDY | 3 << RANGE_SHIFT);
    // Neither field changes: nothing is scheduled; BOOSTEN cleared: BOOSTRDY follows.
    p.w(VOSR, VOS | BOOSTEN);
    p.w(VOSR, VOS);
    p.h.advance(HC);
    assert_eq!(p.r(VOSR), VOS | VOSRDY);
    assert_eq!(p.h.warnings(), []);
}

#[test]
fn vosrdy_and_boostrdy_ignore_writes() {
    let mut p = running();
    p.w(VOSR, BOOSTRDY);
    assert_eq!(
        p.r(VOSR),
        VOSRDY,
        "a write of 0 to VOSRDY and of 1 to BOOSTRDY"
    );
}

#[test]
fn boosten_outside_range_1_2_warns_when_it_is_set() {
    // The range of the same write counts: VOS 01 -> 10 with BOOSTEN set in one write is silent.
    let mut p = running();
    p.w(VOSR, 0b01 << RANGE_SHIFT | BOOSTEN);
    p.w(VOSR, 0b01 << RANGE_SHIFT);
    p.w(VOSR, 0b10 << RANGE_SHIFT | BOOSTEN);
    p.w(VOSR, 0b10 << RANGE_SHIFT);
    p.w(VOSR, BOOSTEN);
    assert_eq!(
        p.h.warnings(),
        [
            Warning::from(PwrWarning::BoostOutsideRange12),
            Warning::from(PwrWarning::BoostOutsideRange12)
        ]
    );
}

#[test]
fn a_monitor_enabled_warns_on_its_first_svmsr_read_only() {
    let mut p = running();
    p.w(SVMCR, ENABLES[1] | ENABLES[4]);
    assert_eq!(p.h.warnings(), []);
    assert_eq!(p.r(SVMSR), ACTVOSRDY);
    assert_eq!(p.r(SVMSR), ACTVOSRDY);
    assert_eq!(
        p.h.warnings(),
        [Warning::from(MONITORS[1]), Warning::from(MONITORS[4])]
    );
}

#[test]
fn every_monitor_warns_with_its_own_warning() {
    let mut p = running();
    p.w(SVMCR, ENABLES.iter().fold(0, |w, e| w | e));
    p.r(SVMSR);
    let want: Vec<Warning> = MONITORS.iter().map(|&m| Warning::from(m)).collect();
    assert_eq!(p.h.warnings(), want);
}

#[test]
fn dbp_follows_dbpr() {
    let mut p = running();
    assert_eq!(p.h.output(&p.dbp), Level::Low);
    p.w(DBPR, 1);
    assert_eq!(p.h.output(&p.dbp), Level::High);
    p.w(DBPR, 0);
    assert_eq!(p.h.output(&p.dbp), Level::Low);
}

#[test]
fn unmodeled_registers_store_and_warn_once_per_register() {
    let mut p = running();
    assert_eq!(p.r(SR), 0);
    p.w(SR, 7);
    p.w(PDCRI, 0xFFFF);
    assert_eq!(p.r(PDCRI), 0xFF);
    assert_eq!(
        p.h.warnings(),
        [
            Warning::Unmodeled { offset: SR },
            Warning::Unmodeled { offset: PDCRI }
        ]
    );
}

#[test]
fn a_system_reset_restores_the_registers_and_keeps_fsten_and_the_first_access_marks() {
    let mut p = running();
    p.w(CR3, REGSEL | FSTEN);
    p.w(VOSR, VOS | BOOSTEN);
    p.w(DBPR, 1);
    p.w(SR, 0);
    let reset = p.reset.clone();
    p.pulse(&reset);
    p.h.advance(HC);
    assert_eq!(p.r(CR3), FSTEN);
    assert_eq!(p.r(VOSR), VOSRDY);
    assert_eq!(p.r(DBPR), 0);
    assert_eq!(p.r(SVMSR), ACTVOSRDY);
    assert_eq!(p.r(SR), 0);
    assert_eq!(p.h.output(&p.dbp), Level::Low);
    assert_eq!(
        p.h.warnings(),
        [Warning::Unmodeled { offset: SR }],
        "the accessed unmodeled register stays marked"
    );
}

#[test]
fn a_reset_line_is_taken_1_ps_after_it_asserts_and_its_release_resets_nothing() {
    let mut p = running();
    p.w(DBPR, 1);
    p.w(BDCR1, 1);
    p.h.drive(&p.reset, Reset::Asserted);
    assert_eq!(
        p.r(DBPR),
        1,
        "the system reset is not taken in its own instant"
    );
    p.h.advance(SimDuration::from_ps(1));
    assert_eq!(
        p.r(DBPR),
        0,
        "the reset instant: 1 ps after the line asserts"
    );
    p.h.drive(&p.backup_reset, Reset::Asserted);
    assert_eq!(
        p.r(BDCR1),
        1,
        "the backup reset is not taken in its own instant"
    );
    p.h.advance(SimDuration::from_ps(1));
    assert_eq!(p.r(BDCR1), 0, "the backup reset instant");
    p.w(DBPR, 1);
    p.w(BDCR1, 1);
    p.h.drive(&p.reset, Reset::Released);
    p.h.drive(&p.backup_reset, Reset::Released);
    p.h.advance(HC);
    assert_eq!((p.r(DBPR), p.r(BDCR1)), (1, 1), "a release resets nothing");
}

#[test]
fn a_reset_of_one_kind_keeps_the_other_line_s_change_of_its_instant() {
    // The system reset line asserts in the instant of a backup reset: the backup reset doesn't rejoin it, so its
    // change is taken 1 ps later (and the other way round, above).
    let mut p = running();
    p.w(DBPR, 1);
    p.w(BDCR1, 1);
    p.h.drive(&p.backup_reset, Reset::Asserted);
    p.h.advance(SimDuration::from_ps(1));
    assert_eq!((p.r(DBPR), p.r(BDCR1)), (1, 0), "the backup reset");
    p.h.drive(&p.reset, Reset::Asserted);
    p.h.advance(SimDuration::from_ps(1));
    assert_eq!(p.r(DBPR), 0, "the system reset 1 ps later");
}

#[test]
fn a_backup_reset_keeps_a_pending_change_and_the_monitor_marks_and_a_system_reset_drops_both() {
    let mut p = running();
    p.w(SVMCR, ENABLES[0]);
    p.r(SVMSR);
    p.w(VOSR, VOS | BOOSTEN);
    p.h.advance(HALF_HC);
    let backup = p.backup_reset.clone();
    p.pulse(&backup);
    assert_eq!(
        p.r(VOSR),
        VOS | BOOSTEN | VOSRDY | BOOSTRDY,
        "the pending booster change completed"
    );
    assert_eq!(
        p.r(SVMSR),
        ACTVOSRDY | 3 << RANGE_SHIFT,
        "and the pending VOS change"
    );
    assert_eq!(
        p.h.warnings(),
        [Warning::from(MONITORS[0])],
        "the monitor stays warned"
    );

    // The system reset drops a pending change and re-arms the warning.
    p.w(CR3, REGSEL);
    p.h.advance(HALF_HC);
    let reset = p.reset.clone();
    p.pulse(&reset);
    p.w(SVMCR, ENABLES[0]);
    p.h.advance(HC);
    assert_eq!(
        p.r(SVMSR),
        ACTVOSRDY,
        "no REGS change from before the reset"
    );
    assert_eq!(
        p.h.warnings(),
        [Warning::from(MONITORS[0]), Warning::from(MONITORS[0])],
        "the monitor warns again"
    );
}
