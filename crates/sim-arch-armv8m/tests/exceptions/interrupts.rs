//! The author's tests of the interrupts, the exception numbers from 16 on (specs/architecture/interrupts.md, "The
//! interrupts and their counts"): the pseudocode's functions with interrupts; the rule by which a line pends its
//! interrupt, clause by clause, through `Translate::input`; the entry and the return at the edges of the interrupts'
//! words; and a frame's load and a vector's load at the core's own registers. Each scenario runs whole and cut at every
//! cycle and ends alike, and the two counts of interrupts in the state's words are compared with a recount of the bits.
//! Every expected value is worked out by hand from the pseudocode and the rules of DDI0553 rB.z, cited at its test,
//! never taken from a run of the code. The cycles are the test's cost classes: SVC and BKPT 3, an entry 12, a return
//! 10, BX 3, others 1.

use super::{
    BKPT, BX_LR, CODE, FLASH, FORCED, HANDLER, HARD_FAULT, INVPC, LOCKUP, MSP, Machine, PSP, RAM,
    SV_CALL, SVC, T, THREAD_MSP, THREAD_PSP, cost, handler, machine,
};
use sim::{CoreState, Moved, Translate};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits, Stop};
use sim_engine::__private::without_fast_path;
use sim_model_cortex_m::unpredictable::m33;

/// The exception numbers of `BusFault`, `PendSV`, `SysTick`, and interrupt 0 [DDI0553 rB.z §B3.9 p.80].
const BUS_FAULT: u32 = 5;
const PEND_SV: u32 = 14;
const SYS_TICK: u32 = 15;
const IRQ0: u32 = 16;
/// SHCSR's BUSFAULTENA [§D1.2.233 p.1836]; BFSR's UNSTKERR and STKERR, CFSR bits 11 and 12 [§D1.2.7 p.1467-1469];
/// HFSR's VECTTBL [§D1.2.123 p.1671].
const BUSFAULTENA: u32 = 1 << 17;
const UNSTKERR: u32 = 1 << 11;
const STKERR: u32 = 1 << 12;
const VECTTBL: u32 = 1 << 1;
/// `NVIC_ICPR0` [§D1.2.184 p.1768] and `NVIC_IPR0` [§D1.2.185 p.1769]; the ends of the System Control Space [§B8.2
/// p.266].
const ICPR0: u32 = 0xE000_E280;
const IPR0: u32 = 0xE000_E400;
const SCS: u32 = 0xE000_E000;
const SCS_END: u32 = 0xE000_F000;
/// An address no target of the test chip holds.
const NOWHERE: u32 = 0x3000_0000;
/// The vector table, in the RAM: 512 entries at a multiple of their size.
pub(super) const TABLE: u32 = RAM + 0x1000;

/// MOVS r0, #9 and MOVS r1, #9 (T1 [§C2.4.119 p.741]); CPSIE i [§C2.4.43 p.607]; STR r0, \[r1\] (T1 [§C2.4.224 p.912]).
const MOVS_R0_9: u16 = 0x2009;
const MOVS_R1_9: u16 = 0x2109;
const CPSIE_I: u16 = 0xB662;
const STR: u16 = 0x6008;

/// The state's word `exception` with a decision in it (`state.rs`), above the 9 bits of an exception number [§B3.9
/// p.81].
const TAKING: u32 = 1 << 16;
const TAKING_NO_FRAME: u32 = 1 << 17;

/// A core with interrupts: their count, its priority bits, the code at `CODE`, and the handlers that aren't a BKPT.
#[derive(Clone, Copy)]
pub(super) struct Nvic<'a> {
    pub count: u16,
    pub bits: u8,
    pub code: &'a [u16],
    pub handlers: &'a [(u32, &'a [u16])],
}

impl Nvic<'_> {
    /// The machine after reset, its vector table at [`TABLE`]: each exception `n` from 2 on at `handler(n)`, a BKPT but
    /// those given, whose code runs over the handlers after it.
    pub(super) fn machine(self) -> Machine {
        let mut m = machine(self.code, &[]);
        let config = Armv8mConfig {
            priority_bits: PriorityBits::new(self.bits).expect("3 to 8 priority bits"),
            dsp: true,
        };
        let mut arch = Armv8m::new(config, cost)
            .expect("the test's costs fit a charge")
            .with_unpredictable(m33)
            .with_interrupts(self.count)
            .expect("at most 496 interrupts");
        arch.reset(m.core.bus(), FLASH, true);
        *m.core.arch_mut() = arch;
        for n in 2..IRQ0 + u32::from(self.count) {
            m.set_word(TABLE + 4 * n, handler(n) | 1);
            m.set_word(handler(n), u32::from(BKPT) * 0x1_0001);
        }
        for &(n, code) in self.handlers {
            for (k, pair) in code.chunks(2).enumerate() {
                let second = pair.get(1).copied().unwrap_or(BKPT);
                let at = handler(n) + 4 * u32::try_from(k).expect("a short handler");
                m.set_word(at, u32::from(pair[0]) | u32::from(second) << 16);
            }
        }
        m.state_mut().vtor = TABLE;
        m
    }
}

/// The board's core: 126 interrupts and 4 priority bits (specs/planned/interrupts/spikes/board-programs.md at
/// f1260dc14, "The options and the accesses").
pub(super) fn board(code: &[u16], handlers: &[(u32, &[u16])]) -> Machine {
    counted(126, code, handlers)
}

/// A core of `count` interrupts and 4 priority bits.
fn counted(count: u16, code: &[u16], handlers: &[(u32, &[u16])]) -> Machine {
    Nvic {
        count,
        bits: 4,
        code,
        handlers,
    }
    .machine()
}

/// The word and the bit of exception `n`'s interrupt in the registers of a bit per interrupt [§D1.2.186 p.1770].
const fn place(n: u32) -> (u32, u32) {
    ((n - IRQ0) / 32, 1 << ((n - IRQ0) % 32))
}

/// The priority of exception `n`: its byte of SHPR1 to SHPR3 [§D1.2.234 p.1844], or, from 16 on, of `NVIC_IPRn`
/// [§D1.2.185 p.1769].
fn set_priority(s: &mut Armv8mState, n: u32, priority: u8) {
    let shift = 8 * (n % 4);
    let (byte, lane) = (u32::from(priority) << shift, 0xFF << shift);
    if n < IRQ0 {
        let word = ((n - 4) / 4) as usize;
        s.shpr[word] = s.shpr[word] & !lane | byte;
    } else {
        s.set_priorities((n - IRQ0) / 4, byte, lane);
    }
}

/// Exception `n`, an interrupt, enabled at `priority`.
fn enable(s: &mut Armv8mState, n: u32, priority: u8) {
    set_priority(s, n, priority);
    let (word, bit) = place(n);
    s.enable_interrupts(word, bit);
}

/// Exception `n` pending at `priority`, an interrupt enabled.
fn pend(s: &mut Armv8mState, n: u32, priority: u8) {
    if n < IRQ0 {
        set_priority(s, n, priority);
        s.pending |= 1 << n;
    } else {
        enable(s, n, priority);
        let (word, bit) = place(n);
        s.pend_interrupts(word, bit);
    }
}

/// Exception `n`, an interrupt, active.
fn activate(s: &mut Armv8mState, n: u32) {
    let (word, bit) = place(n);
    s.activate_interrupts(word, bit);
}

/// The interrupts, by their exception numbers, whose bit `bits` of a word gives.
fn numbers(bits: impl Fn(u32) -> u32) -> Vec<u32> {
    (IRQ0..512)
        .filter(|&n| bits(place(n).0) & place(n).1 != 0)
        .collect()
}

/// The interrupts that pend, and those that are active, by their exception numbers.
fn pending(m: &Machine) -> Vec<u32> {
    numbers(|word| m.state().interrupts.pending(word))
}

fn active(m: &Machine) -> Vec<u32> {
    numbers(|word| m.state().interrupts.active(word))
}

/// The counts in the high halves of `pending` and `active` are those of the bits: the interrupts that are pending and
/// enabled, and the active ones (the invariant `interrupt-counts`).
pub(super) fn assert_counted(s: &Armv8mState) {
    let i = &s.interrupts;
    let count = |bits: &dyn Fn(u32) -> u32| (0..16).map(|w| bits(w).count_ones()).sum::<u32>();
    let counted = (
        count(&|w| i.pending(w) & i.enabled(w)),
        count(&|w| i.active(w)),
    );
    assert_eq!((s.pending >> 16, s.active >> 16), counted, "the counts");
}

/// A change of a machine at the boundary of a cycle.
type Seam<'a> = (u64, &'a dyn Fn(&mut Machine));

/// The machine of `build`, changed by each of `seams` at its cycle, a boundary, and run on until it stops, by runs of
/// `step` cycles at most.
fn stepped(
    step: u64,
    build: &dyn Fn() -> Machine,
    seams: &[Seam<'_>],
) -> (Machine, CoreState<Stop>) {
    let mut m = build();
    for &(at, seam) in seams {
        while m.cycles < at {
            let left = at - m.cycles;
            assert_eq!(m.run(step.min(left)), CoreState::Running, "before the seam");
        }
        assert_eq!(m.cycles, at, "the seam's cycle is a boundary");
        seam(&mut m);
        assert_counted(m.state());
    }
    let mut end = CoreState::Running;
    while end == CoreState::Running {
        assert!(m.cycles < 2_000, "a stop");
        end = m.run(step.min(2_000));
    }
    (m, end)
}

/// The machine of `build` with `seams`, and its end: a run cut at every cycle ends the same, the whole state, the
/// cycles, and the memory, and the counts are those of the bits.
fn ended(build: &dyn Fn() -> Machine, seams: &[Seam<'_>]) -> (Machine, CoreState<Stop>) {
    let (whole, end) = stepped(u64::MAX, build, seams);
    let (cut, cut_end) = stepped(1, build, seams);
    assert_eq!((cut_end, cut.cycles), (end, whole.cycles), "cut");
    assert_eq!(cut.state(), whole.state(), "cut");
    assert!(
        cut.core.bus() == whole.core.bus(),
        "the memory of the cut run"
    );
    assert_counted(whole.state());
    (whole, end)
}

/// As [`ended`], of a scenario that halts: the machine and the pc it halted at.
fn halted(build: &dyn Fn() -> Machine, seams: &[Seam<'_>]) -> (Machine, u32) {
    let (m, end) = ended(build, seams);
    let (stop, pc) = (Stop::Halted, m.state().pc);
    assert_eq!(end, CoreState::Stopped { stop, pc }, "a halt");
    (m, pc)
}

/// The exception that a run's start takes before the BKPT at `CODE` in the state that `setup` leaves; `None` where the
/// BKPT halts first.
fn taken_first(setup: impl Fn(&mut Armv8mState)) -> Option<u32> {
    let build = || {
        let mut m = board(&[BKPT], &[]);
        setup(m.state_mut());
        m
    };
    let (m, pc) = halted(&build, &[]);
    if pc == CODE {
        assert_eq!(m.state().exception, 0);
        return None;
    }
    let n = m.state().ipsr;
    assert_eq!(pc, handler(n));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE);
    Some(n)
}

// ---- the pseudocode ----

/// `ExceptionPriority` of an exception from 16 on is its interrupt's byte of `NVIC_IPRn` [§E2.1.120 p.1971-1972]: of
/// two interrupts pending and enabled the one of the lowest value is taken [§B3.13 p.95, RCQRV], in one word of
/// `NVIC_IPRn` and in two, whichever has the lower number.
#[test]
fn of_two_interrupts_the_lowest_priority_value_is_taken() {
    for (a, b) in [(16, 17), (18, 19), (47, 48), (16, 141)] {
        for (low, high) in [(a, b), (b, a)] {
            let first = taken_first(|s| {
                pend(s, low, 0x20);
                pend(s, high, 0x40);
            });
            assert_eq!(first, Some(low), "{a} and {b}");
        }
    }
}

/// Of one priority the lowest exception number is taken [§B3.13 p.95, RCQRV], a system exception among them:
/// `SysTick`'s 15 before interrupt 0's 16. An interrupt of a lower value comes before a system exception.
#[test]
fn of_one_priority_the_lowest_number_is_taken() {
    let first = |a: (u32, u8), b: (u32, u8)| {
        taken_first(move |s| {
            pend(s, a.0, a.1);
            pend(s, b.0, b.1);
        })
    };
    assert_eq!(first((48, 0x40), (47, 0x40)), Some(47));
    assert_eq!(first((141, 0x40), (18, 0x40)), Some(18));
    assert_eq!(first((IRQ0, 0x40), (SYS_TICK, 0x40)), Some(SYS_TICK));
    assert_eq!(first((IRQ0, 0x30), (SYS_TICK, 0x40)), Some(IRQ0));
}

/// Under PRIGROUP 0, bit 0 of a priority is its subpriority [§B3.13 p.93-94]: it orders two pending interrupts, and an
/// interrupt of the active one's group priority preempts nothing [§B3.13 p.93, RRKCQ].
#[test]
fn an_interrupt_s_subpriority_orders_the_pending_ones_and_preempts_nothing() {
    let eight = |s: &mut Armv8mState| s.priority_mask = u32::MAX;
    let first = taken_first(|s| {
        eight(s);
        pend(s, 20, 0x41);
        pend(s, 30, 0x40);
    });
    assert_eq!(first, Some(30));
    let first = taken_first(|s| {
        eight(s);
        enable(s, 20, 0x41);
        activate(s, 20);
        s.ipsr = 20;
        pend(s, 30, 0x40);
    });
    assert_eq!(first, None);
}

/// `ExceptionEnabled` of an interrupt is its enable bit [§E2.1.118 p.1970]: a disabled one that pends is never due,
/// whatever its priority [§B12.2 p.294, IBLWR], and an enabled one of a lower priority is.
#[test]
fn a_disabled_interrupt_is_never_due() {
    let disabled = |s: &mut Armv8mState| {
        let (word, bit) = place(20);
        s.pend_interrupts(word, bit);
    };
    assert_eq!(taken_first(disabled), None);
    let first = taken_first(|s| {
        disabled(s);
        pend(s, 21, 0x80);
    });
    assert_eq!(first, Some(21));
    let first = taken_first(|s| {
        pend(s, 20, 0);
        let (word, bit) = place(20);
        s.disable_interrupts(word, bit);
    });
    assert_eq!(first, None);
}

/// `RawExecutionPriority` is the highest priority of the active exceptions, interrupts among them, also one disabled
/// since [§E2.1.340 p.2063-2064, §B12.2 p.294, IBLWR]: only a lower value preempts it [§B3.13 p.93].
#[test]
fn the_active_interrupts_hold_what_does_not_beat_the_highest_of_them() {
    for (priority, taken) in [(0x30, Some(50)), (0x40, None), (0x60, None)] {
        let first = taken_first(|s| {
            for (n, active) in [(47, 0x80), (48, 0x40), (141, 0xC0)] {
                enable(s, n, active);
                activate(s, n);
            }
            s.disable_interrupts(place(48).0, place(48).1);
            s.ipsr = 48;
            pend(s, 50, priority);
        });
        assert_eq!(first, taken, "{priority:#x}");
    }
    // An active system exception, and an active interrupt, of the higher priority of the two.
    for (svcall, irq) in [(0x40, 0x80), (0x80, 0x40)] {
        let first = taken_first(|s| {
            set_priority(s, SV_CALL, svcall);
            enable(s, 48, irq);
            activate(s, 48);
            (s.ipsr, s.active) = (SV_CALL, s.active | 1 << SV_CALL);
            pend(s, 50, 0x60);
        });
        assert_eq!(first, None, "{svcall:#x} and {irq:#x}");
    }
}

/// The masks hold an interrupt as any exception of a configurable priority [§E2.1.128 p.1978-1979].
#[test]
fn the_masks_hold_an_interrupt() {
    let first = |primask, basepri| {
        taken_first(move |s| {
            (s.primask, s.basepri) = (primask, basepri);
            pend(s, 20, 0x40);
        })
    };
    assert_eq!(first(1, 0), None);
    assert_eq!(first(0, 0x40), None);
    assert_eq!(first(0, 0x50), Some(20));
}

/// `TakeReset` leaves no interrupt pending, enabled, or active, and every priority 0 [§E2.1.402 p.2080-2081; §D1.2.183
/// p.1767 to §D1.2.187 p.1771]; the lines' copy is low, and the count is the core's.
#[test]
fn a_reset_clears_the_interrupts_and_keeps_their_count() {
    let mut m = board(&[BKPT], &[]);
    m.core.arch_mut().input(3, Moved::Rose);
    let s = m.state_mut();
    pend(s, 50, 0x40);
    activate(s, 60);
    let bus = m.core.bus().clone();
    m.core.arch_mut().reset(&bus, FLASH, true);
    let s = m.state();
    assert_eq!((s.pending, s.active), (0, 0));
    let i = &s.interrupts;
    for word in 0..16 {
        let bits = [
            i.pending(word),
            i.enabled(word),
            i.active(word),
            i.high(word),
        ];
        assert_eq!(bits, [0; 4], "{word}");
    }
    assert_eq!(i.priorities(8), 0);
    assert_eq!(i.count(), 126);
}

/// The interrupts' debug output names the interrupts by their numbers, and nothing of those with no bit and no
/// priority.
#[test]
fn the_interrupts_debug_output_names_them_by_number() {
    let mut m = board(&[BKPT], &[]);
    m.core.arch_mut().input(3, Moved::Rose);
    let s = m.state_mut();
    pend(s, 50, 0x40);
    activate(s, 141);
    let shown = "Interrupts { count: 126, pending: [3, 34], enabled: [34], active: [125], high: [3], \
                 priorities: [(8, 4194304)] }";
    assert_eq!(format!("{:?}", s.interrupts), shown);
    let none = format!("{:?}", board(&[BKPT], &[]).state().interrupts);
    assert_eq!(none, "Interrupts { count: 126 }");
}

/// An implementation has at most 496 interrupts [§B12.1 p.293].
#[test]
fn a_core_has_at_most_496_interrupts() {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let with = |count| {
        let arch = Armv8m::new(config, cost).expect("the test's costs fit a charge");
        arch.with_interrupts(count).is_some()
    };
    assert_eq!([with(0), with(496), with(497)], [true, true, false]);
}

// ---- the line's rule ----

/// Interrupt 49, exception 65, whose line the tests move.
const LINE: u32 = 49;
const N: u32 = IRQ0 + LINE;

/// The line of interrupt 49 moved as `moved` says.
fn line(moved: Moved) -> impl Fn(&mut Machine) {
    move |m| m.core.arch_mut().input(LINE, moved)
}

/// Whether interrupt 49 is pending, active, and its line high.
fn held(m: &Machine) -> [bool; 3] {
    let (i, (word, bit)) = (&m.state().interrupts, place(N));
    [i.pending(word), i.active(word), i.high(word)].map(|bits| bits & bit != 0)
}

/// MOVS r0, #9; MOVS r1, #9; BKPT, with interrupt 49 enabled at 0x40 if `enabled` and PRIMASK `primask`.
fn thread(enabled: bool, primask: u32, isr: &[u16]) -> Machine {
    let mut m = board(&[MOVS_R0_9, MOVS_R1_9, BKPT], &[(N, isr)]);
    let s = m.state_mut();
    s.primask = primask;
    if enabled {
        enable(s, N, 0x40);
    }
    m
}

/// Where the frame of [`in_handler`] returns to, a BKPT.
const BACK: u32 = CODE + 0x40;

/// `code` at `CODE`, run in the handler of exception `n`, an interrupt that is enabled at 0x40 and active, whose frame
/// on the main stack returns to [`BACK`].
fn in_handler(n: u32, code: &[u16]) -> Machine {
    let mut padded = code.to_vec();
    padded.resize(0x21, BKPT);
    let mut m = board(&padded, &[]);
    let frame = MSP - 0x20;
    for (k, word) in [1, 2, 3, 4, 5, 6, BACK, T].into_iter().enumerate() {
        m.set_word(frame + 4 * u32::try_from(k).expect("a frame word"), word);
    }
    let s = m.state_mut();
    enable(s, n, 0x40);
    activate(s, n);
    (s.ipsr, s.sp, s.lr) = (n, frame, THREAD_MSP);
    m
}

/// Interrupt 49's handler, its line high since before the entry: high, active, and not pending.
fn in_handler_with_the_line_high(code: &[u16]) -> Machine {
    let mut m = in_handler(N, code);
    line(Moved::Rose)(&mut m);
    let (word, bit) = place(N);
    m.state_mut().clear_pending_interrupts(word, bit);
    assert_eq!(held(&m), [false, true, true]);
    m
}

/// A line that is HIGH while its interrupt isn't active pends it [§B12.2 p.294, RGYCN], which is taken before the next
/// instruction; the entry clears the pending bit under the high line [§E2.1.16 p.1932-1933; PM0264 r8 §4.2.10.1 p.182].
#[test]
fn a_high_line_pends_its_interrupt_and_the_entry_clears_the_pending_bit() {
    let (m, pc) = halted(&|| thread(true, 0, &[BKPT]), &[(1, &line(Moved::Rose))]);
    assert_eq!((pc, held(&m)), (handler(N), [false, true, true]));
    assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 2, T]);
    assert_eq!(m.cycles, 1 + 12 + 3);
}

/// A disabled interrupt pends too, and isn't taken [§B12.2 p.294, IBLWR]; its enable then takes it.
#[test]
fn a_line_pends_a_disabled_interrupt_which_its_enable_takes() {
    let rose = line(Moved::Rose);
    let (m, pc) = halted(&|| thread(false, 0, &[BKPT]), &[(1, &rose)]);
    assert_eq!((pc, held(&m)), (CODE + 4, [true, false, true]));
    let now = |m: &mut Machine| enable(m.state_mut(), N, 0x40);
    let (m, pc) = halted(&|| thread(false, 0, &[BKPT]), &[(0, &rose), (1, &now)]);
    assert_eq!((pc, held(&m)), (handler(N), [false, true, true]));
}

/// The pending state stays when the line falls [PM0264 r8 §4.2.10.1 p.182], and a fall alone pends nothing [§B12.2
/// p.294, RGYCN].
#[test]
fn a_fall_leaves_what_pends_and_pends_nothing() {
    let (rose, fell) = (line(Moved::Rose), line(Moved::Fell));
    let (m, pc) = halted(&|| thread(true, 1, &[BKPT]), &[(0, &rose), (1, &fell)]);
    assert_eq!((pc, held(&m)), (CODE + 4, [true, false, false]));
    let (m, pc) = halted(&|| thread(true, 0, &[BKPT]), &[(1, &fell)]);
    assert_eq!((pc, held(&m)), (CODE + 4, [false; 3]));
}

/// A pulse, a rise that a fall followed, pends the interrupt, whose handler runs one time [§B12.2 p.294, IWTFS].
#[test]
fn a_pulse_runs_the_handler_once() {
    let (m, pc) = halted(&|| thread(true, 0, &[BX_LR]), &[(1, &line(Moved::Pulsed))]);
    assert_eq!((pc, held(&m)), (CODE + 4, [false; 3]));
    assert_eq!(m.cycles, 1 + 12 + 3 + 10 + 1 + 3);
}

/// A line that goes from LOW to HIGH while its interrupt is active pends it [§B12.2 p.294, RGYCN], active and pending
/// [§B3.13 p.93]; so does one that was high, fell, and rose again before the core looked.
#[test]
fn a_rise_while_active_pends() {
    let rose = line(Moved::Rose);
    let code = [MOVS_R0_9, BKPT];
    let (m, pc) = halted(&|| in_handler(N, &code), &[(1, &rose)]);
    assert_eq!((pc, held(&m)), (CODE + 2, [true, true, true]));
    let high = || in_handler_with_the_line_high(&code);
    let (m, pc) = halted(&high, &[(1, &rose)]);
    assert_eq!((pc, held(&m)), (CODE + 2, [true, true, true]));
}

/// A pulse after the handler has been entered pends the interrupt again [§B12.2 p.294, IWTFS]: its return, the line
/// low, runs the handler again, by a tail chain [§E2.1.400 p.2079].
#[test]
fn a_pulse_while_active_runs_the_handler_again_at_its_return() {
    let build = || in_handler(N, &[MOVS_R0_9, BX_LR]);
    let (m, pc) = halted(&build, &[(1, &line(Moved::Pulsed))]);
    assert_eq!((pc, held(&m)), (handler(N), [false, true, false]));
    assert_eq!((m.state().sp, m.state().lr), (MSP - 0x20, THREAD_MSP));
    assert_eq!(m.cycles, 1 + 3 + 10 + 12 + 3);
}

/// A line still HIGH after the handler returns pends the interrupt again [§B12.2 p.294, IWTFS; PM0264 r8 §4.2.10.1
/// p.182]: the return tail-chains into it. Disabled, it pends and the return goes back. A line that fell pends nothing.
#[test]
fn a_return_samples_the_line() {
    let high = || in_handler_with_the_line_high(&[BX_LR]);
    let (m, pc) = halted(&high, &[]);
    assert_eq!((pc, held(&m)), (handler(N), [false, true, true]));
    assert_eq!((m.state().sp, m.state().lr), (MSP - 0x20, THREAD_MSP));
    assert_eq!(m.cycles, 3 + 10 + 12 + 3);
    let disabled = || {
        let mut m = high();
        let (word, bit) = place(N);
        m.state_mut().disable_interrupts(word, bit);
        m
    };
    let (m, pc) = halted(&disabled, &[]);
    assert_eq!((pc, held(&m)), (BACK, [true, false, true]));
    assert_eq!((m.state().sp, m.state().ipsr), (MSP, 0));
    let (m, pc) = halted(&high, &[(0, &line(Moved::Fell))]);
    assert_eq!((pc, held(&m)), (BACK, [false; 3]));
}

/// A return with `HardFault` active: `DeActivate` clears `HardFault`'s bit in place of the interrupt's, and keeps
/// FAULTMASK [§E2.1.91 p.1953-1954]. The interrupt stays active, so its high line pends nothing [§B12.2 p.294, RGYCN].
#[test]
fn a_return_with_hard_fault_active_leaves_the_interrupt_active_and_pends_nothing() {
    for moved in [None, Some(Moved::Fell)] {
        let build = || {
            let mut m = in_handler_with_the_line_high(&[BX_LR]);
            if let Some(moved) = moved {
                line(moved)(&mut m);
            }
            let s = m.state_mut();
            (s.active, s.faultmask) = (s.active | 1 << HARD_FAULT, 1);
            m
        };
        let (m, pc) = halted(&build, &[]);
        assert_eq!((pc, held(&m)), (BACK, [false, true, moved.is_none()]));
        let s = m.state();
        assert_eq!((s.active, s.faultmask, s.ipsr), (1 << 16, 1, 0));
    }
}

/// A write of `NVIC_ICPRn` clears the pending bit [§D1.2.184 p.1768] but where the line is HIGH and the interrupt isn't
/// active, whose pending state stays [PM0264 r8 §4.2.10.1 p.182; the spike's table of the line,
/// specs/planned/interrupts/spikes/board-programs.md at f1260dc14].
#[test]
fn a_clear_of_the_pending_bit_holds_but_under_a_high_line_while_inactive() {
    for (active, high, pends) in [
        (false, true, true),
        (false, false, false),
        (true, true, false),
        (true, false, false),
    ] {
        let build = || {
            let code = [STR, BKPT];
            let mut m = if active {
                in_handler(N, &code)
            } else {
                board(&code, &[])
            };
            line(if high { Moved::Rose } else { Moved::Pulsed })(&mut m);
            assert_eq!(held(&m), [true, active, high]);
            let (word, bit) = place(N);
            let s = m.state_mut();
            (s.r[0], s.r[1], s.primask) = (bit, ICPR0 + 4 * word, 1);
            m
        };
        let (m, pc) = halted(&build, &[]);
        assert_eq!((pc, held(&m)), (CODE + 2, [pends, active, high]));
    }
}

/// A line past the core's interrupts reaches none: the state of an interrupt that isn't implemented is reserved
/// [§B12.2 p.294, RSGCR].
#[test]
fn a_line_past_the_count_changes_nothing() {
    let mut m = board(&[BKPT], &[]);
    let before = *m.state();
    for n in [126, 511, 512, u32::MAX] {
        m.core.arch_mut().input(n, Moved::Rose);
    }
    assert_eq!(*m.state(), before);
}

// ---- the entry and the return ----

/// The numbers at the edges of the interrupts' words, on a core of 126 interrupts and on one of 496.
const EDGES: [(u16, u32); 6] = [
    (126, 16),
    (126, 47),
    (126, 48),
    (126, 141),
    (496, 272),
    (496, 511),
];

/// MOVS; MOVS; BKPT on a core of `count` interrupts, exception `n` pended after the first MOVS, its handler `isr`.
fn pended(count: u16, n: u32, isr: &[u16]) -> (Machine, u32) {
    let build = || counted(count, &[MOVS_R0_9, MOVS_R1_9, BKPT], &[(n, isr)]);
    halted(&build, &[(1, &|m| pend(m.state_mut(), n, 0x40))])
}

/// `ExceptionTaken` of an interrupt [§E2.1.122 p.1973-1974]: the vector at VTOR + 4n [§E2.1.426 p.2091], IPSR `n`, the
/// interrupt active and no longer pending (`ActivateException` [§E2.1.16 p.1932-1933]), the frame's return address the
/// next instruction's [§B3.18 p.105].
#[test]
fn an_interrupt_is_entered_at_the_words_edges() {
    for (count, n) in EDGES {
        let (m, pc) = pended(count, n, &[BKPT]);
        assert_eq!((pc, m.state().ipsr), (handler(n), n));
        assert_eq!((pending(&m), active(&m)), (vec![], vec![n]), "{n}");
        assert_eq!((m.state().pending, m.state().active), (0, 1 << 16), "{n}");
        assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 2, T], "{n}");
        assert_eq!((m.state().lr, m.cycles), (THREAD_MSP, 16), "{n}");
    }
}

/// Its return deactivates it [§E2.1.91 p.1953-1954] and goes back.
#[test]
fn an_interrupt_is_returned_from_at_the_words_edges() {
    for (count, n) in EDGES {
        let (m, pc) = pended(count, n, &[BX_LR]);
        assert_eq!((pc, m.state().ipsr), (CODE + 4, 0), "{n}");
        assert_eq!((pending(&m), active(&m)), (vec![], vec![]), "{n}");
        assert_eq!((m.state().pending, m.state().active), (0, 0), "{n}");
        assert_eq!(m.cycles, 1 + 12 + 3 + 10 + 1 + 3, "{n}");
    }
}

/// An interrupt of higher priority preempts the handler of another [§B3.13 p.93]: a second frame, whose RETPSR holds
/// the 9 bits of the first one's number [§D1.2.221 p.1817-1818], both active; its return goes back into the first
/// handler, and that one's to Thread mode. FAULTMASK is clear after each [§E2.1.91 p.1954].
#[test]
fn an_interrupt_preempts_the_handler_of_another_and_returns_into_it() {
    for (count, n) in EDGES {
        let above = if n == 47 { 48 } else { 47 };
        let run = |second: &[u16]| {
            // The first handler: MOVS; MOVS; BX LR, after the program's BKPT.
            let code = [BKPT, MOVS_R0_9, MOVS_R1_9, BX_LR];
            let build = || {
                let mut m = counted(count, &code, &[(above, second)]);
                m.set_word(TABLE + 4 * n, (CODE + 2) | 1);
                pend(m.state_mut(), n, 0x40);
                m
            };
            halted(&build, &[(12 + 1, &|m| pend(m.state_mut(), above, 0x20))])
        };
        let (m, pc) = run(&[BKPT]);
        assert_eq!((pc, m.state().ipsr), (handler(above), above), "{n}");
        let mut both = vec![n, above];
        both.sort_unstable();
        assert_eq!((active(&m), m.state().active), (both, 2 << 16), "{n}");
        assert_eq!(m.frame(MSP - 0x40)[6..], [CODE + 4, T | n], "{n}");
        assert_eq!(m.state().lr, HANDLER, "{n}");
        let (m, pc) = run(&[BX_LR]);
        assert_eq!((pc, m.state().sp, m.state().ipsr), (CODE, MSP, 0), "{n}");
        assert_eq!((active(&m), m.state().active), (vec![], 0), "{n}");
        let isr = 1 + 1 + 3 + 10;
        assert_eq!(m.cycles, 12 + isr + 12 + (3 + 10) + 3, "{n}");
    }
}

/// Two interrupts pended under PRIMASK, due after CPSIE: the first by priority is entered, and its return tail-chains
/// into the second with the frame on the stack [§E2.1.121 p.1972 lines 44-55, §E2.1.400 p.2079].
#[test]
fn a_return_tail_chains_into_the_next_interrupt() {
    for (first, second) in [(47, 48), (48, 47), (141, 16)] {
        let build = || {
            let mut m = board(&[CPSIE_I, BKPT], &[(first, &[BX_LR])]);
            let s = m.state_mut();
            s.primask = 1;
            pend(s, first, 0x20);
            pend(s, second, 0x40);
            m
        };
        let (m, pc) = halted(&build, &[]);
        assert_eq!((pc, m.state().ipsr), (handler(second), second));
        assert_eq!((pending(&m), active(&m)), (vec![], vec![second]));
        assert_eq!((m.state().sp, m.state().lr), (MSP - 0x20, THREAD_MSP));
        assert_eq!(m.cycles, 1 + 12 + 3 + 10 + 12 + 3);
    }
}

/// A return whose frame can't be loaded, with an interrupt pending: the interrupt is tail-chained, nothing loaded, and
/// the derived fault, UNSTKERR, comes at the return from it [§B3.26 p.127, IRWDT; §E2.1.121 p.1972 lines 44-55].
#[test]
fn a_tail_chain_puts_a_frame_s_fault_off_to_the_last_return() {
    let run = |isr: &[u16]| {
        let build = || {
            let mut m = board(&[BX_LR, BKPT], &[(48, isr)]);
            let s = m.state_mut();
            activate(s, 20);
            enable(s, 20, 0x40);
            pend(s, 48, 0x60);
            (s.ipsr, s.lr, s.other_sp) = (20, THREAD_PSP, NOWHERE);
            s.shcsr = BUSFAULTENA;
            m
        };
        halted(&build, &[])
    };
    let (m, pc) = run(&[BKPT]);
    assert_eq!((pc, m.state().cfsr), (handler(48), 0));
    let (m, pc) = run(&[BX_LR]);
    assert_eq!((pc, m.state().cfsr), (handler(BUS_FAULT), UNSTKERR));
    assert_eq!((active(&m), m.state().other_sp), (vec![], NOWHERE));
}

/// A return from an interrupt that isn't active, or that the core doesn't have, is INVPC [§E2.1.420 p.2089],
/// `UsageFault`'s, which escalates, after `DeActivate` [§E2.1.91 p.1953-1954], which clears FAULTMASK: another active
/// interrupt stays so, and counted.
#[test]
fn a_return_from_an_interrupt_that_is_not_active_takes_invpc() {
    for n in [16, 47, 48, 141, 142, 511] {
        let build = || {
            let mut m = board(&[BX_LR], &[]);
            let s = m.state_mut();
            enable(s, 20, 0x40);
            activate(s, 20);
            (s.ipsr, s.lr, s.faultmask) = (n, THREAD_MSP, 1);
            m
        };
        let (m, pc) = halted(&build, &[]);
        assert_eq!(pc, handler(HARD_FAULT), "{n}");
        let s = m.state();
        assert_eq!((s.cfsr, s.hfsr, s.faultmask), (INVPC, FORCED, 0), "{n}");
        assert_eq!(active(&m), [20], "{n}");
        assert_eq!(s.active, 1 << 16 | 1 << HARD_FAULT, "{n}");
        assert_eq!((s.sp, s.lr), (MSP, THREAD_MSP), "{n}");
    }
}

/// CPSIE makes an interrupt due; the run ends after it with the decision in the state, all 9 bits of the number. An
/// interrupt of higher priority that then pends is the one to take [§B3.13 p.95], with the same return address.
#[test]
fn an_entry_decided_before_the_run_ended_goes_to_an_interrupt_of_higher_priority() {
    for (decided, above) in [(272, 511), (511, 272), (300, PEND_SV)] {
        let build = || {
            let mut m = counted(496, &[CPSIE_I, BKPT], &[]);
            m.state_mut().primask = 1;
            pend(m.state_mut(), decided, 0x40);
            m
        };
        let seam = |m: &mut Machine| {
            let s = m.state_mut();
            assert_eq!(s.exception, TAKING | decided, "a decision at the seam");
            pend(s, above, 0x20);
        };
        let (m, pc) = halted(&build, &[(1, &seam)]);
        assert_eq!((pc, m.state().ipsr), (handler(above), above));
        assert_eq!(pending(&m), [decided]);
        assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2);
    }
}

/// The same of a tail chain, whose frame and `EXC_RETURN` value stay [§E2.1.400 p.2079].
#[test]
fn a_tail_chain_decided_before_the_run_ended_goes_to_an_interrupt_of_higher_priority() {
    let build = || {
        let mut m = in_handler(20, &[BX_LR]);
        pend(m.state_mut(), 141, 0x60);
        m
    };
    let seam = |m: &mut Machine| {
        let s = m.state_mut();
        let decided = TAKING_NO_FRAME | (IRQ0 + 125);
        assert_eq!(s.exception, decided, "a decision at the seam");
        pend(s, 48, 0x20);
    };
    let (m, pc) = halted(&build, &[(3 + 10, &seam)]);
    assert_eq!((pc, m.state().ipsr), (handler(48), 48));
    assert_eq!((pending(&m), active(&m)), (vec![141], vec![48]));
    assert_eq!((m.state().sp, m.state().lr), (MSP - 0x20, THREAD_MSP));
}

/// An SVC with an interrupt pending that beats `SVCall`: the interrupt is entered with the SVC's return address, and
/// its return tail-chains `SVCall` [§E2.1.196 p.2012 lines 69-92, §B3.13 p.95]; one that doesn't beat it waits.
#[test]
fn a_raised_svcall_waits_for_an_interrupt_of_higher_priority() {
    let run = |priority: u8, isr: &[u16]| {
        let build = || {
            let mut m = board(&[SVC, BKPT], &[(N, isr)]);
            set_priority(m.state_mut(), SV_CALL, 0x40);
            m
        };
        halted(&build, &[(3, &|m| pend(m.state_mut(), N, priority))])
    };
    let (m, pc) = run(0x20, &[BKPT]);
    assert_eq!((pc, m.state().pending), (handler(N), 1 << SV_CALL));
    assert_eq!(m.frame(MSP - 0x20)[6..], [CODE + 2, T]);
    let (m, pc) = run(0x20, &[BX_LR]);
    assert_eq!((pc, m.state().active), (handler(SV_CALL), 1 << SV_CALL));
    assert_eq!(m.state().sp, MSP - 0x20);
    let (m, pc) = run(0x60, &[BKPT]);
    assert_eq!((pc, pending(&m)), (handler(SV_CALL), vec![N]));
}

/// An SVC in an interrupt's handler: `SVCall` of higher priority preempts it, and one that isn't escalates to
/// `HardFault`, FORCED [§E2.1.117 p.1970 lines 59-63].
#[test]
fn an_svc_in_an_interrupt_s_handler_enters_or_escalates_by_its_priority() {
    for (priority, taken, hfsr) in [(0x20, SV_CALL, 0), (0x40, HARD_FAULT, FORCED)] {
        let build = || {
            let mut m = in_handler(N, &[SVC]);
            set_priority(m.state_mut(), SV_CALL, priority);
            m
        };
        let (m, pc) = halted(&build, &[]);
        assert_eq!((pc, m.state().hfsr), (handler(taken), hfsr));
        assert_eq!(m.state().active, 1 << 16 | 1 << taken);
        assert_eq!(m.frame(MSP - 0x40)[6..], [CODE + 2, T | N]);
    }
}

/// The entry of an interrupt whose frame faults, STKERR: the derived `BusFault` beats it or doesn't
/// (`DerivedLateArrival` [§E2.1.103 p.1962 lines 32-64]); the interrupt then waits, or is entered without a frame, its
/// number's 9 bits from the word that names the original.
#[test]
fn a_derived_fault_of_an_interrupt_s_entry_is_taken_by_priority() {
    let n = 300;
    for (bus_fault, taken) in [(0x20, BUS_FAULT), (0x60, n)] {
        let build = || {
            let mut m = counted(496, &[BKPT], &[]);
            let s = m.state_mut();
            (s.control, s.sp, s.other_sp) = (0b10, NOWHERE, MSP);
            s.shcsr = BUSFAULTENA;
            set_priority(s, BUS_FAULT, bus_fault);
            pend(s, n, 0x40);
            m
        };
        let (m, pc) = halted(&build, &[]);
        assert_eq!((pc, m.state().ipsr), (handler(taken), taken));
        assert_eq!((m.state().cfsr, m.state().sp), (STKERR, MSP));
        assert_eq!(m.state().lr, THREAD_PSP);
        let waits = if taken == n { 1 << BUS_FAULT } else { 1 << 16 };
        assert_eq!(m.state().pending, waits);
    }
}

// ---- a frame's load and a vector's load at the core's own registers ----

/// A machine on the board's core with 8 priority bits, whose `NVIC_IPRn` hold any word, with the fast path if `fast`.
fn all_bits(code: &[u16], fast: bool) -> Machine {
    let mut m = Nvic {
        count: 126,
        bits: 8,
        code,
        handlers: &[],
    }
    .machine();
    if !fast {
        m.translator = without_fast_path().expect("a translator");
    }
    m
}

/// A vector table at `NVIC_IPR0`: the load of `SVCall`'s vector is refused, one of the outcomes that [§B8.2 p.267,
/// RRJHJ] allows, VECTTBL [§E2.1.294 p.2040 lines 42-44], although the register holds a handler's address; so is the
/// load of `HardFault`'s, whose terminal fault can't beat it, and the core locks up in `HardFault` [§E2.1.103 p.1962
/// lines 17-31].
#[test]
fn a_vector_s_load_at_the_core_s_own_registers_is_refused() {
    for fast in [true, false] {
        let build = || {
            let mut m = all_bits(&[SVC, BKPT], fast);
            let s = m.state_mut();
            for word in 0..16 {
                s.set_priorities(word, handler(SV_CALL) | 1, u32::MAX);
            }
            s.vtor = IPR0;
            m
        };
        let (m, end) = ended(&build, &[]);
        let (stop, pc) = (Stop::Lockup, LOCKUP);
        assert_eq!(end, CoreState::Stopped { stop, pc });
        let locked_up = (HARD_FAULT, 1 << HARD_FAULT, 1 << SV_CALL, 0, VECTTBL);
        assert_eq!(m.taken(), locked_up);
    }
}

/// The active and the other stack in Handler mode, of a return to `value` whose frame is at `frame`.
const fn stacks(value: u32, frame: u32) -> (u32, u32) {
    if value == THREAD_PSP {
        (MSP, frame)
    } else {
        (frame, PSP)
    }
}

/// A return of `SVCall` to `value`, the frame at `frame`, `BusFault` enabled, in the state that `setup` leaves: the
/// machine once it halts, and the pc.
fn returned(
    (value, frame): (u32, u32),
    fast: bool,
    setup: &dyn Fn(&mut Armv8mState),
) -> (Machine, u32) {
    let build = || {
        let mut m = all_bits(&[BX_LR, BKPT], fast);
        let s = m.state_mut();
        (s.ipsr, s.active, s.lr) = (SV_CALL, 1 << SV_CALL, value);
        (s.sp, s.other_sp) = stacks(value, frame);
        s.shcsr = BUSFAULTENA;
        setup(s);
        m
    };
    halted(&build, &[])
}

/// A return whose frame has a word in the System Control Space, whole in `NVIC_IPRn` or over an end of the space: its
/// loads are refused, one of the outcomes that [§B8.2 p.267, RRJHJ] allows and the board's (specs/architecture/
/// interrupts.md, "Decisions"), UNSTKERR [§E2.1.294 p.2040 lines 45-47], although the registers hold a frame that
/// returns.
/// `BusFault` is tail-chained with the frame left on its stack [§E2.1.196 p.2012 lines 61-90], nothing loaded, BFAR
/// unwritten, and the cycles are those of a frame where no memory is.
#[test]
fn a_frame_s_load_at_the_core_s_own_registers_is_refused() {
    let held = |s: &mut Armv8mState| {
        for (word, value) in (0..).zip([1, 2, 3, 4, 5, 6, CODE + 2, T]) {
            s.set_priorities(word, value, u32::MAX);
        }
        (s.r[0], s.r[12]) = (0x55, 0x66);
    };
    for value in [THREAD_PSP, THREAD_MSP] {
        for fast in [true, false] {
            let (absent, _) = returned((value, NOWHERE), fast, &held);
            for frame in [IPR0, SCS - 0x1C, SCS - 8, SCS_END - 0x20, SCS_END - 4] {
                let (m, pc) = returned((value, frame), fast, &held);
                let at = format!("{value:#x} at {frame:#x}, {fast}");
                assert_eq!(pc, handler(BUS_FAULT), "{at}");
                let taken = (BUS_FAULT, 1 << BUS_FAULT, 0, UNSTKERR, 0);
                assert_eq!(m.taken(), taken, "{at}");
                let s = m.state();
                assert_eq!((s.sp, s.other_sp), stacks(value, frame), "{at}");
                assert_eq!(s.lr, value, "{at}");
                assert_eq!((s.r[0], s.r[12], s.bfar), (0x55, 0x66, 0), "{at}");
                assert_eq!(m.cycles, absent.cycles, "{at}");
            }
        }
    }
}

/// A core whose count is one past a word's 32 has its last interrupt in the next word: pending and enabled it is taken
/// [§B3.13 p.95], and active it holds one of its own priority [§B3.13 p.93].
#[test]
fn the_last_interrupt_of_a_core_with_33_is_taken_and_holds() {
    let last = IRQ0 + 32;
    let build = || {
        let mut m = counted(33, &[BKPT], &[]);
        pend(m.state_mut(), last, 0x40);
        m
    };
    let (m, pc) = halted(&build, &[]);
    assert_eq!((pc, m.state().ipsr), (handler(last), last));
    let build = || {
        let mut m = counted(33, &[BKPT], &[]);
        let s = m.state_mut();
        set_priority(s, last, 0x40);
        activate(s, last);
        s.ipsr = last;
        pend(s, IRQ0, 0x40);
        m
    };
    let (m, pc) = halted(&build, &[]);
    assert_eq!(
        (pc, pending(&m), active(&m)),
        (CODE, vec![IRQ0], vec![last])
    );
}

/// The debug output names the first interrupt, one behind a word's start, and the architecture's last.
#[test]
fn the_interrupts_debug_output_names_the_words_edges() {
    let mut m = counted(496, &[BKPT], &[]);
    let s = m.state_mut();
    for (word, bit) in [(0, 1), (1, 1 << 1), (15, 1 << 15)] {
        s.pend_interrupts(word, bit);
    }
    let shown = "Interrupts { count: 496, pending: [0, 33, 495] }";
    assert_eq!(format!("{:?}", s.interrupts), shown);
}
