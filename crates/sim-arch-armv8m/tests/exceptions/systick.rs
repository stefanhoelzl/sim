//! The author's tests of `SysTick` (specs/architecture/interrupts.md, "The timer on the core's cycles"): the count that
//! a program reads at each cycle, COUNTFLAG, the reload, what a write does while the count runs, the wrap's exception
//! at every boundary of a program with an `SVC`, masks, a tail chain, and a fault, and the stores that move the wrap.
//! Each scenario runs once to its halt by runs that a wrap alone ends, and once cut at every cycle, and ends alike.
//! Every expected value is worked out by hand from the rules of DDI0553 rB.z §B11.1 p.290-291 (IVHDT, RTTFT, RTLGK) and
//! §D1.2.241 p.1855, never taken from a run of the code: from a count `c` above 0 the wrap is `c` cycles on, and from a
//! count of 0, which holds the reload from the next cycle on, the reload plus one. The cycles are the test's cost
//! classes: SVC and BKPT 3, an entry 12, a return 10, BX and a taken B 3, others 1.

use super::{
    BKPT, BX_LR, CODE, FLASH, LOOP, MSP, Machine, SV_CALL, SVC, THREAD_MSP, handler, machine,
};
use sim::memory::{Transfer, Width};
use sim::time::CycleCount;
use sim::{CoreState, Translate as _};
use sim_arch_armv8m::{Armv8m, Armv8mState, Stop, SysTick};
use sim_engine::__private::stats;
use sim_test_support::allocations;

/// `SYST_CSR`, `SYST_RVR`, and `SYST_CVR` [§D1.2.241 p.1854, §D1.2.243 p.1859, §D1.2.242 p.1858].
const CSR: u32 = 0xE000_E010;
const RVR: u32 = 0xE000_E014;
const CVR: u32 = 0xE000_E018;
/// `SYST_CSR`'s bits [§D1.2.241 p.1855].
const ENABLE: u32 = 1;
const TICKINT: u32 = 1 << 1;
const CLKSOURCE: u32 = 1 << 2;
const COUNTFLAG: u32 = 1 << 16;
/// ICSR with its PENDSVSET, and the exception numbers [§D1.2.126 p.1675-1676, §B3.9 p.80].
const ICSR: u32 = 0xE000_ED04;
const PENDSVSET: u32 = 1 << 28;
const BUS_FAULT: u32 = 5;
const PEND_SV: u32 = 14;
const SYS_TICK: u32 = 15;
/// SHCSR's BUSFAULTENA [§D1.2.233 p.1836].
const BUSFAULTENA: u32 = 1 << 17;
/// An address that no target of the test chip holds.
const NOWHERE: u32 = 0x3000_0000;

const NOP: u16 = 0xBF00;
/// CPSID i and CPSIE i [§C2.4.43 p.607].
const CPSID_I: u16 = 0xB672;
const CPSIE_I: u16 = 0xB662;
/// The base register of `SysTick`'s registers in the programs, r1, and the offsets from `SYST_CSR`.
const BASE: usize = 1;
const TO_CSR: u16 = 0;
const TO_RVR: u16 = 4;
const TO_CVR: u16 = 8;

/// LDR rt, \[rn, #offset\] and STR rt, \[rn, #offset\] (T1 [§C2.4.78 p.666, §C2.4.224 p.911]).
const fn ldr(rt: u16, rn: u16, offset: u16) -> u16 {
    0x6800 | (offset / 4) << 6 | rn << 3 | rt
}
const fn str(rt: u16, rn: u16, offset: u16) -> u16 {
    0x6000 | (offset / 4) << 6 | rn << 3 | rt
}

/// The transfer of `width` at `addr`.
fn transfer(addr: u32, width: Width) -> Transfer {
    Transfer::new(addr, width).expect("an aligned access")
}

/// The store of `value` in the register `addr` by a privileged program at the run's cycle `at`: whether it asks.
fn stored(s: &mut Armv8mState, addr: u32, value: u32, at: u64) -> bool {
    let word = transfer(addr, Width::W32);
    Armv8m::write_own(s, word, value, CycleCount::new(at)).expect("a built register")
}

/// The load of the register `addr` between two runs, which changes the state as a program's.
fn load(s: &mut Armv8mState, addr: u32) -> u32 {
    Armv8m::read_own(s, transfer(addr, Width::W32), CycleCount::ZERO).expect("a built register")
}

/// What a load of the register `addr` between two runs gives, the state left as it is.
fn peek(m: &Machine, addr: u32) -> u32 {
    load(&mut m.state().clone(), addr)
}

/// `SysTick` started at a run's cycle 0 with the reload `reload` and `SYST_CSR` `csr`, its count 0, as `SysTick_Config`
/// starts it; r1 its registers' base.
fn start(s: &mut Armv8mState, reload: u32, csr: u32) {
    stored(s, RVR, reload, 0);
    stored(s, CVR, 0, 0);
    stored(s, CSR, csr | CLKSOURCE, 0);
    s.r[BASE] = CSR;
}

/// The priority of exception `n`, 4 to 15, in SHPR1 to SHPR3: byte `n - 4` [§D1.2.234 p.1844].
fn set_priority(s: &mut Armv8mState, n: u32, priority: u8) {
    let mut bytes = s.shpr[((n - 4) / 4) as usize].to_le_bytes();
    bytes[((n - 4) % 4) as usize] = priority;
    s.shpr[((n - 4) / 4) as usize] = u32::from_le_bytes(bytes);
}

/// The machine once it halts, by runs of `step` cycles at most, each of which a wrap ends too; the pc it halted at.
fn halt(m: &mut Machine, step: u64) -> u32 {
    let mut end = CoreState::Running;
    while end == CoreState::Running {
        assert!(m.cycles < 10_000, "a halt");
        end = m.run(step);
    }
    let pc = m.state().pc;
    let halted = CoreState::Stopped {
        stop: Stop::Halted,
        pc,
    };
    assert_eq!(end, halted);
    pc
}

/// The machine of `build` once it halts, by runs that a wrap alone ends and by runs cut at every cycle, which end the
/// same: the pc, the whole state, the cycles, and the memory.
fn halted(build: impl Fn() -> Machine) -> Machine {
    let (mut whole, mut cut) = (build(), build());
    let pc = halt(&mut whole, 10_000);
    assert_eq!(halt(&mut cut, 1), pc, "cut");
    assert_eq!(cut.cycles, whole.cycles, "cut");
    assert_eq!(cut.state(), whole.state(), "cut");
    assert!(
        cut.core.bus() == whole.core.bus(),
        "the memory of the cut run"
    );
    whole
}

/// The machine once `code` halts in the state that `setup` leaves at its start.
fn ran(code: &[u16], setup: impl Fn(&mut Armv8mState)) -> Machine {
    halted(|| {
        let mut m = machine(code, &[]);
        setup(m.state_mut());
        m
    })
}

/// `cycles` NOPs, then `code`.
fn after(cycles: usize, code: &[u16]) -> Vec<u16> {
    [&vec![NOP; cycles][..], code].concat()
}

// ---- the count ----

/// What loads that start at the cycles 0, 1, 2, and so on read, the count started at cycle 0 with the reload `reload`:
/// the count, and COUNTFLAG that a load at the same cycle finds, no load before it.
fn counts(reload: u32, cycles: usize) -> (Vec<u32>, Vec<bool>) {
    let read = |offset, t| {
        let code = after(t, &[ldr(5, 1, offset), BKPT]);
        ran(&code, |s| start(s, reload, ENABLE)).state().r[5]
    };
    let count = (0..cycles).map(|t| read(TO_CVR, t)).collect();
    let flags = (0..cycles).map(|t| read(TO_CSR, t)).map(|csr| {
        assert_eq!(csr & !COUNTFLAG, CLKSOURCE | ENABLE);
        csr & COUNTFLAG != 0
    });
    (count, flags.collect())
}

/// The count falls by one a cycle, from the reload in the cycle after a count of 0, and COUNTFLAG is set by the cycle
/// that takes it from 1 to 0 and not before [IVHDT; §D1.2.241 p.1855]: a period is the reload plus one.
#[test]
fn a_load_reads_the_count_of_its_cycle_and_countflag_from_the_wrap_on() {
    let (count, flag) = counts(5, 14);
    assert_eq!(count, [0, 5, 4, 3, 2, 1, 0, 5, 4, 3, 2, 1, 0, 5]);
    assert_eq!(flag, [&[false; 6][..], &[true; 8]].concat());
}

/// The shortest periods: a reload of 1 counts 0, 1, 0, and one of 2 counts 0, 2, 1, 0.
#[test]
fn reloads_of_1_and_2_count_periods_of_2_and_3_cycles() {
    let (count, flag) = counts(1, 6);
    assert_eq!(count, [0, 1, 0, 1, 0, 1]);
    assert_eq!(flag, [false, false, true, true, true, true]);
    let (count, flag) = counts(2, 7);
    assert_eq!(count, [0, 2, 1, 0, 2, 1, 0]);
    assert_eq!(flag, [false, false, false, true, true, true, true]);
}

/// `SYST_RVR` and the count hold 24 bits [§D1.2.243 p.1859, §D1.2.242 p.1858]: the longest reload is read whole one
/// cycle after the start, and its wrap is 2^24 cycles on.
#[test]
fn the_longest_reload_counts_24_bits() {
    let m = ran(&[NOP, ldr(5, 1, TO_CVR), ldr(6, 1, TO_RVR), BKPT], |s| {
        start(s, u32::MAX, ENABLE);
    });
    assert_eq!((m.state().r[5], m.state().r[6]), (0xFF_FFFF, 0xFF_FFFF));
    let mut m = machine(&[LOOP], &[]);
    start(m.state_mut(), u32::MAX, ENABLE);
    assert_eq!(Armv8m::event(m.core.arch()), Some(CycleCount::new(1 << 24)));
}

/// A load of `SYST_CSR` that returns COUNTFLAG clears it [§D1.2.241 p.1855], a byte's and a halfword's at any lane too,
/// as the board does (specs/planned/interrupts/spikes/board-programs.md at f1260dc14, "The options and the
/// accesses"); the next wrap sets it again.
#[test]
fn a_load_of_syst_csr_clears_countflag() {
    let set = CLKSOURCE | ENABLE | COUNTFLAG;
    // The wraps are at the cycles 4 and 8, the loads at 4, 5, 6, 7, and 8.
    let loads = [5, 6, 7, 2, 3].map(|rt| ldr(rt, 1, TO_CSR));
    let m = ran(&after(4, &[&loads[..], &[BKPT]].concat()), |s| {
        start(s, 3, ENABLE);
    });
    let r = m.state().r;
    let clear = set & !COUNTFLAG;
    assert_eq!(
        [r[5], r[6], r[7], r[2], r[3]],
        [set, clear, clear, clear, set]
    );
    for (width, bytes) in [(Width::W8, 1), (Width::W16, 2)] {
        for lane in (0..4).step_by(bytes) {
            let mut m = machine(&[LOOP], &[]);
            let s = m.state_mut();
            start(s, 3, ENABLE);
            Armv8m::spent(m.core.arch_mut(), CycleCount::new(4));
            let s = m.state_mut();
            let narrow = transfer(CSR + lane, width);
            let mask = u32::MAX >> (32 - 8 * width.bytes());
            let read = Armv8m::read_own(s, narrow, CycleCount::ZERO);
            assert_eq!(read, Some(set >> (8 * lane) & mask), "{lane} {width:?}");
            assert_eq!(load(s, CSR), clear, "{lane} {width:?}");
        }
    }
}

/// Each load of an instruction with several reads the count at the instruction's start, whatever its position: LDMIA
/// r1!, {r2} and LDM r1, {r2, r3} and {r2, r3, r4}, and LDRD, with the last register `SYST_CVR`. At cycle 3 of a reload
/// of 9 the count is 7.
#[test]
fn each_position_of_a_load_of_several_reads_the_count_of_the_instruction_s_start() {
    for (code, base, rt) in [
        (&[0xC904][..], CVR, 2),
        (&[0xE891, 0x000C], RVR, 3),
        (&[0xE891, 0x001C], CSR, 4),
        (&[0xE9D1, 0x2300], RVR, 3), // LDRD r2, r3, [r1]
    ] {
        let m = ran(&after(3, &[code, &[BKPT]].concat()), |s| {
            start(s, 9, ENABLE);
            s.r[BASE] = base;
        });
        assert_eq!(m.state().r[rt], 7, "{code:x?}");
    }
}

/// The count from cycle 0 to `cycles` and the reload `reload` started then, STR r2, \[r1, #offset\] with `value` at
/// cycle 3 among them: what a load at each cycle from 4 on reads.
fn counts_after(
    (offset, value): (u16, u32),
    reload: u32,
    cycles: core::ops::Range<usize>,
) -> Vec<u32> {
    let read = |t: usize| {
        let mut code = after(3, &[str(2, 1, offset)]);
        code.extend(after(t - 4, &[ldr(5, 1, TO_CVR), BKPT]));
        let m = ran(&code, |s| {
            start(s, reload, ENABLE);
            s.r[2] = value;
        });
        m.state().r[5]
    };
    cycles.map(read).collect()
}

/// A new reload other than 0 while the count runs leaves the count, and counts from the next wrap on [IVHDT]: the count
/// of 9 goes on to its wrap at cycle 10, then come 4, 3, 2, 1, 0. The board couldn't record it.
#[test]
fn a_new_reload_counts_from_the_next_wrap_on() {
    let count = counts_after((TO_RVR, 4), 9, 4..17);
    assert_eq!(count, [6, 5, 4, 3, 2, 1, 0, 4, 3, 2, 1, 0, 4]);
}

/// A reload of 0 while the count runs lets the period end, and the count then stands at 0 [RTLGK]: one wrap, at cycle
/// 6, and COUNTFLAG isn't set again.
#[test]
fn a_reload_of_0_ends_the_period_and_then_the_count_stands() {
    let count = counts_after((TO_RVR, 0), 5, 4..12);
    assert_eq!(count, [2, 1, 0, 0, 0, 0, 0, 0]);
    let mut m = machine(&[NOP, str(2, 1, TO_RVR), LOOP], &[]);
    start(m.state_mut(), 5, ENABLE | TICKINT);
    m.state_mut().primask = 1;
    assert_eq!(m.run(6), CoreState::Running);
    // NOP and STR 1 each, then `B .` of 3 cycles: the first boundary at or after cycle 6 is 8.
    assert_eq!(m.cycles, 8);
    assert_eq!(m.state().pending, 1 << SYS_TICK);
    m.state_mut().pending = 0;
    assert_ne!(load(m.state_mut(), CSR) & COUNTFLAG, 0);
    assert_eq!(m.run(1_000), CoreState::Running);
    assert_eq!((m.state().pending, peek(&m, CSR) & COUNTFLAG), (0, 0));
    assert_eq!((peek(&m, CVR), Armv8m::event(m.core.arch())), (0, None));
}

/// A write of any value to `SYST_CVR` clears the count and COUNTFLAG and pends nothing [RTTFT, IVHDT]: at cycle 3 of a
/// reload of 5 the count is 0, and the next period starts there, its wrap at cycle 9.
#[test]
fn a_write_of_syst_cvr_clears_the_count_and_starts_a_period() {
    let count = counts_after((TO_CVR, 0xFF_FFFF), 5, 4..11);
    assert_eq!(count, [5, 4, 3, 2, 1, 0, 5]);
    // The wrap at cycle 6 sets COUNTFLAG, the write at 7 clears it, and the load at 8 finds none.
    let code = after(7, &[str(2, 1, TO_CVR), ldr(5, 1, TO_CSR), BKPT]);
    let m = ran(&code, |s| start(s, 5, ENABLE));
    assert_eq!(m.state().r[5], CLKSOURCE | ENABLE);
    let code = after(2, &[str(2, 1, TO_CVR), BKPT]);
    let m = ran(&code, |s| start(s, 200, ENABLE | TICKINT));
    assert_eq!((m.state().pending, m.state().ipsr), (0, 0));
}

/// ENABLE 0 stops the count at its value, and ENABLE 1 goes on from it [IVHDT]: stopped at cycle 3 of a reload of 9 the
/// count is 7, through any wait; enabled again at the cycle `e`, a load `k` cycles later reads 7 less `k`, and the
/// wrap comes 7 cycles on. The board couldn't record it.
#[test]
fn a_stopped_count_stands_and_goes_on_from_its_value() {
    for wait in [0, 1, 9, 40] {
        let mut code = after(3, &[str(2, 1, TO_CSR)]);
        code.extend(after(wait, &[ldr(5, 1, TO_CVR), str(3, 1, TO_CSR)]));
        code.extend([NOP, ldr(6, 1, TO_CVR), ldr(4, 1, TO_CSR)]);
        code.extend(after(3, &[ldr(7, 1, TO_CSR), BKPT]));
        let m = ran(&code, |s| {
            start(s, 9, ENABLE);
            (s.r[2], s.r[3]) = (CLKSOURCE, CLKSOURCE | ENABLE);
        });
        let r = m.state().r;
        // Enabled at e: NOP e + 1, the count's load e + 2, the flag's e + 3 and e + 7.
        assert_eq!((r[5], r[6]), (7, 5), "{wait}");
        assert_eq!((r[4] & COUNTFLAG, r[7] & COUNTFLAG), (0, COUNTFLAG));
    }
}

/// A store of ENABLE 1 while it is set changes nothing of the count.
#[test]
fn a_store_that_leaves_enable_set_leaves_the_count() {
    let csr = CLKSOURCE | ENABLE;
    let count = counts_after((TO_CSR, csr), 5, 4..11);
    assert_eq!(count, [2, 1, 0, 5, 4, 3, 2]);
}

/// A run that ends exactly at the wrap's cycle: the count is 0 there and COUNTFLAG set, and the next wrap is the reload
/// plus one on.
#[test]
fn a_run_that_ends_at_the_wrap_leaves_a_count_of_0_and_a_whole_period() {
    let mut m = machine(&[NOP; 40], &[]);
    start(m.state_mut(), 5, ENABLE);
    m.run(5);
    assert_eq!((peek(&m, CVR), peek(&m, CSR) & COUNTFLAG), (1, 0));
    m.run(1);
    assert_eq!((peek(&m, CVR), peek(&m, CSR) & COUNTFLAG), (0, COUNTFLAG));
    assert_eq!(Armv8m::event(m.core.arch()), Some(CycleCount::new(6)));
    load(m.state_mut(), CSR);
    m.run(5);
    assert_eq!((peek(&m, CVR), peek(&m, CSR) & COUNTFLAG), (1, 0));
    m.run(1);
    assert_eq!((peek(&m, CVR), peek(&m, CSR) & COUNTFLAG), (0, COUNTFLAG));
}

/// Several wraps inside one instruction leave one pending bit [§B3.10 p.84], and the count goes on by the period: an
/// `SVC`'s entry of 12 cycles holds six wraps of a reload of 1. The exception, below `SVCall`, stays pending.
#[test]
fn wraps_inside_one_instruction_pend_once_and_keep_the_period() {
    // SVC 3, the entry 12, and the handler's BKPT 3: the count at cycle 18, by the period, the reload plus one: 0 where
    // it divides 18, else the period less the rest.
    for (reload, count) in [(1, 0), (2, 0), (3, 2), (4, 2), (6, 3), (13, 10), (14, 12)] {
        let m = ran(&[SVC], |s| {
            start(s, reload, ENABLE | TICKINT);
            set_priority(s, SYS_TICK, 0x80);
            set_priority(s, SV_CALL, 0x40);
        });
        assert_eq!((peek(&m, CVR), m.cycles), (count, 18), "{reload}");
        assert_eq!(m.state().pending, 1 << SYS_TICK, "{reload}");
    }
}

/// The run's cycle of the start of a count is kept whole, also far into a run: a count started at cycle 2^40 has its
/// wrap the reload plus one cycles on.
#[test]
fn a_count_started_late_in_a_run_has_its_wrap_there() {
    let mut m = machine(&[LOOP], &[]);
    let s = m.state_mut();
    let late = 1 << 40;
    stored(s, RVR, 9, late);
    assert!(stored(s, CSR, CLKSOURCE | ENABLE, late));
    let count = |s: &mut Armv8mState, at| {
        Armv8m::read_own(s, transfer(CVR, Width::W32), CycleCount::new(at))
    };
    assert_eq!(count(s, late + 1), Some(9));
    let event = Armv8m::event(m.core.arch());
    assert_eq!(event, Some(CycleCount::new(late + 10)));
}

/// The count stands while the core is halted in Debug state [RQSKV]: a halted core runs nothing, and after the resume
/// the count goes on from its value. NOP 1 and the BKPT 3: the load after the resume is 4 cycles from the start.
#[test]
fn the_count_stands_while_the_core_is_halted() {
    let mut m = machine(&[NOP, BKPT, ldr(5, 1, TO_CVR), BKPT], &[]);
    start(m.state_mut(), 9, ENABLE | TICKINT);
    assert_eq!(m.halt(), CODE + 2);
    let halted = *m.state();
    for _ in 0..3 {
        assert_eq!(m.halt(), CODE + 2, "the same stop");
    }
    assert_eq!((*m.state(), m.cycles), (halted, 4));
    m.core.resume(CODE + 4);
    assert_eq!(m.halt(), CODE + 6);
    assert_eq!((m.state().r[5], m.cycles), (6, 8));
}

// ---- the wrap's boundary ----

/// The exception is taken at the first instruction boundary at or after the wrap's cycle [§B11.1 p.291, §B3.18 p.105]:
/// of NOPs, the one at the cycle itself, the reload plus one; the entry's frame has its address.
#[test]
fn the_wrap_s_exception_is_entered_at_the_wrap_s_cycle() {
    for reload in [1, 2, 5, 9] {
        let m = ran(&[NOP; 30], |s| start(s, reload, ENABLE | TICKINT));
        assert_eq!(m.state().pc, handler(SYS_TICK));
        let wrap = u64::from(reload) + 1;
        assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2 * (reload + 1));
        assert_eq!(m.cycles, wrap + 12 + 3, "{reload}");
        assert_eq!((m.state().ipsr, m.state().lr), (SYS_TICK, THREAD_MSP));
    }
}

/// With TICKINT 0 the wrap sets COUNTFLAG and pends nothing [§D1.2.241 p.1855].
#[test]
fn a_wrap_with_tickint_0_pends_nothing() {
    let m = ran(&after(20, &[BKPT]), |s| start(s, 5, ENABLE));
    assert_eq!((m.state().pc, m.state().pending), (CODE + 40, 0));
    assert_eq!(peek(&m, CSR), COUNTFLAG | CLKSOURCE | ENABLE);
}

/// `SYST_CSR`'s store that stops the timer, of r0, which holds 0, and BX LR: `SysTick`'s handler of the programs below.
const STOPS: [u16; 2] = [str(0, 1, TO_CSR), BX_LR];

/// A state without the count: `SysTick` off, its reload, its count, and COUNTFLAG 0.
fn without_the_count(m: &Machine) -> Armv8mState {
    let mut s = *m.state();
    // The registers take a program's accesses in Thread mode or a handler alone, and none in an exception's entry.
    (s.control, s.exception) = (0, 0);
    for addr in [CSR, RVR, CVR] {
        stored(&mut s, addr, 0, 0);
    }
    (s.control, s.exception) = (m.state().control, m.state().exception);
    s
}

/// The machine of `build` with one wrap of `SysTick`, at each of `cycles` until it halts before the wrap: each ends as
/// the machine without the timer whose exception 15 pends through the state's seam at the first boundary at or after
/// that cycle, which the tests of an exception that pends between two runs hold. The return addresses of `SysTick`'s
/// frames, one per wrap.
fn wraps_everywhere(cycles: core::ops::Range<u64>, build: impl Fn() -> Machine) -> Vec<u32> {
    let mut taken = Vec::new();
    for wrap in cycles {
        let mut seam = build();
        if seam.run(wrap) != CoreState::Running {
            break;
        }
        seam.state_mut().pending |= 1 << SYS_TICK;
        let pc = seam.halt();
        let timed = halted(|| {
            let mut m = build();
            // The count is the wrap's cycle at the start, and a reload of 0 lets it wrap once.
            let count = u32::try_from(wrap).expect("a short program");
            start(m.state_mut(), count, ENABLE | TICKINT);
            m.core.arch_mut().spent(CycleCount::new(1));
            stored(m.state_mut(), RVR, 0, 0);
            m
        });
        assert_eq!((timed.state().pc, timed.cycles), (pc, seam.cycles));
        assert_eq!(without_the_count(&timed), without_the_count(&seam));
        assert!(timed.core.bus() == seam.core.bus(), "{wrap}: the memory");
        taken.push(timed.state().r[4]);
    }
    taken
}

/// The machine of `code` with the handlers of a program whose `SysTick` handler logs its frame's return address in r4
/// and stops the timer: LDR r4, \[sp, #0x18\]; `SVCall` at 0x40, `PendSV` at 0x60, `BusFault` at 0x50 with a handler
/// that halts, and `SysTick` at `priority`. r1 `SysTick`'s registers, r2 PENDSVSET, r3 ICSR, r7 an address of no
/// target.
fn program(code: &[u16], priority: u8) -> Machine {
    let sys_tick = [&[0x9C06][..], &STOPS].concat();
    let handlers: [(u32, &[u16]); 3] = [
        (SV_CALL, &[NOP, BX_LR]),
        (PEND_SV, &[BX_LR]),
        (SYS_TICK, &sys_tick),
    ];
    let mut m = machine(code, &handlers);
    let s = m.state_mut();
    (s.r[BASE], s.r[2], s.r[3]) = (CSR, PENDSVSET, ICSR);
    (s.r[7], s.shcsr) = (NOWHERE, BUSFAULTENA);
    for (n, at) in [(BUS_FAULT, 0x50), (SV_CALL, 0x40), (PEND_SV, 0x60)] {
        set_priority(s, n, at);
    }
    set_priority(s, SYS_TICK, priority);
    m
}

/// NOP; SVC; NOP; CPSID i; NOP; NOP; CPSIE i; NOP; STR r2, \[r3\], which pends `PendSV`; NOP; LDR r6, \[r7\], which
/// faults; and what no program reaches.
const EVERY_BOUNDARY: [u16; 12] = [
    NOP,
    SVC,
    NOP,
    CPSID_I,
    NOP,
    NOP,
    CPSIE_I,
    NOP,
    str(2, 3, 0),
    NOP,
    ldr(6, 7, 0),
    BKPT,
];

/// The cycle of [`EVERY_BOUNDARY`] behind `SVCall`'s return and the NOP after it: NOP 1, SVC 3, the entry 12, NOP 1, BX 3,
/// the return 10, and NOP 1. The sweeps of the wrap split there, so that each stays within a unit test's CPU.
const BEHIND_SVCALL: u64 = 31;
/// A cycle behind the halt of each program.
const HALTED: u64 = 10_000;

/// A wrap at every cycle of a program, of a higher priority than every handler: behind the `SVC`, whose return address
/// its frame has, `SVCall` pending; inside `SVCall`'s entry and its handler; and at its return.
#[test]
fn a_wrap_at_every_cycle_is_taken_at_the_first_boundary_after_it() {
    let taken = wraps_everywhere(1..BEHIND_SVCALL, || program(&EVERY_BOUNDARY, 0x20));
    for (back, what) in [
        (CODE + 4, "behind the SVC, before SVCall's entry"),
        (handler(SV_CALL), "inside SVCall's entry"),
    ] {
        assert!(taken.contains(&back), "{what}: {taken:x?}");
    }
}

/// The rest of the program: behind CPSIE; behind the store that pends `PendSV`; and behind the load that faults, before
/// `BusFault`'s entry.
#[test]
fn a_wrap_at_every_later_cycle_is_taken_at_the_first_boundary_after_it() {
    let taken = wraps_everywhere(BEHIND_SVCALL..HALTED, || program(&EVERY_BOUNDARY, 0x20));
    for (back, what) in [
        (CODE + 14, "behind CPSIE, also from under PRIMASK"),
        (handler(PEND_SV), "inside PendSV's entry"),
        (CODE + 20, "before the load, or behind it by its fault"),
        (handler(BUS_FAULT), "inside BusFault's entry"),
    ] {
        assert!(taken.contains(&back), "{what}: {taken:x?}");
    }
}

/// The same with `SysTick` below every handler: an active handler holds it, and the return tail-chains into it.
#[test]
fn a_wrap_inside_a_handler_of_higher_priority_waits_for_its_return() {
    let taken = wraps_everywhere(1..BEHIND_SVCALL, || program(&EVERY_BOUNDARY, 0x80));
    assert!(!taken.contains(&handler(SV_CALL)), "{taken:x?}");
    assert!(taken.contains(&(CODE + 4)), "{taken:x?}");
}

/// The rest of the program with `SysTick` below every handler: `PendSV`'s holds it too.
#[test]
fn a_wrap_inside_a_later_handler_waits_for_its_return() {
    let taken = wraps_everywhere(BEHIND_SVCALL..HALTED, || program(&EVERY_BOUNDARY, 0x80));
    assert!(!taken.contains(&handler(PEND_SV)), "{taken:x?}");
    assert!(taken.contains(&(CODE + 18)), "{taken:x?}");
}

/// An `SVC` on the process stack, which lies where no memory is: the frame's store faults, and the derived `BusFault`
/// is entered. A wrap inside the entry that the fault left is taken before `BusFault`'s first instruction.
#[test]
fn a_wrap_inside_an_entry_that_a_fault_left_is_taken_before_the_derived_handler() {
    let taken = wraps_everywhere(1..HALTED, || {
        let mut m = program(&[NOP, SVC, BKPT], 0x20);
        let s = m.state_mut();
        (s.control, s.sp, s.other_sp) = (0b10, NOWHERE, MSP);
        set_priority(s, BUS_FAULT, 0x30);
        m
    });
    assert!(taken.contains(&handler(BUS_FAULT)), "{taken:x?}");
}

// ---- a store that moves the wrap ----

/// A store that moves the wrap makes the engine ask, and one that leaves it doesn't: ENABLE, a write of `SYST_CVR`
/// while the count runs, and a reload while the count is 0 and enabled; not TICKINT alone, a reload while a count above
/// 0 runs, or a write to a count that is off.
#[test]
fn a_store_asks_where_it_moves_the_wrap() {
    let on = CLKSOURCE | ENABLE;
    // The reload and `SYST_CSR` that the count starts with, then the store: its cycle, its register, and its value.
    for (name, reload, csr, at, (addr, value), asks) in [
        ("ENABLE set", 5, 0, 0, (CSR, on), true),
        ("ENABLE cleared", 5, ENABLE, 2, (CSR, CLKSOURCE), true),
        ("the count cleared", 5, ENABLE, 2, (CVR, 0), true),
        ("the reload of a count at 0", 5, ENABLE, 0, (RVR, 7), true),
        ("the first reload", 0, ENABLE, 3, (RVR, 7), true),
        ("TICKINT alone", 5, ENABLE, 2, (CSR, on | TICKINT), false),
        ("the next period's", 5, ENABLE, 2, (RVR, 7), false),
        ("a reload of a count off", 5, 0, 0, (RVR, 7), false),
        ("a clear of a count off", 5, 0, 0, (CVR, 0), false),
        ("ENABLE with no wrap", 0, 0, 0, (CSR, on), false),
    ] {
        let mut m = machine(&[LOOP], &[]);
        start(m.state_mut(), reload, csr);
        assert_eq!(stored(m.state_mut(), addr, value, at), asks, "{name}");
    }
}

/// The cycle at which `SysTick`'s exception is entered in one run, by the frame's return address among NOPs of one
/// cycle: `code` first, in the state of `setup`. Its handler halts.
fn entered_at(code: &[u16], setup: impl Fn(&mut Armv8mState)) -> u64 {
    let m = ran(&[code, &[NOP; 60]].concat(), setup);
    assert_eq!(m.state().pc, handler(SYS_TICK));
    let boundary = u64::from(m.frame(MSP - 0x20)[6] - CODE) / 2;
    assert_eq!(m.cycles, boundary + 12 + 3);
    boundary
}

/// The run's budget follows the wrap that a store moves: one that is now earlier ends the run there, and one that is
/// now later doesn't. The store of each is at cycle 5.
#[test]
fn a_store_that_moves_the_wrap_moves_the_tick() {
    let on = ENABLE | TICKINT;
    let store = |offset| after(5, &[str(2, 1, offset)]);
    // SYST_CSR: the count of 0 starts at cycle 5, and its wrap is 3 + 1 on.
    let at = entered_at(&store(TO_CSR), |s| {
        start(s, 3, TICKINT);
        s.r[2] = on | CLKSOURCE;
    });
    assert_eq!(at, 9, "SYST_CSR, a first wrap");
    // SYST_RVR: enabled with a reload of 0, the count stands at 0, and the reload of 7 comes at cycle 6.
    let at = entered_at(&store(TO_RVR), |s| {
        start(s, 0, on);
        s.r[2] = 7;
    });
    assert_eq!(at, 13, "SYST_RVR, a first wrap");
    // SYST_CVR, later: the wrap at 11 moves to 5 + 10 + 1.
    let at = entered_at(&store(TO_CVR), |s| start(s, 10, on));
    assert_eq!(at, 16, "SYST_CVR, a later wrap");
    // And in one run, which goes on past the old wrap to the new one.
    let mut m = machine(&[&store(TO_CVR)[..], &[NOP; 60]].concat(), &[]);
    start(m.state_mut(), 10, on);
    assert_eq!((m.run(100), m.cycles), (CoreState::Running, 16));
    // SYST_RVR and SYST_CVR, earlier: the wrap at 51 moves to 6 + 2 + 1.
    let code = [&store(TO_RVR)[..], &[str(3, 1, TO_CVR)]].concat();
    let at = entered_at(&code, |s| {
        start(s, 50, on);
        s.r[2] = 2;
    });
    assert_eq!(at, 9, "SYST_CVR, an earlier wrap");
}

/// STM r1, {r2, r3, r4, r5} over `SYST_CSR`, `SYST_RVR`, `SYST_CVR`, and `SYST_CALIB`, which isn't built: the three
/// first stores start the count at the STM's start, cycle 0, and the fourth faults. The wrap, at cycle 20, is taken at
/// the first boundary after it in `BusFault`'s handler, a loop of 3 cycles: the STM that faults charges none, the entry
/// 12, and the loop's boundaries are 12, 15, 18, and 21.
#[test]
fn a_store_of_several_that_starts_the_count_and_then_faults_bounds_the_run() {
    let m = halted(|| {
        let mut m = machine(&[0xE881, 0x003C, BKPT], &[(BUS_FAULT, &[LOOP])]);
        let s = m.state_mut();
        s.r[BASE] = CSR;
        (s.r[2], s.r[3]) = (CLKSOURCE | TICKINT | ENABLE, 19);
        s.shcsr = BUSFAULTENA;
        set_priority(s, BUS_FAULT, 0x40);
        m
    });
    assert_eq!(m.state().pc, handler(SYS_TICK));
    assert_eq!(m.frame(MSP - 0x40)[6], handler(BUS_FAULT));
    assert_eq!(m.state().bfar, CSR + 0xC);
    assert_eq!(m.cycles, 21 + 12 + 3);
}

// ---- the steady state ----

/// Ticks in a steady state compile nothing and allocate nothing (coding-guidelines.md, "Runtime hygiene").
#[test]
fn a_steady_state_of_ticks_allocates_nothing() {
    // The handler: ADDS r5, #1; BX LR.
    let mut m = machine(&[LOOP], &[(SYS_TICK, &[0x3501, BX_LR])]);
    start(m.state_mut(), 99, ENABLE | TICKINT);
    m.run(2_000);
    let runs = |m: &mut Machine| {
        for _ in 0..200 {
            m.run(97);
        }
    };
    runs(&mut m);
    let (blocks, before) = (stats(&m.translator).blocks, m.state().r[5]);
    assert_eq!(allocations(|| runs(&mut m)), 0);
    assert_eq!(stats(&m.translator).blocks, blocks);
    assert!(m.state().r[5] >= before + 90, "{}", m.state().r[5]);
    assert_eq!(m.word(FLASH), MSP);
}

// ---- a frame over the registers ----

/// `SysTick` off, with COUNTFLAG set by a wrap.
fn wrapped() -> SysTick {
    let mut m = machine(&[NOP; 9], &[]);
    start(m.state_mut(), 3, ENABLE);
    m.run(4);
    stored(m.state_mut(), CSR, 0, 0);
    m.state().systick
}

/// A return whose frame lies over `SysTick`'s registers loads none of it: UNSTKERR (specs/architecture/interrupts.md,
/// "The core's own registers"), and COUNTFLAG, which a load of `SYST_CSR` would clear, stays.
#[test]
fn a_frame_over_systick_s_registers_leaves_countflag() {
    const UNSTKERR: u32 = 1 << 11;
    for frame in [CSR - 0x1C, CSR, CVR] {
        let m = ran(&[BX_LR, BKPT], |s| {
            s.systick = wrapped();
            (s.ipsr, s.active, s.lr) = (SV_CALL, 1 << SV_CALL, 0xFFFF_FFBC);
            (s.other_sp, s.shcsr) = (frame, BUSFAULTENA);
        });
        assert_eq!(m.state().pc, handler(BUS_FAULT), "{frame:#x}");
        assert_eq!(m.state().cfsr, UNSTKERR, "{frame:#x}");
        assert_eq!(peek(&m, CSR), COUNTFLAG | CLKSOURCE, "{frame:#x}");
    }
}
