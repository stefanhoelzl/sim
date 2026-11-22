//! L3 requirement tests of the PWR backup domain reset input (crates/sim-periph-stm32/spec/pwr/spec.md
//! PWR-036-backup-domain-reset and PWR-037-two-resets-instant, crates/sim-periph-stm32/spec/pwr/tests.md): register
//! stimulus on a `Harness`, a fresh model at t = 0 with its bus clock at 4 MHz (`hc` = 250 ns), privileged word
//! accesses.
//! A test binary of its own.

use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::{Freq, InputHandle, Instant, Level, OutputHandle, Reset, SimDuration};
use sim_periph_stm32::pwr::Pwr;

/// `PWR_CR3` [RM0456 r7 §10.10.3 p.449]: REGSEL (bit 1), FSTEN (bit 2).
const CR3: u32 = 0x08;
const REGSEL: u32 = 1 << 1;
const FSTEN: u32 = 1 << 2;
/// `PWR_VOSR` [§10.10.4 pp.449-451]: BOOSTRDY (14), VOSRDY (15), VOS (17:16), BOOSTEN (18).
const VOSR: u32 = 0x0C;
const BOOSTRDY: u32 = 1 << 14;
const VOSRDY: u32 = 1 << 15;
const VOS_RANGE1: u32 = 0b11 << 16;
const BOOSTEN: u32 = 1 << 18;
/// `PWR_SVMCR` [§10.10.5 p.451].
const SVMCR: u32 = 0x10;
/// `PWR_BDCR1` [§10.10.9 p.456]: BREN (bit 0), MONEN (bit 4).
const BDCR1: u32 = 0x20;
const BDCR1_SET: u32 = 1 | (1 << 4);
/// `PWR_BDCR2` [§10.10.10 p.457]: VBE (bit 0), VBRS (bit 1).
const BDCR2: u32 = 0x24;
const BDCR2_SET: u32 = 0b11;
/// `PWR_DBPR.DBP` [§10.10.11 p.458].
const DBPR: u32 = 0x28;
const DBP: u32 = 1;
/// `PWR_UCPDR` [§10.10.12 p.458].
const UCPDR: u32 = 0x2C;
/// `PWR_SVMSR` [§10.10.16 pp.462-463]: REGS (bit 1), ACTVOSRDY (15), ACTVOS (17:16).
const SVMSR: u32 = 0x3C;
const REGS: u32 = 1 << 1;
const ACTVOSRDY: u32 = 1 << 15;
const ACTVOS_RANGE1: u32 = 0b11 << 16;
/// `PWR_BDSR` [§10.10.17 p.463].
const BDSR: u32 = 0x40;
/// `PWR_PUCRA` (Default-Stub storage, PWR-031-other-svd-registers) [§10.10.21].
const PUCRA: u32 = 0x50;

/// One cycle of the PWR bus clock (4 MHz) in picoseconds.
const HC_PS: u64 = 250_000;

const ID_CLEARS: &str = "PWR-036-backup-domain-reset (clears)";
const ID_KEEPS: &str = "PWR-036-backup-domain-reset (keeps)";
const ID_BOTH: &str = "PWR-037-two-resets-instant";

/// One picosecond: a reset line is taken 1 ps after it asserts (spec.md "Ports").
const PS: SimDuration = SimDuration::from_ps(1);

/// The handles of the ports the tests drive and read.
struct Ports {
    reset: InputHandle<Pwr, Reset>,
    backup_reset: InputHandle<Pwr, Reset>,
    dbp: OutputHandle<Pwr, Level>,
}

fn fresh() -> (Harness, Ports) {
    let pwr = Pwr::default();
    let clock = pwr.bus_clock();
    let ports = Ports {
        reset: pwr.reset(),
        backup_reset: pwr.backup_reset(),
        dbp: pwr.dbp(),
    };
    let Ok(mut h) = Harness::of(pwr) else {
        panic!("the harness builds")
    };
    let Ok(mhz4) = Freq::hz(4_000_000) else {
        panic!("4 MHz is a valid frequency")
    };
    h.clock(&clock, mhz4);
    (h, ports)
}

#[track_caller]
fn w(h: &mut Harness, id: &str, offset: u32, value: u32) {
    h.access(Request::write(offset, value))
        .into_result()
        .unwrap_or_else(|e| panic!("{id}: write {offset:#x} failed: {e:?}"));
}

#[track_caller]
fn is(h: &mut Harness, id: &str, offset: u32, what: &str, want: u32) {
    let got = h
        .access(Request::read(offset))
        .into_result()
        .unwrap_or_else(|e| panic!("{id}: read {offset:#x} failed: {e:?}"));
    assert_eq!(
        got,
        want,
        "{id}: {what}: read {offset:#x}: expected {want:#010x}, got {got:#010x} (t = {} ps)",
        h.now().as_ps()
    );
}

fn adv(h: &mut Harness, n: u64) {
    h.advance(SimDuration::from_ps(n * HC_PS));
}

/// The backup domain reset: `backup_reset` asserted for one `hc`, then released.
fn backup_reset(h: &mut Harness, ports: &Ports) {
    let line = &ports.backup_reset;
    h.drive(line, Reset::Asserted);
    adv(h, 1);
    h.drive(line, Reset::Released);
}

#[test]
fn pwr_036_backup_reset_clears_backup_registers() {
    let id = ID_CLEARS;
    let (mut h, ports) = fresh();
    w(&mut h, id, BDCR1, BDCR1_SET);
    is(&mut h, id, BDCR1, "precondition: BDCR1 stored", BDCR1_SET);
    backup_reset(&mut h, &ports);
    is(
        &mut h,
        id,
        BDCR1,
        "BDCR1 at its backup domain reset value",
        0,
    );
    is(&mut h, id, BDSR, "BDSR at its backup domain reset value", 0);
}

#[test]
fn pwr_036_backup_reset_keeps_the_rest() {
    let id = ID_KEEPS;
    let (mut h, ports) = fresh();
    w(&mut h, id, CR3, FSTEN | REGSEL);
    w(&mut h, id, SVMCR, 0x7F00_00F0);
    w(&mut h, id, DBPR, DBP);
    w(&mut h, id, UCPDR, 0x3);
    w(&mut h, id, BDCR2, BDCR2_SET);
    w(&mut h, id, PUCRA, 0x1);
    adv(&mut h, 2);
    let t_w = h.now();
    // VOS 4 -> 1 with the booster: its flags change at t_w + 1 hc, while `backup_reset` is asserted.
    w(&mut h, id, VOSR, BOOSTEN | VOS_RANGE1);
    h.advance_to(Instant::from_ps(t_w.as_ps() + HC_PS / 2));
    backup_reset(&mut h, &ports);
    adv(&mut h, 1);
    is(
        &mut h,
        id,
        CR3,
        "CR3 kept (REGSEL and FSTEN)",
        FSTEN | REGSEL,
    );
    is(
        &mut h,
        id,
        VOSR,
        "the pending VOS and booster change completed",
        BOOSTEN | VOS_RANGE1 | VOSRDY | BOOSTRDY,
    );
    is(
        &mut h,
        id,
        SVMSR,
        "ACTVOS, ACTVOSRDY and REGS kept",
        ACTVOS_RANGE1 | ACTVOSRDY | REGS,
    );
    is(&mut h, id, SVMCR, "SVMCR kept", 0x7F00_00F0);
    is(&mut h, id, DBPR, "DBPR kept", DBP);
    is(&mut h, id, UCPDR, "UCPDR kept", 0x3);
    is(&mut h, id, BDCR2, "BDCR2 kept", BDCR2_SET);
    is(&mut h, id, PUCRA, "PUCRA (stub storage) kept", 0x1);
    let dbp = h.history(&ports.dbp);
    let falls: Vec<Instant> = dbp
        .into_iter()
        .filter(|&(_, level): &(Instant, Level)| !level.is_high())
        .filter(|&(time, _)| time != Instant::ZERO)
        .map(|(time, _)| time)
        .collect();
    assert_eq!(falls, Vec::<Instant>::new(), "{id}: dbp does not fall");
}

/// `DBPR.DBP` and `BDCR1` set: a system reset shows in `DBPR` (PWR-012-system-reset), a backup domain reset in
/// `BDCR1`, and neither reset clears the other's register (PWR-035-system-reset-keeps, this requirement).
fn set_dbp_and_bdcr1(h: &mut Harness, id: &str) {
    w(h, id, DBPR, DBP);
    w(h, id, BDCR1, BDCR1_SET);
    is(h, id, DBPR, "precondition: DBP set", DBP);
    is(h, id, BDCR1, "precondition: BDCR1 stored", BDCR1_SET);
}

#[test]
fn pwr_037_both_resets_in_one_instant() {
    let id = ID_BOTH;
    let (mut h, ports) = fresh();
    set_dbp_and_bdcr1(&mut h, id);
    h.drive(&ports.reset, Reset::Asserted);
    h.drive(&ports.backup_reset, Reset::Asserted);
    h.advance(PS);
    is(&mut h, id, DBPR, "the system reset taken", 0);
    is(&mut h, id, BDCR1, "the backup domain reset taken", 0);
}

#[test]
fn pwr_037_system_reset_in_the_backup_reset_instant() {
    let id = ID_BOTH;
    let (mut h, ports) = fresh();
    set_dbp_and_bdcr1(&mut h, id);
    h.drive(&ports.backup_reset, Reset::Asserted);
    h.advance(PS);
    is(&mut h, id, BDCR1, "the backup domain reset taken", 0);
    is(
        &mut h,
        id,
        DBPR,
        "DBPR kept by the backup domain reset",
        DBP,
    );
    h.drive(&ports.reset, Reset::Asserted);
    h.advance(PS);
    is(&mut h, id, DBPR, "the system reset taken 1 ps later", 0);
}

#[test]
fn pwr_037_backup_reset_in_the_system_reset_instant() {
    let id = ID_BOTH;
    let (mut h, ports) = fresh();
    set_dbp_and_bdcr1(&mut h, id);
    h.drive(&ports.reset, Reset::Asserted);
    h.advance(PS);
    is(&mut h, id, DBPR, "the system reset taken", 0);
    is(
        &mut h,
        id,
        BDCR1,
        "BDCR1 kept by the system reset",
        BDCR1_SET,
    );
    h.drive(&ports.backup_reset, Reset::Asserted);
    h.advance(PS);
    is(
        &mut h,
        id,
        BDCR1,
        "the backup domain reset taken 1 ps later",
        0,
    );
}
